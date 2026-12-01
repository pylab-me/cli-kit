//! Environment-variable reading with one consistent semantics, plus a
//! dotenv *parser*.
//!
//! Reading rules mirror `cells.cli.env`: values are trimmed, and a
//! missing or blank variable is "absent" — callers never distinguish
//! unset from set-but-empty. The dotenv side is parse-only: it returns
//! the file's entries and never mutates the process environment, because
//! whether file values may override real environment is a deployment
//! decision for the application (and the resolver, when it lands), not
//! for a parsing helper.

use std::path::Path;
use std::str::FromStr;

use crate::converters::{TRUTHY_VALUES, parse_human_int_or_default};
use crate::{Error, Result};

/// Read a trimmed environment value; missing or blank counts as absent.
pub fn get_env(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(value) => {
            let trimmed = value.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        Err(_) => None,
    }
}

/// Read an environment value, or `default` when absent.
pub fn get_env_or(key: &str, default: &str) -> String {
    get_env(key).unwrap_or_else(|| default.to_string())
}

/// Lenient boolean read: a value in [`TRUTHY_VALUES`] is true, anything
/// else present is false, and an absent variable yields `default`.
/// (For a strict read that rejects unknown tokens, use
/// [`crate::converters::parse_bool`] on the raw value.)
pub fn is_env_true(key: &str, default: bool) -> bool {
    let value = get_env(key).unwrap_or_else(|| default.to_string());
    TRUTHY_VALUES.contains(&value.to_ascii_lowercase().as_str())
}

/// Read a human integer quantity (see
/// [`crate::converters::parse_human_int`]) from the environment,
/// falling back to `default` when absent or invalid.
pub fn env_human_int(key: &str, default: u64) -> u64 {
    parse_human_int_or_default(get_env(key).as_deref(), default)
}

/// Read and parse an environment value with `FromStr`; absent or
/// unparseable both yield `None`, so callers decide how strict to be.
pub fn get_env_as<T: FromStr>(key: &str) -> Option<T> {
    get_env(key).and_then(|value| value.parse().ok())
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Parse dotenv text into ordered entries. Format: `KEY=VALUE` lines,
/// an optional `export ` prefix, `#` comment and blank lines ignored,
/// one pair of matching surrounding quotes stripped from the value. No
/// shell evaluation, no variable expansion. With `strict`, malformed
/// lines are an error naming the line; without it, they are skipped.
pub fn parse_env_str(
    text: &str,
    strict: bool,
) -> std::result::Result<Vec<(String, String)>, String> {
    let mut entries = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let lineno = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            if strict {
                return Err(format!("line {lineno}: expected KEY=VALUE"));
            }
            continue;
        };
        let key = key.trim();
        if !valid_env_key(key) {
            if strict {
                return Err(format!("line {lineno}: expected KEY=VALUE"));
            }
            continue;
        }
        let mut value = value.trim().to_string();
        let first = value.chars().next();
        if matches!(first, Some('"') | Some('\'')) && value.len() >= 2 {
            let quote = first.unwrap();
            if value.ends_with(quote) && value.chars().filter(|c| *c == quote).count() >= 2 {
                value = value[1..value.len() - 1].to_string();
            } else if strict {
                return Err(format!("line {lineno}: unclosed quote"));
            }
        }
        entries.push((key.to_string(), value));
    }
    Ok(entries)
}

/// Read and parse a dotenv file; see [`parse_env_str`] for the format.
/// Parse failures in strict mode surface as [`Error::Application`].
pub fn parse_env_file(path: &Path, strict: bool) -> Result<Vec<(String, String)>> {
    let text = std::fs::read_to_string(path)?;
    parse_env_str(&text, strict).map_err(|message| {
        Error::application(std::io::Error::other(format!(
            "{}: {message}",
            path.display()
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // SAFETY: each test uses its own unique key and no other thread in
    // this process reads or writes those keys, so the edition-2024
    // unsafety of concurrent environment mutation does not apply here.
    fn set_env(key: &str, value: &str) {
        unsafe { std::env::set_var(key, value) }
    }

    fn remove_env(key: &str) {
        unsafe { std::env::remove_var(key) }
    }

    #[test]
    fn env_reads_trim_and_treat_blank_as_absent() {
        let key = "CLI_KIT_TEST_ENV_BASIC";
        set_env(key, "  hello  ");
        assert_eq!(get_env(key).as_deref(), Some("hello"));
        assert_eq!(get_env_or(key, "fallback"), "hello");
        set_env(key, "   ");
        assert_eq!(get_env(key), None);
        assert_eq!(get_env_or(key, "fallback"), "fallback");
        remove_env(key);
        assert_eq!(get_env(key), None);
    }

    #[test]
    fn env_true_is_lenient_with_default() {
        let key = "CLI_KIT_TEST_ENV_TRUE";
        remove_env(key);
        assert!(is_env_true(key, true));
        assert!(!is_env_true(key, false));
        set_env(key, "enabled");
        assert!(is_env_true(key, false));
        set_env(key, "whatever");
        assert!(!is_env_true(key, true));
        remove_env(key);
    }

    #[test]
    fn env_typed_getters() {
        let key = "CLI_KIT_TEST_ENV_TYPED";
        set_env(key, "1.5K");
        assert_eq!(env_human_int(key, 7), 1500);
        set_env(key, "42");
        assert_eq!(get_env_as::<u32>(key), Some(42));
        set_env(key, "junk");
        assert_eq!(env_human_int(key, 7), 7);
        assert_eq!(get_env_as::<u32>(key), None);
        remove_env(key);
    }

    #[test]
    fn dotenv_parse_handles_export_quotes_and_comments() {
        let text = "\
# comment
PLAIN=one
export QUOTED=\"two words\"
SINGLE='three'
SPACED = four
BAD LINE WITHOUT EQUALS
";
        let entries = parse_env_str(text, false).unwrap();
        assert_eq!(
            entries,
            vec![
                ("PLAIN".to_string(), "one".to_string()),
                ("QUOTED".to_string(), "two words".to_string()),
                ("SINGLE".to_string(), "three".to_string()),
                ("SPACED".to_string(), "four".to_string()),
            ]
        );
        assert!(parse_env_str(text, true).is_err());
        assert!(parse_env_str("A=\"unclosed", true).is_err());
    }
}

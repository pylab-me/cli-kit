//! Declarative source precedence for argument values.
//!
//! One argument can arrive from several places — argv, an environment
//! variable, a config file, an interactive prompt, a built-in default.
//! The resolver walks a declared order and lets the first present
//! source win, but runs *every* candidate through the same converter,
//! so a value means the same thing wherever it came from. A present
//! but invalid value is an error, never a silent fallthrough to the
//! next source: a typo in the environment must not be papered over by
//! a default.
//!
//! The order is declared per argument by the caller as a list of
//! [`Source`]s, with two structural rules (mirroring `cells.cli`):
//! the first source is always `cli` and the last is always `default`
//! carrying a value, so resolution is total — it always ends with a
//! value or an error, never with "nothing".
//!
//! The `prompt` source is a position in the order, not a value: the
//! pure [`resolve`] treats it as absent, while
//! [`resolve_in_session`] asks the user when the walk reaches it,
//! offering the chain's default as the bracketed prompt default.

use std::fmt;
use std::io::{BufRead, Write};

use crate::env::get_env;
use crate::session::Session;
use crate::{Error, Result};

/// Source name for a value that came from argv.
pub const SOURCE_CLI: &str = "cli";
/// Source name for a value that came from an environment variable.
pub const SOURCE_ENV: &str = "env";
/// Source name for a value that came from a config file.
pub const SOURCE_CONFIG: &str = "config";
/// Source name for the interactive prompt position in the order.
pub const SOURCE_PROMPT: &str = "prompt";
/// Source name for the built-in default; always last, always valued.
pub const SOURCE_DEFAULT: &str = "default";

/// One candidate source in a resolution chain: a name and, unless it is
/// the prompt position, the raw value it offers (`None` = absent).
#[derive(Clone, Debug)]
pub struct Source {
    name: &'static str,
    value: Option<String>,
}

impl Source {
    pub fn new(name: &'static str, value: Option<String>) -> Self {
        Self { name, value }
    }

    /// The argv value for this argument, if the user supplied it.
    pub fn cli(value: Option<String>) -> Self {
        Self::new(SOURCE_CLI, value)
    }

    /// The value of environment variable `key` (absent when the
    /// variable is missing or blank, per [`get_env`]).
    pub fn env(key: &str) -> Self {
        Self::new(SOURCE_ENV, get_env(key))
    }

    /// The config-file value for this argument, if set there.
    pub fn config(value: Option<String>) -> Self {
        Self::new(SOURCE_CONFIG, value)
    }

    /// The prompt position: in a session resolution, the user is asked
    /// when the walk reaches this source.
    pub fn prompt() -> Self {
        Self::new(SOURCE_PROMPT, None)
    }

    /// The built-in default. Must be the last source and always
    /// carries a value.
    pub fn default(value: impl Into<String>) -> Self {
        Self::new(SOURCE_DEFAULT, Some(value.into()))
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }
}

/// The outcome of a resolution: the parsed value and the name of the
/// source that supplied it, so callers can log or display provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution<T> {
    pub value: T,
    pub source: &'static str,
}

/// Why a resolution failed: a malformed chain, or the winning source's
/// value failing conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolutionError(pub String);

impl fmt::Display for ResolutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ResolutionError {}

fn validate_order(sources: &[Source]) -> std::result::Result<(), ResolutionError> {
    let Some(first) = sources.first() else {
        return Err(ResolutionError("resolution chain is empty".to_string()));
    };
    if first.name != SOURCE_CLI {
        return Err(ResolutionError(format!(
            "first source must be '{SOURCE_CLI}', got '{}'",
            first.name
        )));
    }
    let last = sources.last().expect("chain checked non-empty");
    if last.name != SOURCE_DEFAULT || last.value.is_none() {
        return Err(ResolutionError(format!(
            "last source must be '{SOURCE_DEFAULT}' carrying a value"
        )));
    }
    for (index, source) in sources.iter().enumerate().skip(1) {
        if sources[..index]
            .iter()
            .any(|prior| prior.name == source.name)
        {
            return Err(ResolutionError(format!(
                "duplicate source '{}' in resolution chain",
                source.name
            )));
        }
    }
    Ok(())
}

/// Resolve without interaction: the first source offering a value
/// wins and is converted with `parse`; the `prompt` position counts as
/// absent. Conversion failure of the winning value is an error.
pub fn resolve<T, E: fmt::Display>(
    sources: &[Source],
    mut parse: impl FnMut(&str) -> std::result::Result<T, E>,
) -> std::result::Result<Resolution<T>, ResolutionError> {
    validate_order(sources)?;
    for source in sources {
        if source.name == SOURCE_PROMPT {
            continue;
        }
        if let Some(raw) = &source.value {
            return match parse(raw) {
                Ok(value) => Ok(Resolution {
                    value,
                    source: source.name,
                }),
                Err(error) => Err(ResolutionError(format!(
                    "invalid value from source '{}': {error}",
                    source.name
                ))),
            };
        }
    }
    Err(ResolutionError("no source provided a value".to_string()))
}

/// Resolve in a session: like [`resolve`], but when the walk reaches
/// the `prompt` position the user is asked, with the chain's default
/// as the bracketed default (empty line takes it, through the same
/// conversion). Navigation out of the prompt propagates as the usual
/// [`Error::Interrupt`].
pub fn resolve_in_session<I: BufRead, O: Write, T, E: fmt::Display>(
    session: &mut Session<I, O>,
    label: &str,
    sources: &[Source],
    mut parse: impl FnMut(&str) -> std::result::Result<T, E>,
) -> Result<Resolution<T>> {
    validate_order(sources).map_err(Error::application)?;
    let default_raw = sources
        .last()
        .and_then(|source| source.value.clone())
        .expect("validated: last source is default with a value");
    for source in sources {
        if source.name == SOURCE_PROMPT {
            let value = session.ask_parsed_with_default(label, &default_raw, parse)?;
            return Ok(Resolution {
                value,
                source: SOURCE_PROMPT,
            });
        }
        if let Some(raw) = &source.value {
            return match parse(raw) {
                Ok(value) => Ok(Resolution {
                    value,
                    source: source.name,
                }),
                Err(error) => Err(Error::application(ResolutionError(format!(
                    "invalid value from source '{}': {error}",
                    source.name
                )))),
            };
        }
    }
    Err(Error::application(ResolutionError(
        "no source provided a value".to_string(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn parse_u32(raw: &str) -> std::result::Result<u32, std::num::ParseIntError> {
        raw.parse()
    }

    fn chain(cli: Option<&str>, env_value: Option<String>, config: Option<&str>) -> Vec<Source> {
        let mut sources = vec![Source::cli(cli.map(str::to_string))];
        sources.push(Source::new(SOURCE_ENV, env_value));
        sources.push(Source::config(config.map(str::to_string)));
        sources.push(Source::default("9"));
        sources
    }

    #[test]
    fn precedence_is_cli_env_config_default() {
        let all = chain(Some("1"), Some("2".into()), Some("3"));
        let resolved = resolve(&all, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (1, SOURCE_CLI));

        let no_cli = chain(None, Some("2".into()), Some("3"));
        let resolved = resolve(&no_cli, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (2, SOURCE_ENV));

        let only_config = chain(None, None, Some("3"));
        let resolved = resolve(&only_config, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (3, SOURCE_CONFIG));

        let only_default = chain(None, None, None);
        let resolved = resolve(&only_default, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (9, SOURCE_DEFAULT));
    }

    #[test]
    fn invalid_winning_value_is_an_error_not_a_fallthrough() {
        let sources = chain(Some("abc"), Some("2".into()), Some("3"));
        let error = resolve(&sources, parse_u32).unwrap_err();
        assert!(
            error.0.contains(SOURCE_CLI),
            "error names the source: {error}"
        );
    }

    #[test]
    fn order_rules_are_enforced() {
        let no_cli_first = vec![Source::config(Some("1".into())), Source::default("9")];
        assert!(resolve(&no_cli_first, parse_u32).is_err());

        let no_default_last = vec![Source::cli(None), Source::config(Some("1".into()))];
        assert!(resolve(&no_default_last, parse_u32).is_err());

        let duplicate = vec![
            Source::cli(None),
            Source::config(Some("1".into())),
            Source::config(Some("2".into())),
            Source::default("9"),
        ];
        assert!(resolve(&duplicate, parse_u32).is_err());
    }

    #[test]
    fn env_source_reads_the_variable() {
        let key = "CLI_KIT_TEST_RESOLVER_ENV";
        // SAFETY: unique key, no other thread in this process uses it.
        unsafe { std::env::set_var(key, "5") };
        let sources = vec![Source::cli(None), Source::env(key), Source::default("9")];
        let resolved = resolve(&sources, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (5, SOURCE_ENV));
        // SAFETY: same unique key as above.
        unsafe { std::env::remove_var(key) };
    }

    #[test]
    fn session_prompt_offers_the_chain_default() {
        let mut session = Session::new(
            Cursor::new(b"\n".to_vec()),
            Vec::new(),
            crate::ColorChoice::Never,
        );
        let sources = vec![Source::cli(None), Source::prompt(), Source::default("9")];
        let resolved = resolve_in_session(&mut session, "Count", &sources, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (9, SOURCE_PROMPT));
    }

    #[test]
    fn session_prompt_takes_the_typed_value() {
        let mut session = Session::new(
            Cursor::new(b"5\n".to_vec()),
            Vec::new(),
            crate::ColorChoice::Never,
        );
        let sources = vec![Source::cli(None), Source::prompt(), Source::default("9")];
        let resolved = resolve_in_session(&mut session, "Count", &sources, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (5, SOURCE_PROMPT));
    }

    #[test]
    fn session_resolution_never_prompts_when_cli_wins() {
        let mut session = Session::new(
            Cursor::new(Vec::new()),
            Vec::new(),
            crate::ColorChoice::Never,
        );
        let sources = vec![
            Source::cli(Some("3".into())),
            Source::prompt(),
            Source::default("9"),
        ];
        let resolved = resolve_in_session(&mut session, "Count", &sources, parse_u32).unwrap();
        assert_eq!((resolved.value, resolved.source), (3, SOURCE_CLI));
    }
}

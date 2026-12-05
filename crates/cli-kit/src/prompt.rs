//! Line-based form prompts: fill in one missing value at a time.
//!
//! Prompts read whole lines from stdin. Reserved words navigate instead of
//! becoming values: `q` / `back` / `cancel` leave the current form
//! ([`PromptFlow::Back`]), `qq` / `quit` / `exit` leave the whole session
//! ([`PromptFlow::QuitAll`]), and end-of-input counts as QuitAll. Navigation
//! travels as a typed [`crate::Error::Interrupt`], so a handler never has
//! to string-match a cancellation out of an error message.

use std::io::{self, BufRead, Write};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptFlow {
    /// Leave the current form or action; the owning menu stays open.
    Back,
    /// Leave the interactive session entirely.
    QuitAll,
}

pub fn parse_prompt_flow(value: &str) -> Option<PromptFlow> {
    match value.trim().to_ascii_lowercase().as_str() {
        "q" | "back" | "cancel" => Some(PromptFlow::Back),
        "qq" | "quit" | "exit" => Some(PromptFlow::QuitAll),
        _ => None,
    }
}

/// Read one line after showing `prompt`; `Ok(None)` is end-of-input.
pub fn read_line_from(
    input: &mut impl BufRead,
    output: &mut impl Write,
    prompt: &str,
) -> Result<Option<String>> {
    write!(output, "{prompt}")?;
    output.flush()?;
    let mut value = String::new();
    if input.read_line(&mut value)? == 0 {
        return Ok(None);
    }
    Ok(Some(value.trim().to_owned()))
}

/// Turn a raw line into a form value, converting navigation words and
/// end-of-input into interrupts.
fn form_value(value: Option<String>) -> Result<String> {
    let flow = match value {
        Some(value) => match parse_prompt_flow(&value) {
            Some(flow) => flow,
            None => return Ok(value),
        },
        None => PromptFlow::QuitAll,
    };
    Err(Error::Interrupt(flow))
}

pub fn prompt_line_from(
    input: &mut impl BufRead,
    output: &mut impl Write,
    prompt: &str,
) -> Result<String> {
    form_value(read_line_from(input, output, prompt)?)
}

pub fn prompt_line(prompt: &str) -> Result<String> {
    prompt_line_from(&mut io::stdin().lock(), &mut io::stdout().lock(), prompt)
}

/// Ask for a text value, offering `default` on an empty line. Re-asks while
/// the line is empty and no default exists.
pub fn ask_text_from(
    input: &mut impl BufRead,
    output: &mut impl Write,
    label: &str,
    default: Option<&str>,
) -> Result<String> {
    loop {
        let prompt = match default {
            Some(value) if !value.is_empty() => format!("{label} [{value}]: "),
            _ => format!("{label}: "),
        };
        let value = prompt_line_from(input, output, &prompt)?;
        if value.is_empty() {
            if let Some(value) = default {
                return Ok(value.to_string());
            }
            writeln!(output, "Please enter a value, or type 'q' to cancel.")?;
            continue;
        }
        return Ok(value);
    }
}

pub fn ask_text(label: &str, default: Option<&str>) -> Result<String> {
    ask_text_from(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        label,
        default,
    )
}

/// Ask a yes/no question; an empty line takes `default_yes`.
pub fn ask_yes_no_from(
    input: &mut impl BufRead,
    output: &mut impl Write,
    label: &str,
    default_yes: bool,
) -> Result<bool> {
    let suffix = if default_yes { "[Y/n]" } else { "[y/N]" };
    loop {
        let value =
            prompt_line_from(input, output, &format!("{label} {suffix}: "))?.to_ascii_lowercase();
        match value.as_str() {
            "" => return Ok(default_yes),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => writeln!(output, "Please answer yes or no, or type 'q' to cancel.")?,
        }
    }
}

pub fn ask_yes_no(label: &str, default_yes: bool) -> Result<bool> {
    ask_yes_no_from(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        label,
        default_yes,
    )
}

/// Present a numbered list and read a choice by number or exact name.
pub fn select_one_from(
    input: &mut impl BufRead,
    output: &mut impl Write,
    label: &str,
    items: &[String],
) -> Result<String> {
    if items.is_empty() {
        writeln!(output, "No selectable items available for {label}.")?;
        return Err(Error::Interrupt(PromptFlow::Back));
    }
    writeln!(output, "{label}:")?;
    for (index, item) in items.iter().enumerate() {
        writeln!(output, "  {}) {item}", index + 1)?;
    }
    loop {
        let value = prompt_line_from(input, output, "> ")?;
        if let Ok(index) = value.parse::<usize>()
            && index >= 1
            && index <= items.len()
        {
            return Ok(items[index - 1].clone());
        }
        if let Some(item) = items.iter().find(|item| item.as_str() == value) {
            return Ok(item.clone());
        }
        writeln!(
            output,
            "Choose an item by number or exact name, or type 'q' to cancel."
        )?;
    }
}

/// Ask until `parse` accepts the line. The closure both parses and
/// validates (returning a human-readable error), so handlers never write
/// their own retry loops for typed form fields — numbers, addresses,
/// dates, names with rules. Navigation words still interrupt.
pub fn ask_parsed_from<T, E: std::fmt::Display>(
    input: &mut impl BufRead,
    output: &mut impl Write,
    label: &str,
    mut parse: impl FnMut(&str) -> std::result::Result<T, E>,
) -> Result<T> {
    loop {
        let value = prompt_line_from(input, output, &format!("{label}: "))?;
        match parse(&value) {
            Ok(parsed) => return Ok(parsed),
            Err(error) => writeln!(
                output,
                "Invalid value: {error}. Try again, or type 'q' to cancel."
            )?,
        }
    }
}

pub fn ask_parsed<T, E: std::fmt::Display>(
    label: &str,
    parse: impl FnMut(&str) -> std::result::Result<T, E>,
) -> Result<T> {
    ask_parsed_from(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        label,
        parse,
    )
}

/// Like [`ask_parsed_from`], but the prompt shows a default in brackets
/// and an empty line is parsed as that default — the default goes
/// through the same validation as a typed value, so a stale default is
/// rejected and re-asked instead of slipping through unchecked.
pub fn ask_parsed_with_default_from<T, E: std::fmt::Display>(
    input: &mut impl BufRead,
    output: &mut impl Write,
    label: &str,
    default: &str,
    mut parse: impl FnMut(&str) -> std::result::Result<T, E>,
) -> Result<T> {
    loop {
        let value = prompt_line_from(input, output, &format!("{label} [{default}]: "))?;
        let candidate = if value.is_empty() { default } else { &value };
        match parse(candidate) {
            Ok(parsed) => return Ok(parsed),
            Err(error) => writeln!(
                output,
                "Invalid value: {error}. Try again, or type 'q' to cancel."
            )?,
        }
    }
}

pub fn ask_parsed_with_default<T, E: std::fmt::Display>(
    label: &str,
    default: &str,
    parse: impl FnMut(&str) -> std::result::Result<T, E>,
) -> Result<T> {
    ask_parsed_with_default_from(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        label,
        default,
        parse,
    )
}

/// Ask for a secret (a password or token) with terminal echo disabled.
///
/// A secret is read raw, unlike the other form prompts: navigation
/// words are *not* intercepted (a password may literally be "q"), the
/// line is not trimmed beyond its line ending (leading and trailing
/// spaces are part of the secret), and the value is never written to
/// the output. An empty line returns an empty secret — whether that is
/// acceptable, and whether to ask for a confirmation entry, is the
/// caller's policy.
///
/// Echo control is best effort: on Unix it goes through the `stty`
/// utility against the controlling terminal, which reaches the same
/// termios switch without unsafe code or platform dependencies. When
/// there is no controlling terminal (piped input, tests) or the
/// platform is not Unix, the line is simply read as-is. Echo is
/// restored before returning on every path, and a newline is written
/// to the output afterwards because the user's Enter was not echoed.
pub fn ask_secret_from(
    input: &mut impl BufRead,
    output: &mut impl Write,
    label: &str,
) -> Result<String> {
    write!(output, "{label}: ")?;
    output.flush()?;
    let echo = EchoGuard::disable();
    let mut value = String::new();
    let read = input.read_line(&mut value);
    drop(echo);
    let _ = writeln!(output);
    match read {
        Ok(0) => Err(Error::Interrupt(PromptFlow::QuitAll)),
        Ok(_) => Ok(value.trim_end_matches(['\r', '\n']).to_owned()),
        Err(error) => Err(Error::from(error)),
    }
}

pub fn ask_secret(label: &str) -> Result<String> {
    ask_secret_from(&mut io::stdin().lock(), &mut io::stdout().lock(), label)
}

/// Best-effort terminal echo suppression for [`ask_secret_from`].
/// Construction never fails: without a controlling terminal the guard
/// is inert and the read proceeds with echo untouched.
struct EchoGuard {
    active: bool,
}

impl EchoGuard {
    fn disable() -> Self {
        Self {
            active: set_echo(false),
        }
    }
}

impl Drop for EchoGuard {
    fn drop(&mut self) {
        if self.active {
            set_echo(true);
        }
    }
}

#[cfg(unix)]
fn set_echo(on: bool) -> bool {
    let Ok(tty) = std::fs::File::open("/dev/tty") else {
        return false;
    };
    std::process::Command::new("stty")
        .arg(if on { "echo" } else { "-echo" })
        .stdin(tty)
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(not(unix))]
fn set_echo(_on: bool) -> bool {
    false
}

pub fn select_one(label: &str, items: &[String]) -> Result<String> {
    select_one_from(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        label,
        items,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn run<T>(
        input: &str,
        f: impl FnOnce(&mut Cursor<Vec<u8>>, &mut Vec<u8>) -> Result<T>,
    ) -> (Result<T>, String) {
        let mut reader = Cursor::new(input.as_bytes().to_vec());
        let mut out = Vec::new();
        let result = f(&mut reader, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn ask_text_returns_typed_value_and_default() {
        let (typed, _) = run("alice\n", |i, o| ask_text_from(i, o, "Name", None));
        assert_eq!(typed.unwrap(), "alice");
        let (defaulted, _) = run("\n", |i, o| ask_text_from(i, o, "Name", Some("world")));
        assert_eq!(defaulted.unwrap(), "world");
    }

    #[test]
    fn navigation_words_become_interrupts_not_values() {
        let (back, _) = run("q\n", |i, o| ask_text_from(i, o, "Name", None));
        assert!(matches!(back, Err(Error::Interrupt(PromptFlow::Back))));
        let (quit, _) = run("qq\n", |i, o| ask_yes_no_from(i, o, "Ok", true));
        assert!(matches!(quit, Err(Error::Interrupt(PromptFlow::QuitAll))));
        let (eof, _) = run("", |i, o| ask_text_from(i, o, "Name", None));
        assert!(matches!(eof, Err(Error::Interrupt(PromptFlow::QuitAll))));
    }

    #[test]
    fn ask_yes_no_defaults_and_parses() {
        let (yes, _) = run("\n", |i, o| ask_yes_no_from(i, o, "Ok", true));
        assert!(yes.unwrap());
        let (no, _) = run("n\n", |i, o| ask_yes_no_from(i, o, "Ok", true));
        assert!(!no.unwrap());
    }

    #[test]
    fn ask_parsed_retries_until_valid() {
        let parse = |value: &str| {
            value
                .parse::<u32>()
                .map_err(|_| "not a number".to_string())
                .and_then(|n| {
                    if n <= 10 {
                        Ok(n)
                    } else {
                        Err("too big".to_string())
                    }
                })
        };
        let (result, out) = run("abc\n99\n3\n", |i, o| ask_parsed_from(i, o, "Count", parse));
        assert_eq!(result.unwrap(), 3);
        assert!(out.contains("Invalid value: not a number"));
        assert!(out.contains("Invalid value: too big"));
    }

    #[test]
    fn ask_parsed_with_default_parses_empty_line_as_default() {
        let parse = |value: &str| value.parse::<u32>().map_err(|_| "not a number".to_string());
        let (defaulted, out) = run("\n", |i, o| {
            ask_parsed_with_default_from(i, o, "Count", "7", parse)
        });
        assert_eq!(defaulted.unwrap(), 7);
        assert!(
            out.contains("Count [7]: "),
            "prompt shows the default: {out}"
        );
        let parse = |value: &str| value.parse::<u32>().map_err(|_| "not a number".to_string());
        let (typed, _) = run("3\n", |i, o| {
            ask_parsed_with_default_from(i, o, "Count", "7", parse)
        });
        assert_eq!(typed.unwrap(), 3);
        // An invalid default is validated like typed input: re-ask.
        let parse = |value: &str| value.parse::<u32>().map_err(|_| "not a number".to_string());
        let (recovered, out) = run("\n5\n", |i, o| {
            ask_parsed_with_default_from(i, o, "Count", "seven", parse)
        });
        assert_eq!(recovered.unwrap(), 5);
        assert!(out.contains("Invalid value: not a number"), "{out}");
    }

    #[test]
    fn ask_secret_returns_raw_value_without_navigation_or_trimming() {
        let (value, out) = run("  p@ss word \n", |i, o| ask_secret_from(i, o, "Password"));
        assert_eq!(value.unwrap(), "  p@ss word ");
        assert!(out.contains("Password: "), "{out}");
        assert!(!out.contains("p@ss"), "secret reached the output: {out}");
        // Navigation words are values in a secret, never interrupts.
        let (value, _) = run("q\n", |i, o| ask_secret_from(i, o, "Password"));
        assert_eq!(value.unwrap(), "q");
        let (value, _) = run("quit\n", |i, o| ask_secret_from(i, o, "Password"));
        assert_eq!(value.unwrap(), "quit");
    }

    #[test]
    fn ask_secret_empty_line_is_empty_and_eof_interrupts() {
        let (empty, _) = run("\n", |i, o| ask_secret_from(i, o, "Password"));
        assert_eq!(empty.unwrap(), "");
        let (eof, _) = run("", |i, o| ask_secret_from(i, o, "Password"));
        assert!(matches!(eof, Err(Error::Interrupt(PromptFlow::QuitAll))));
    }

    #[test]
    fn select_one_accepts_number_and_exact_name() {
        let items = vec!["wg0".to_string(), "wg1".to_string()];
        let (by_number, _) = run("2\n", |i, o| select_one_from(i, o, "Iface", &items));
        assert_eq!(by_number.unwrap(), "wg1");
        let (by_name, _) = run("wg0\n", |i, o| select_one_from(i, o, "Iface", &items));
        assert_eq!(by_name.unwrap(), "wg0");
    }
}

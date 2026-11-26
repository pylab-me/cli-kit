//! Aligned, tone-aware terminal rendering.
//!
//! Output is append-only lines on stdout: no cursor addressing, no screen
//! clearing, no redraw. Colour appears only when stdout is a terminal and
//! the user has not opted out; piped output is always plain text.

use std::env;
use std::io::{self, IsTerminal, Write};

use crate::Result;

/// Semantic colour tones. Handlers say what a value *means* (a status is
/// good, a warning is a warning); render decides how that looks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Bad,
    Accent,
    Muted,
}

impl Tone {
    fn code(self) -> &'static str {
        match self {
            Tone::Info => "36",
            Tone::Good => "32",
            Tone::Warn => "33",
            Tone::Bad => "31",
            Tone::Accent => "35",
            Tone::Muted => "90",
        }
    }
}

/// Colour policy, union of the conventions this layer replaces: `NO_COLOR`
/// always wins, `CLICOLOR_FORCE` forces colour for a captured TTY-like
/// sink, otherwise colour requires a real terminal without `TERM=dumb`.
pub fn colors_enabled() -> bool {
    if env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if let Some(value) = env::var_os("CLICOLOR_FORCE")
        && value.to_string_lossy() != "0"
    {
        return true;
    }
    io::stdout().is_terminal() && !env::var("TERM").is_ok_and(|term| term == "dumb")
}

/// Paint `value` in `tone` when colour is enabled, else return it plain.
pub fn paint(value: &str, tone: Tone, bold: bool) -> String {
    paint_with(value, tone, bold, colors_enabled())
}

pub(crate) fn paint_with(value: &str, tone: Tone, bold: bool, color: bool) -> String {
    if !color {
        return value.to_owned();
    }
    if bold {
        format!("\x1b[1;{}m{value}\x1b[0m", tone.code())
    } else {
        format!("\x1b[{}m{value}\x1b[0m", tone.code())
    }
}

/// A section heading: divider, title, optional detail lines, divider.
pub fn write_section(
    output: &mut impl Write,
    title: &str,
    detail: &[&str],
    color: bool,
) -> Result<()> {
    let line = paint_with(&"─".repeat(64), Tone::Muted, false, color);
    writeln!(output, "\n{line}")?;
    writeln!(output, "  {}", paint_with(title, Tone::Accent, true, color))?;
    for text in detail {
        writeln!(output, "  {}", paint_with(text, Tone::Muted, false, color))?;
    }
    writeln!(output, "{line}")?;
    Ok(())
}

pub fn print_section(title: &str, detail: &[&str]) {
    let color = colors_enabled();
    let _ = write_section(&mut io::stdout().lock(), title, detail, color);
}

pub fn print_message(text: &str, tone: Tone) {
    println!("{}", paint(text, tone, false));
}

pub fn print_block(text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        println!("{}", paint("<empty>", Tone::Muted, false));
        return;
    }
    for line in trimmed.lines() {
        println!("  {line}");
    }
}

pub fn divider(width: usize) -> String {
    paint(&"─".repeat(width.max(12)), Tone::Muted, false)
}

/// One key/value row for aligned key-value blocks.
#[derive(Clone, Debug)]
pub struct KvRow {
    pub key: String,
    pub value: String,
}

impl KvRow {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }
}

pub fn kv(key: impl Into<String>, value: impl Into<String>) -> KvRow {
    KvRow::new(key, value)
}

pub fn render_kv_rows(rows: &[KvRow]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let key_width = rows
        .iter()
        .map(|row| display_width(&row.key))
        .max()
        .unwrap_or(0);
    rows.iter()
        .map(|row| format!("{}  {}", pad_right(&row.key, key_width), row.value))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn print_kv_rows(rows: &[KvRow]) {
    let rendered = render_kv_rows(rows);
    if !rendered.is_empty() {
        println!("{rendered}");
    }
}

/// A simple aligned text table: header, rule, rows. Column widths come
/// from the widest cell, measured without ANSI sequences.
#[derive(Clone, Debug)]
pub struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(headers: Vec<String>) -> Self {
        Self {
            headers,
            rows: Vec::new(),
        }
    }

    pub fn push_row(&mut self, row: Vec<String>) {
        self.rows.push(row);
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn render(&self) -> String {
        self.render_with(colors_enabled())
    }

    fn render_with(&self, color: bool) -> String {
        if self.headers.is_empty() {
            return String::new();
        }
        let cols = self.headers.len();
        let mut widths = self
            .headers
            .iter()
            .map(|item| display_width(item))
            .collect::<Vec<_>>();
        for row in &self.rows {
            for (idx, cell) in row.iter().enumerate().take(cols) {
                widths[idx] = widths[idx].max(display_width(cell));
            }
        }
        let header = self
            .headers
            .iter()
            .enumerate()
            .map(|(idx, cell)| pad_right(cell, widths[idx]))
            .collect::<Vec<_>>()
            .join("  ");
        let mut out = paint_with(&header, Tone::Accent, true, color);
        out.push('\n');
        out.push_str(
            &widths
                .iter()
                .map(|width| "-".repeat(*width))
                .collect::<Vec<_>>()
                .join("  "),
        );
        for row in &self.rows {
            out.push('\n');
            let line = (0..cols)
                .map(|idx| {
                    let value = row.get(idx).cloned().unwrap_or_default();
                    pad_right(&value, widths[idx])
                })
                .collect::<Vec<_>>()
                .join("  ");
            out.push_str(&line);
        }
        out
    }
}

pub fn print_table(table: &Table) {
    if !table.is_empty() {
        println!("{}", table.render());
    }
}

/// A short status word painted by meaning: running/ok/yes are good,
/// failed/missing/down are bad, degraded/stale are warnings.
pub fn status_badge(text: &str) -> String {
    let tone = status_tone(text);
    paint_with(text, tone, true, colors_enabled())
}

fn status_tone(text: &str) -> Tone {
    match text.trim().to_ascii_lowercase().as_str() {
        "active" | "enabled" | "up" | "running" | "ready" | "ok" | "yes" | "present"
        | "started" | "restarted" | "online" => Tone::Good,
        "inactive" | "disabled" | "down" | "failed" | "error" | "no" | "missing" | "stopped"
        | "offline" => Tone::Bad,
        "unknown" | "degraded" | "partial" | "warning" | "probing" | "stale" => Tone::Warn,
        _ => Tone::Info,
    }
}

pub fn yes_no(value: bool) -> String {
    status_badge(if value { "yes" } else { "no" })
}

/// Truncate in the middle with an ellipsis, keeping both ends visible
/// (for long ids and paths where the tail matters as much as the head).
pub fn truncate_middle(value: &str, max_len: usize) -> String {
    let chars = value.chars().collect::<Vec<_>>();
    if chars.len() <= max_len || max_len <= 5 {
        return value.to_string();
    }
    let left = (max_len.saturating_sub(1)) / 2;
    let right = max_len.saturating_sub(left + 1);
    let start = chars.iter().take(left).collect::<String>();
    let end = chars.iter().rev().take(right).rev().collect::<String>();
    format!("{start}…{end}")
}

/// Display width as character count with ANSI sequences stripped. Wide
/// (CJK) glyph handling is deliberately out of scope for this layer.
pub fn display_width(value: &str) -> usize {
    strip_ansi(value).chars().count()
}

pub fn strip_ansi(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && matches!(chars.peek(), Some(&'[')) {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn pad_right(value: &str, width: usize) -> String {
    let pad = width.saturating_sub(display_width(value));
    format!("{value}{}", " ".repeat(pad))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kv_rows_align_on_widest_key() {
        let rows = vec![kv("name", "demo"), kv("interface", "wg0")];
        assert_eq!(render_kv_rows(&rows), "name       demo\ninterface  wg0");
    }

    #[test]
    fn table_aligns_columns_and_draws_rule() {
        let mut table = Table::new(vec!["NAME".into(), "STATE".into()]);
        table.push_row(vec!["a".into(), "up".into()]);
        table.push_row(vec!["longer".into(), "down".into()]);
        let rendered = table.render_with(false);
        let lines = rendered.lines().collect::<Vec<_>>();
        assert_eq!(lines[1], "------  -----");
        assert_eq!(lines[2], "a       up   ");
        assert_eq!(lines[3], "longer  down ");
    }

    #[test]
    fn display_width_ignores_ansi() {
        assert_eq!(display_width("\x1b[1;32mok\x1b[0m"), 2);
        assert_eq!(strip_ansi("\x1b[31mx\x1b[0m"), "x");
    }

    #[test]
    fn truncate_middle_keeps_both_ends() {
        assert_eq!(truncate_middle("abcdefghij", 7), "abc…hij");
        assert_eq!(truncate_middle("short", 7), "short");
    }

    #[test]
    fn status_tone_maps_meaning() {
        assert_eq!(status_tone("Running"), Tone::Good);
        assert_eq!(status_tone("failed"), Tone::Bad);
        assert_eq!(status_tone("stale"), Tone::Warn);
        assert_eq!(status_tone("custom"), Tone::Info);
    }
}

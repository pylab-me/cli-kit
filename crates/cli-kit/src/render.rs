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

pub fn paint_with(value: &str, tone: Tone, bold: bool, color: bool) -> String {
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
    writeln!(output, "  {}", paint_with(title, Tone::Info, true, color))?;
    for text in detail {
        writeln!(output, "  {}", paint_with(text, Tone::Muted, false, color))?;
    }
    writeln!(output, "{line}")?;
    Ok(())
}

/// Application identity banner: name (with optional version), tagline,
/// author — the compact block a program shows when run bare. When to
/// show it is the application's policy; this only renders it.
#[derive(Clone, Debug)]
pub struct Banner {
    name: String,
    version: Option<String>,
    tagline: Option<String>,
    author: Option<String>,
}

impl Banner {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: None,
            tagline: None,
            author: None,
        }
    }

    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    pub fn with_tagline(mut self, tagline: impl Into<String>) -> Self {
        self.tagline = Some(tagline.into());
        self
    }

    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    pub fn render(&self) -> String {
        self.render_with(colors_enabled())
    }

    pub fn render_with(&self, color: bool) -> String {
        let title = match &self.version {
            Some(version) => format!("{} {version}", self.name),
            None => self.name.clone(),
        };
        let mut out = paint_with(&title, Tone::Accent, true, color);
        if let Some(tagline) = &self.tagline {
            out.push('\n');
            out.push_str(&paint_with(tagline, Tone::Muted, false, color));
        }
        if let Some(author) = &self.author {
            out.push('\n');
            out.push_str(&paint_with(author, Tone::Muted, false, color));
        }
        out
    }
}

pub fn print_banner(banner: &Banner) {
    println!("{}", banner.render());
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

    /// Render with an explicit colour decision (e.g. from a
    /// [`crate::Session`]), instead of consulting the environment.
    pub fn render_with(&self, color: bool) -> String {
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
    status_badge_with(text, &[])
}

/// Like [`status_badge`], but the application may inject its own
/// word-to-tone mapping (matched case-insensitively, first hit wins)
/// ahead of the built-in defaults — domain vocabulary belongs to the
/// application, the defaults are only a starting set.
pub fn status_badge_with(text: &str, mapping: &[(&str, Tone)]) -> String {
    let normalized = text.trim().to_ascii_lowercase();
    let tone = mapping
        .iter()
        .find(|(word, _)| *word == normalized)
        .map(|(_, tone)| *tone)
        .unwrap_or_else(|| status_tone(text));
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
/// `max_width` is in terminal cells; cuts land on grapheme boundaries,
/// so a combining mark or a ZWJ emoji sequence is never split.
pub fn truncate_middle(value: &str, max_width: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if display_width(value) <= max_width {
        return value.to_string();
    }
    if max_width < 4 {
        return grapheme_prefix(value, max_width);
    }
    let budget = max_width - 1; // the ellipsis occupies one cell
    let left_budget = budget / 2;
    let right_budget = budget - left_budget;
    let start = grapheme_prefix(value, left_budget);
    let graphemes = value.graphemes(true).collect::<Vec<_>>();
    let mut end = String::new();
    let mut end_width = 0;
    for grapheme in graphemes.iter().rev() {
        let width = grapheme_width(grapheme);
        if end_width + width > right_budget {
            break;
        }
        end_width += width;
        end.insert_str(0, grapheme);
    }
    format!("{start}…{end}")
}

fn grapheme_prefix(value: &str, max_width: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out = String::new();
    let mut width = 0;
    for grapheme in value.graphemes(true) {
        let grapheme_width = grapheme_width(grapheme);
        if width + grapheme_width > max_width {
            break;
        }
        width += grapheme_width;
        out.push_str(grapheme);
    }
    out
}

fn grapheme_width(grapheme: &str) -> usize {
    use unicode_width::UnicodeWidthStr;
    grapheme.width()
}

/// Wrap text to a maximum display width in terminal cells. Breaks prefer
/// the last space on the line (word wrap); a run without spaces — CJK
/// text, a long id — breaks at the width, always on a grapheme boundary.
/// Existing newlines are preserved as paragraph breaks.
pub fn wrap_text(text: &str, max_width: usize) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let max_width = max_width.max(1);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_width = 0usize;
        // Byte index just past the last space in `current`, and the
        // display width up to (not including) that space.
        let mut last_break: Option<(usize, usize)> = None;
        for grapheme in paragraph.graphemes(true) {
            let width = grapheme_width(grapheme);
            if grapheme == " " {
                if current_width == 0 {
                    continue; // never start a line with a space
                }
                last_break = Some((current.len() + 1, current_width));
                current.push(' ');
                current_width += 1;
                continue;
            }
            if current_width + width > max_width && current_width > 0 {
                match last_break {
                    Some((break_at, break_width))
                        if break_width > 0 && break_at <= current.len() =>
                    {
                        let carried = current[break_at..].to_string();
                        let carried_width = current_width - break_width - 1;
                        lines.push(current[..break_at - 1].to_string());
                        current = carried;
                        current_width = carried_width;
                        last_break = None;
                    }
                    _ => {
                        lines.push(std::mem::take(&mut current));
                        current_width = 0;
                        last_break = None;
                    }
                }
            }
            current.push_str(grapheme);
            current_width += width;
        }
        lines.push(current);
    }
    lines
}

/// Display width in terminal cells, per Unicode East Asian Width, with
/// ANSI sequences stripped: CJK glyphs count 2, combining marks and
/// control characters count 0. This — never byte or char count — is the
/// only width that alignment may use.
pub fn display_width(value: &str) -> usize {
    use unicode_width::UnicodeWidthStr;
    strip_ansi(value).width()
}

/// Like [`display_width`], but ambiguous-width characters (e.g. Greek,
/// Cyrillic, some punctuation) count as wide, for CJK locales.
pub fn display_width_cjk(value: &str) -> usize {
    use unicode_width::UnicodeWidthStr;
    strip_ansi(value).width_cjk()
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

/// Pad on the right with spaces until the value occupies `width`
/// terminal cells (measured with [`display_width`], so CJK text aligns).
pub fn pad_to_width(value: &str, width: usize) -> String {
    let pad = width.saturating_sub(display_width(value));
    format!("{value}{}", " ".repeat(pad))
}

fn pad_right(value: &str, width: usize) -> String {
    pad_to_width(value, width)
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
    fn display_width_counts_terminal_cells() {
        assert_eq!(display_width("中文"), 4);
        assert_eq!(display_width("a中b"), 4);
        assert_eq!(display_width("e\u{301}"), 1); // combining accent adds 0
        assert_eq!(display_width("hello"), 5);
    }

    #[test]
    fn table_aligns_cjk_cells_by_cells_not_chars() {
        let mut table = Table::new(vec!["名称".into(), "STATE".into()]);
        table.push_row(vec!["接口".into(), "up".into()]);
        table.push_row(vec!["ab".into(), "down".into()]);
        let rendered = table.render_with(false);
        let lines = rendered.lines().collect::<Vec<_>>();
        // Header cells: 名称 is 4 cells wide, ab padded to 4 -> aligned.
        assert_eq!(lines[2], "接口  up   ");
        assert_eq!(lines[3], "ab    down ");
    }

    #[test]
    fn truncate_never_splits_a_grapheme() {
        // The combining-accent grapheme must survive whole or not at all.
        let value = "abcde\u{301}fghij";
        let out = truncate_middle(value, 7);
        assert!(display_width(&out) <= 7);
        assert!(out.contains('…'));
    }

    #[test]
    fn wrap_prefers_spaces_and_breaks_cjk_at_width() {
        assert_eq!(
            wrap_text("hello world again", 11),
            vec!["hello world".to_string(), "again".to_string()]
        );
        assert_eq!(
            wrap_text("中文中文中文", 4),
            vec!["中文".to_string(), "中文".to_string(), "中文".to_string()]
        );
        assert_eq!(
            wrap_text("abcdefgh", 3),
            vec!["abc".to_string(), "def".to_string(), "gh".to_string()]
        );
    }

    #[test]
    fn banner_renders_identity_lines() {
        let banner = Banner::new("demo")
            .with_version("1.2.3")
            .with_tagline("does things")
            .with_author("Ricky");
        assert_eq!(banner.render_with(false), "demo 1.2.3\ndoes things\nRicky");
        assert_eq!(Banner::new("demo").render_with(false), "demo");
    }

    #[test]
    fn status_tone_maps_meaning() {
        assert_eq!(status_tone("Running"), Tone::Good);
        assert_eq!(status_tone("failed"), Tone::Bad);
        assert_eq!(status_tone("stale"), Tone::Warn);
        assert_eq!(status_tone("custom"), Tone::Info);
    }
}

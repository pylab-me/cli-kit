//! Declarative, line-based menus, in two shapes:
//!
//! - [`MenuSpec`]: a *static* menu built from `&'static str` parts and
//!   declared as a constant — for fixed operator workflows whose items
//!   are known at compile time.
//! - [`DynMenuSpec`]: an *owned* menu built at runtime — for items that
//!   only exist after inspecting live state (interfaces, clients,
//!   sessions). Same rendering, same navigation, owned keys.
//!
//! A menu is presentation and navigation only: the spec describes what is
//! shown, and the handler behind each item key keeps all confirmation,
//! persistence, and activation semantics. Declaration order is operator
//! workflow order — keep primary actions together, respect their
//! prerequisites, and place recovery/maintenance before optional
//! diagnostics. Numbers follow the visible order.
//!
//! This is not a TUI: no alternate screen, no raw mode, no key events, no
//! redraw. A menu prints lines, reads one line, and dispatches.

use std::io::{self, BufRead, Write};

use crate::prompt::{PromptFlow, parse_prompt_flow, read_line_from};
use crate::render::{Tone, colors_enabled, paint_with, write_section};
use crate::{Result, action_flow};

/// One item of a static menu. Construct with [`MenuItem::new`]; the
/// struct is `#[non_exhaustive]` so fields can grow without breaking
/// every menu declaration in every consumer.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct MenuItem {
    /// Visible selection number, e.g. "1".
    pub number: &'static str,
    /// Stable dispatch key the handler matches on.
    pub key: &'static str,
    /// Extra accepted words that select this item.
    pub aliases: &'static [&'static str],
    pub label: &'static str,
    pub description: &'static str,
}

impl MenuItem {
    pub const fn new(
        number: &'static str,
        key: &'static str,
        label: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            number,
            key,
            aliases: &[],
            label,
            description,
        }
    }

    pub const fn with_aliases(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }
}

/// A static menu declaration. Construct with [`MenuSpec::new`] and the
/// `with_*` setters; `#[non_exhaustive]` for the same reason as
/// [`MenuItem`].
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct MenuSpec {
    pub title: &'static str,
    pub subtitle_lines: &'static [&'static str],
    pub items: &'static [MenuItem],
    /// What `q` means in this menu, shown in the footer (e.g. "back").
    pub q_label: &'static str,
    pub invalid_hint: &'static str,
}

impl MenuSpec {
    pub const fn new(title: &'static str, items: &'static [MenuItem]) -> Self {
        Self {
            title,
            subtitle_lines: &[],
            items,
            q_label: "back",
            invalid_hint: "Unknown selection; enter a number or action name.",
        }
    }

    pub const fn with_subtitle_lines(mut self, subtitle_lines: &'static [&'static str]) -> Self {
        self.subtitle_lines = subtitle_lines;
        self
    }

    pub const fn with_q_label(mut self, q_label: &'static str) -> Self {
        self.q_label = q_label;
        self
    }

    pub const fn with_invalid_hint(mut self, invalid_hint: &'static str) -> Self {
        self.invalid_hint = invalid_hint;
        self
    }
}

/// One item of a runtime-built menu; the owned counterpart of
/// [`MenuItem`].
#[derive(Debug, Clone)]
pub struct DynMenuItem {
    number: String,
    key: String,
    aliases: Vec<String>,
    label: String,
    description: String,
}

impl DynMenuItem {
    pub fn new(
        number: impl Into<String>,
        key: impl Into<String>,
        label: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            number: number.into(),
            key: key.into(),
            aliases: Vec::new(),
            label: label.into(),
            description: description.into(),
        }
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }
}

/// A runtime-built menu; the owned counterpart of [`MenuSpec`].
#[derive(Debug, Clone)]
pub struct DynMenuSpec {
    title: String,
    subtitle_lines: Vec<String>,
    items: Vec<DynMenuItem>,
    q_label: String,
    invalid_hint: String,
}

impl DynMenuSpec {
    pub fn new(title: impl Into<String>, items: Vec<DynMenuItem>) -> Self {
        Self {
            title: title.into(),
            subtitle_lines: Vec::new(),
            items,
            q_label: "back".to_string(),
            invalid_hint: "Unknown selection; enter a number or action name.".to_string(),
        }
    }

    pub fn with_subtitle_lines(mut self, subtitle_lines: Vec<String>) -> Self {
        self.subtitle_lines = subtitle_lines;
        self
    }

    pub fn with_q_label(mut self, q_label: impl Into<String>) -> Self {
        self.q_label = q_label.into();
        self
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn items(&self) -> &[DynMenuItem] {
        &self.items
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuChoice {
    Action(&'static str),
    Flow(PromptFlow),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DynMenuChoice {
    Action(String),
    Flow(PromptFlow),
}

/// Borrowed view over static and dynamic items alike, so both menu
/// shapes share one rendering and matching core.
struct ItemRef<'a> {
    number: &'a str,
    key: &'a str,
    aliases: Vec<&'a str>,
    label: &'a str,
    description: &'a str,
}

fn item_refs(spec: &MenuSpec) -> Vec<ItemRef<'_>> {
    spec.items
        .iter()
        .map(|item| ItemRef {
            number: item.number,
            key: item.key,
            aliases: item.aliases.to_vec(),
            label: item.label,
            description: item.description,
        })
        .collect()
}

fn dyn_item_refs(spec: &DynMenuSpec) -> Vec<ItemRef<'_>> {
    spec.items
        .iter()
        .map(|item| ItemRef {
            number: &item.number,
            key: &item.key,
            aliases: item.aliases.iter().map(String::as_str).collect(),
            label: &item.label,
            description: &item.description,
        })
        .collect()
}

fn match_items(items: &[ItemRef<'_>], raw: &str) -> Option<String> {
    let value = raw.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    items.iter().find_map(|item| {
        let value = value.as_str();
        if value == item.number || value == item.key || value == item.label {
            return Some(item.key.to_string());
        }
        if item.aliases.contains(&value) {
            return Some(item.key.to_string());
        }
        None
    })
}

enum LoopOutcome {
    Key(String),
    Flow(PromptFlow),
}

fn write_menu_parts(
    output: &mut impl Write,
    title: &str,
    subtitle_lines: &[&str],
    items: &[ItemRef<'_>],
    q_label: &str,
    color: bool,
) -> Result<()> {
    write_section(output, title, subtitle_lines, color)?;
    let number_width = items
        .iter()
        .map(|item| item.number.len())
        .max()
        .unwrap_or(1);
    let label_width = items
        .iter()
        .map(|item| crate::render::display_width(item.label))
        .max()
        .unwrap_or(0);
    for item in items {
        let number = format!("{:>number_width$}", item.number);
        let label = crate::render::pad_to_width(item.label, label_width);
        writeln!(
            output,
            "  {}  {}  {}",
            paint_with(&number, Tone::Warn, true, color),
            label,
            paint_with(item.description, Tone::Muted, false, color),
        )?;
    }
    writeln!(
        output,
        "\n  {}",
        paint_with(
            &format!("q={q_label} · qq=exit   |   Select a number or action name"),
            Tone::Muted,
            false,
            color,
        )
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn menu_loop(
    title: &str,
    subtitle_lines: &[&str],
    items: &[ItemRef<'_>],
    q_label: &str,
    invalid_hint: &str,
    input: &mut impl BufRead,
    output: &mut impl Write,
    color: bool,
) -> Result<LoopOutcome> {
    write_menu_parts(output, title, subtitle_lines, items, q_label, color)?;
    loop {
        let value = read_line_from(input, output, "Select: ")?;
        let Some(value) = value else {
            return Ok(LoopOutcome::Flow(PromptFlow::QuitAll));
        };
        if let Some(flow) = parse_prompt_flow(&value) {
            return Ok(LoopOutcome::Flow(flow));
        }
        if let Some(key) = match_items(items, &value) {
            return Ok(LoopOutcome::Key(key));
        }
        writeln!(
            output,
            "{}",
            paint_with(invalid_hint, Tone::Warn, false, color)
        )?;
    }
}

/// Print the static menu once and read selections until one is valid or
/// the user navigates away. Generic over input/output so tests and
/// [`crate::Session`] can script it.
pub fn run_menu_from(
    spec: &MenuSpec,
    input: &mut impl BufRead,
    output: &mut impl Write,
    color: bool,
) -> Result<MenuChoice> {
    let items = item_refs(spec);
    match menu_loop(
        spec.title,
        spec.subtitle_lines,
        &items,
        spec.q_label,
        spec.invalid_hint,
        input,
        output,
        color,
    )? {
        LoopOutcome::Key(key) => {
            let key = spec
                .items
                .iter()
                .find(|item| item.key == key)
                .map(|item| item.key)
                .expect("matched key comes from the spec");
            Ok(MenuChoice::Action(key))
        }
        LoopOutcome::Flow(flow) => Ok(MenuChoice::Flow(flow)),
    }
}

pub fn run_menu(spec: &MenuSpec) -> Result<MenuChoice> {
    run_menu_from(
        spec,
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        colors_enabled(),
    )
}

/// Dynamic counterpart of [`run_menu_from`].
pub fn run_dyn_menu_from(
    spec: &DynMenuSpec,
    input: &mut impl BufRead,
    output: &mut impl Write,
    color: bool,
) -> Result<DynMenuChoice> {
    let items = dyn_item_refs(spec);
    let subtitles = spec
        .subtitle_lines
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    match menu_loop(
        &spec.title,
        &subtitles,
        &items,
        &spec.q_label,
        &spec.invalid_hint,
        input,
        output,
        color,
    )? {
        LoopOutcome::Key(key) => Ok(DynMenuChoice::Action(key)),
        LoopOutcome::Flow(flow) => Ok(DynMenuChoice::Flow(flow)),
    }
}

pub fn run_dyn_menu(spec: &DynMenuSpec) -> Result<DynMenuChoice> {
    run_dyn_menu_from(
        spec,
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        colors_enabled(),
    )
}

/// Section header printed above an action inside its owning menu.
pub(crate) fn write_action_header(
    output: &mut impl Write,
    menu_title: &str,
    item_label: &str,
    item_description: &str,
    color: bool,
) -> Result<()> {
    write_section(
        output,
        &format!("{menu_title} / {item_label}"),
        &[item_description],
        color,
    )?;
    writeln!(
        output,
        "  {}",
        paint_with("q=cancel action · qq=exit", Tone::Muted, false, color)
    )?;
    Ok(())
}

/// Run actions inside their owning menu until the user navigates away.
/// `q` inside a form cancels only that action; `qq` ends the session.
/// Returns the flow that ended the menu.
pub fn run_submenu(
    spec: &MenuSpec,
    mut action: impl FnMut(&'static str) -> Result<()>,
) -> Result<PromptFlow> {
    loop {
        let key = match run_menu(spec)? {
            MenuChoice::Action(key) => key,
            MenuChoice::Flow(flow) => return Ok(flow),
        };
        if let Some(item) = spec.items.iter().find(|item| item.key == key) {
            write_action_header(
                &mut io::stdout().lock(),
                spec.title,
                item.label,
                item.description,
                colors_enabled(),
            )?;
        }
        match action_flow(action(key))? {
            Some(PromptFlow::QuitAll) => return Ok(PromptFlow::QuitAll),
            Some(PromptFlow::Back) => {
                println!("Action cancelled; returned to this menu.")
            }
            None => {}
        }
    }
}

/// Dynamic counterpart of [`run_submenu`]; the action receives the
/// selected item's owned key.
pub fn run_dyn_submenu(
    spec: &DynMenuSpec,
    mut action: impl FnMut(&str) -> Result<()>,
) -> Result<PromptFlow> {
    loop {
        let key = match run_dyn_menu(spec)? {
            DynMenuChoice::Action(key) => key,
            DynMenuChoice::Flow(flow) => return Ok(flow),
        };
        if let Some(item) = spec.items.iter().find(|item| item.key == key) {
            write_action_header(
                &mut io::stdout().lock(),
                &spec.title,
                &item.label,
                &item.description,
                colors_enabled(),
            )?;
        }
        match action_flow(action(&key))? {
            Some(PromptFlow::QuitAll) => return Ok(PromptFlow::QuitAll),
            Some(PromptFlow::Back) => {
                println!("Action cancelled; returned to this menu.")
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SPEC: MenuSpec = MenuSpec::new(
        "Demo",
        &[
            MenuItem::new("1", "status", "Status", "show status").with_aliases(&["st"]),
            MenuItem::new("2", "doctor", "Doctor", "run checks"),
        ],
    )
    .with_subtitle_lines(&["pick one"]);

    fn dyn_spec() -> DynMenuSpec {
        DynMenuSpec::new(
            "Servers",
            vec![
                DynMenuItem::new("1", "wg0", "wg0", "interface wg0"),
                DynMenuItem::new("2", "wg1", "wg1", "interface wg1"),
            ],
        )
    }

    #[test]
    fn matches_by_number_key_alias_and_label() {
        let items = item_refs(&SPEC);
        assert_eq!(match_items(&items, "1"), Some("status".to_string()));
        assert_eq!(match_items(&items, "doctor"), Some("doctor".to_string()));
        assert_eq!(match_items(&items, "ST"), Some("status".to_string()));
        assert_eq!(match_items(&items, "Status"), Some("status".to_string()));
        assert_eq!(match_items(&items, "nope"), None);
        assert_eq!(match_items(&items, " "), None);
    }

    #[test]
    fn scripted_menu_returns_action_and_quit() {
        let mut input = Cursor::new(b"2\n".to_vec());
        let mut out = Vec::new();
        let choice = run_menu_from(&SPEC, &mut input, &mut out, false).unwrap();
        assert_eq!(choice, MenuChoice::Action("doctor"));

        let mut input = Cursor::new(Vec::new());
        let mut out = Vec::new();
        let choice = run_menu_from(&SPEC, &mut input, &mut out, false).unwrap();
        assert_eq!(choice, MenuChoice::Flow(PromptFlow::QuitAll));
    }

    #[test]
    fn invalid_selection_reprompts_with_hint() {
        let mut input = Cursor::new(b"x\n1\n".to_vec());
        let mut out = Vec::new();
        let choice = run_menu_from(&SPEC, &mut input, &mut out, false).unwrap();
        assert_eq!(choice, MenuChoice::Action("status"));
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("Unknown selection")
        );
    }

    #[test]
    fn dynamic_menu_selects_runtime_items() {
        let spec = dyn_spec();
        let mut input = Cursor::new(b"wg1\n".to_vec());
        let mut out = Vec::new();
        let choice = run_dyn_menu_from(&spec, &mut input, &mut out, false).unwrap();
        assert_eq!(choice, DynMenuChoice::Action("wg1".to_string()));

        let mut input = Cursor::new(b"q\n".to_vec());
        let mut out = Vec::new();
        let choice = run_dyn_menu_from(&spec, &mut input, &mut out, false).unwrap();
        assert_eq!(choice, DynMenuChoice::Flow(PromptFlow::Back));
    }
}

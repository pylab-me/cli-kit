//! Declarative, line-based menus.
//!
//! A menu is presentation and navigation only: a static [`MenuSpec`]
//! describes what is shown, and the handler behind each item key keeps all
//! confirmation, persistence, and activation semantics. Declaration order
//! is operator workflow order — keep primary actions together, respect
//! their prerequisites, and place recovery/maintenance before optional
//! diagnostics. Numbers follow the visible order.
//!
//! This is not a TUI: no alternate screen, no raw mode, no key events, no
//! redraw. A menu prints lines, reads one line, and dispatches.

use std::io::{self, BufRead, Write};

use crate::prompt::{PromptFlow, parse_prompt_flow, read_line_from};
use crate::render::{Tone, colors_enabled, paint, paint_with, write_section};
use crate::{Result, action_flow};

#[derive(Debug, Clone, Copy)]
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

#[derive(Debug, Clone, Copy)]
pub struct MenuSpec {
    pub title: &'static str,
    pub subtitle_lines: &'static [&'static str],
    pub items: &'static [MenuItem],
    /// What `q` means in this menu, shown in the footer (e.g. "back").
    pub q_label: &'static str,
    pub invalid_hint: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuChoice {
    Action(&'static str),
    Flow(PromptFlow),
}

fn match_menu_action(spec: &MenuSpec, raw: &str) -> Option<&'static str> {
    let value = raw.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    spec.items.iter().find_map(|item| {
        let value = value.as_str();
        if value == item.number || value == item.key || value == item.label {
            return Some(item.key);
        }
        if item.aliases.contains(&value) {
            return Some(item.key);
        }
        None
    })
}

fn menu_choice(spec: &MenuSpec, value: Option<&str>) -> Option<MenuChoice> {
    let Some(value) = value else {
        return Some(MenuChoice::Flow(PromptFlow::QuitAll));
    };
    if let Some(flow) = parse_prompt_flow(value) {
        return Some(MenuChoice::Flow(flow));
    }
    match_menu_action(spec, value).map(MenuChoice::Action)
}

fn write_menu(output: &mut impl Write, spec: &MenuSpec, color: bool) -> Result<()> {
    write_section(output, spec.title, spec.subtitle_lines, color)?;
    let number_width = spec
        .items
        .iter()
        .map(|item| item.number.len())
        .max()
        .unwrap_or(1);
    let label_width = spec
        .items
        .iter()
        .map(|item| item.label.len())
        .max()
        .unwrap_or(0);
    for item in spec.items {
        let number = format!("{:>number_width$}", item.number);
        let label = format!("{:<label_width$}", item.label);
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
            &format!(
                "q={} · qq=exit   |   Select a number or action name",
                spec.q_label
            ),
            Tone::Muted,
            false,
            color,
        )
    )?;
    Ok(())
}

/// Print the menu once and read selections until one is valid or the user
/// navigates away. Generic over input/output so tests can script it.
pub fn run_menu_from(
    spec: &MenuSpec,
    input: &mut impl BufRead,
    output: &mut impl Write,
    color: bool,
) -> Result<MenuChoice> {
    write_menu(output, spec, color)?;
    loop {
        let value = read_line_from(input, output, "Select: ")?;
        if let Some(choice) = menu_choice(spec, value.as_deref()) {
            return Ok(choice);
        }
        writeln!(
            output,
            "{}",
            paint_with(spec.invalid_hint, Tone::Warn, false, color)
        )?;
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
            let color = colors_enabled();
            let mut output = io::stdout().lock();
            write_section(
                &mut output,
                &format!("{} / {}", spec.title, item.label),
                &[item.description],
                color,
            )?;
            writeln!(
                output,
                "  {}",
                paint("q=cancel action · qq=exit", Tone::Muted, false)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SPEC: MenuSpec = MenuSpec {
        title: "Demo",
        subtitle_lines: &["pick one"],
        items: &[
            MenuItem {
                number: "1",
                key: "status",
                aliases: &["st"],
                label: "Status",
                description: "show status",
            },
            MenuItem {
                number: "2",
                key: "doctor",
                aliases: &[],
                label: "Doctor",
                description: "run checks",
            },
        ],
        q_label: "back",
        invalid_hint: "Unknown selection.",
    };

    #[test]
    fn matches_by_number_key_alias_and_label() {
        assert_eq!(match_menu_action(&SPEC, "1"), Some("status"));
        assert_eq!(match_menu_action(&SPEC, "doctor"), Some("doctor"));
        assert_eq!(match_menu_action(&SPEC, "ST"), Some("status"));
        assert_eq!(match_menu_action(&SPEC, "Status"), Some("status"));
        assert_eq!(match_menu_action(&SPEC, "nope"), None);
        assert_eq!(match_menu_action(&SPEC, " "), None);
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
                .contains("Unknown selection.")
        );
    }
}

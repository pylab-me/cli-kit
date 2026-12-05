//! A session bundles the three things every interaction in a program
//! should agree on: where input comes from, where output goes, and
//! whether colour is on. Free functions in [`crate::menu`],
//! [`crate::prompt`], and [`crate::render`] serve one-shot stdio use; a
//! `Session` is for programs that mix menus, forms, and rendering and
//! want one consistent policy — including a `--color` flag, captured
//! output for tests, or scripted input.
//!
//! Form actions inside a session menu receive `&mut Session`, so their
//! prompts read from the same input and write to the same output as the
//! menu itself — never a hidden second channel.

use std::fmt::Display;
use std::io::{self, BufRead, StdinLock, Stdout, Write};

use crate::menu::{
    DynMenuChoice, DynMenuSpec, MenuChoice, MenuSpec, run_dyn_menu_from, run_menu_from,
    write_action_header,
};
use crate::prompt::{
    PromptFlow, ask_parsed_from, ask_parsed_with_default_from, ask_secret_from, ask_text_from,
    ask_yes_no_from, select_one_from,
};
use crate::render::{Tone, colors_enabled, paint_with, write_section};
use crate::{Result, action_flow};

/// Colour policy for a session. `Auto` follows the environment
/// (TTY / `NO_COLOR` / `CLICOLOR_FORCE`); `Always` and `Never` are the
/// application's explicit override, e.g. from a `--color` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorChoice {
    #[default]
    Auto,
    Always,
    Never,
}

impl ColorChoice {
    pub fn resolve(self) -> bool {
        match self {
            ColorChoice::Auto => colors_enabled(),
            ColorChoice::Always => true,
            ColorChoice::Never => false,
        }
    }
}

pub struct Session<I: BufRead, O: Write> {
    input: I,
    output: O,
    color_choice: ColorChoice,
}

impl<I: BufRead, O: Write> Session<I, O> {
    pub fn new(input: I, output: O, color_choice: ColorChoice) -> Self {
        Self {
            input,
            output,
            color_choice,
        }
    }

    /// Whether this session paints colour, per its policy.
    pub fn color(&self) -> bool {
        self.color_choice.resolve()
    }

    pub fn output(&self) -> &O {
        &self.output
    }

    pub fn output_mut(&mut self) -> &mut O {
        &mut self.output
    }

    pub fn into_parts(self) -> (I, O) {
        (self.input, self.output)
    }

    // -- rendering -----------------------------------------------------

    pub fn print_section(&mut self, title: &str, detail: &[&str]) -> Result<()> {
        let color = self.color();
        write_section(&mut self.output, title, detail, color)
    }

    pub fn print_message(&mut self, text: &str, tone: Tone) -> Result<()> {
        let color = self.color();
        writeln!(self.output, "{}", paint_with(text, tone, false, color))?;
        Ok(())
    }

    // -- prompts -------------------------------------------------------

    pub fn ask_text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        ask_text_from(&mut self.input, &mut self.output, label, default)
    }

    pub fn ask_yes_no(&mut self, label: &str, default_yes: bool) -> Result<bool> {
        ask_yes_no_from(&mut self.input, &mut self.output, label, default_yes)
    }

    pub fn select_one(&mut self, label: &str, items: &[String]) -> Result<String> {
        select_one_from(&mut self.input, &mut self.output, label, items)
    }

    pub fn ask_parsed<T, E: Display>(
        &mut self,
        label: &str,
        parse: impl FnMut(&str) -> std::result::Result<T, E>,
    ) -> Result<T> {
        ask_parsed_from(&mut self.input, &mut self.output, label, parse)
    }

    pub fn ask_parsed_with_default<T, E: Display>(
        &mut self,
        label: &str,
        default: &str,
        parse: impl FnMut(&str) -> std::result::Result<T, E>,
    ) -> Result<T> {
        ask_parsed_with_default_from(&mut self.input, &mut self.output, label, default, parse)
    }

    /// Ask for a secret with terminal echo disabled (best effort; see
    /// [`crate::prompt::ask_secret_from`]). The value is read raw: no
    /// navigation words, no trimming, never echoed to the output.
    pub fn ask_secret(&mut self, label: &str) -> Result<String> {
        ask_secret_from(&mut self.input, &mut self.output, label)
    }

    // -- menus ----------------------------------------------------------

    pub fn run_menu(&mut self, spec: &MenuSpec) -> Result<MenuChoice> {
        let color = self.color();
        run_menu_from(spec, &mut self.input, &mut self.output, color)
    }

    pub fn run_dyn_menu(&mut self, spec: &DynMenuSpec) -> Result<DynMenuChoice> {
        let color = self.color();
        run_dyn_menu_from(spec, &mut self.input, &mut self.output, color)
    }

    /// Session counterpart of [`crate::menu::run_submenu`]: the action
    /// receives the session, so its prompts share the menu's channels.
    pub fn run_submenu(
        &mut self,
        spec: &MenuSpec,
        mut action: impl FnMut(&'static str, &mut Self) -> Result<()>,
    ) -> Result<PromptFlow> {
        loop {
            let key = match self.run_menu(spec)? {
                MenuChoice::Action(key) => key,
                MenuChoice::Flow(flow) => return Ok(flow),
            };
            if let Some(item) = spec.items.iter().find(|item| item.key == key) {
                let color = self.color();
                write_action_header(
                    &mut self.output,
                    spec.title,
                    item.label,
                    item.description,
                    color,
                )?;
            }
            match action_flow(action(key, self))? {
                Some(PromptFlow::QuitAll) => return Ok(PromptFlow::QuitAll),
                Some(PromptFlow::Back) => {
                    self.print_message("Action cancelled; returned to this menu.", Tone::Muted)?;
                }
                None => {}
            }
        }
    }

    /// Session counterpart of [`crate::menu::run_dyn_submenu`].
    pub fn run_dyn_submenu(
        &mut self,
        spec: &DynMenuSpec,
        mut action: impl FnMut(&str, &mut Self) -> Result<()>,
    ) -> Result<PromptFlow> {
        loop {
            let key = match self.run_dyn_menu(spec)? {
                DynMenuChoice::Action(key) => key,
                DynMenuChoice::Flow(flow) => return Ok(flow),
            };
            if let Some(item) = spec.items().iter().find(|item| item.key() == key) {
                let color = self.color();
                write_action_header(
                    &mut self.output,
                    spec.title(),
                    item.label(),
                    item.description(),
                    color,
                )?;
            }
            match action_flow(action(&key, self))? {
                Some(PromptFlow::QuitAll) => return Ok(PromptFlow::QuitAll),
                Some(PromptFlow::Back) => {
                    self.print_message("Action cancelled; returned to this menu.", Tone::Muted)?;
                }
                None => {}
            }
        }
    }
}

impl Session<StdinLock<'static>, Stdout> {
    /// A session over the process's real stdin/stdout.
    ///
    /// `StdinLock` borrows the `Stdin` handle, so the handle is leaked
    /// once to give the lock a `'static` lifetime; one stdio session per
    /// process is the intended use, and the cost is a single handle.
    pub fn stdio() -> Self {
        Self::stdio_with_color(ColorChoice::Auto)
    }

    pub fn stdio_with_color(color_choice: ColorChoice) -> Self {
        let stdin: &'static io::Stdin = Box::leak(Box::new(io::stdin()));
        Session::new(stdin.lock(), io::stdout(), color_choice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::{DynMenuItem, MenuItem};
    use std::io::Cursor;

    const SPEC: MenuSpec = MenuSpec::new(
        "Demo",
        &[MenuItem::new("1", "greet", "Greet", "ask and greet")],
    );

    #[test]
    fn session_menu_and_form_share_one_scripted_input() {
        // Menu selects "greet", the action's form reads the next line
        // from the same input, then q leaves the menu.
        let input = Cursor::new(b"1\nAda\nq\n".to_vec());
        let mut session = Session::new(input, Vec::new(), ColorChoice::Never);
        let flow = session
            .run_submenu(&SPEC, |key, session| {
                assert_eq!(key, "greet");
                let name = session.ask_text("Name", None)?;
                session.print_message(&format!("Hello, {name}."), Tone::Good)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(flow, PromptFlow::Back);
        let (_, output) = session.into_parts();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Hello, Ada."));
        assert!(!text.contains("\x1b["), "Never must not paint: {text}");
    }

    #[test]
    fn session_ask_secret_reads_raw_value_from_the_shared_input() {
        let input = Cursor::new(b" s3cret \n".to_vec());
        let mut session = Session::new(input, Vec::new(), ColorChoice::Never);
        assert_eq!(session.ask_secret("Password").unwrap(), " s3cret ");
        let (_, output) = session.into_parts();
        let text = String::from_utf8(output).unwrap();
        assert!(
            !text.contains("s3cret"),
            "secret reached the output: {text}"
        );
    }

    #[test]
    fn session_dyn_menu_selects_runtime_items() {
        let spec = DynMenuSpec::new(
            "Servers",
            vec![DynMenuItem::new("1", "wg0", "wg0", "interface wg0")],
        );
        let input = Cursor::new(b"1\n".to_vec());
        let mut session = Session::new(input, Vec::new(), ColorChoice::Always);
        let choice = session.run_dyn_menu(&spec).unwrap();
        assert_eq!(choice, DynMenuChoice::Action("wg0".to_string()));
        assert!(session.color(), "Always must resolve to colour");
    }

    #[test]
    fn color_choice_never_and_always_override_environment() {
        assert!(!ColorChoice::Never.resolve());
        assert!(ColorChoice::Always.resolve());
    }
}

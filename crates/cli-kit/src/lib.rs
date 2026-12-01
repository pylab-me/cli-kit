//! cli-kit: the presentation layer for friendly command-line programs.
//!
//! Three layers, three jobs, no overlap:
//!
//! - **Parsing** is *not* here. Use clap (or any parser) to turn argv into a
//!   typed command value. cli-kit never imports a parser.
//! - **Presentation** is here: [`menu`] guides a user who does not know the
//!   command surface, [`prompt`] fills in missing values as a form, and
//!   [`render`] draws aligned, tone-aware terminal output.
//! - **Handlers** stay in the application. A menu selection must construct
//!   the same command value the parser would have produced and enter the
//!   same handler; the menu is another input method for the command
//!   surface, never a second implementation of it.
//!
//! Everything is TTY-aware (colour and interaction degrade to plain
//! text when piped), and navigation is typed: forms and menus report
//! "back" / "quit" as [`PromptFlow`] values inside [`Error`], never as
//! stringly-typed failures. The only dependencies are the
//! `unicode-width` and `unicode-segmentation` data tables — terminal
//! cell width and grapheme boundaries are Unicode data problems, not
//! things to approximate with char counts.
//!
//! One-shot stdio helpers live on the modules; a program that mixes
//! menus, forms, and rendering should drive them through a [`Session`]
//! so input, output, and colour policy stay consistent.
//!
//! Non-goal: this is not a TUI. No alternate screen, no raw mode, no
//! key-event loop, no cursor addressing, no redraw — it prints lines and
//! reads lines, so output survives in scrollback and through pipes.

pub mod converters;
pub mod env;
pub mod menu;
pub mod prompt;
pub mod render;
pub mod resolver;
pub mod session;

use std::fmt;
use std::io;

pub use menu::{
    DynMenuChoice, DynMenuItem, DynMenuSpec, MenuChoice, MenuItem, MenuSpec, run_dyn_menu,
    run_dyn_submenu, run_menu, run_submenu,
};
pub use prompt::PromptFlow;
pub use render::{Banner, Tone};
pub use resolver::{Resolution, ResolutionError, Source};
pub use session::{ColorChoice, Session};

/// Errors a presentation flow can end with. `Interrupt` is navigation, not
/// failure: it carries the user's intent to leave the current form or the
/// whole session, and handlers should let it unwind to the owning menu.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Interrupt(PromptFlow),
    /// A handler's own error, carried through a presentation flow
    /// unchanged. Menus and forms move values, not failure semantics:
    /// when an action behind a menu fails with the application's error
    /// type, it is boxed here so the caller recovers it exactly,
    /// instead of the presentation layer inventing a paraphrase.
    Application(Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    /// Wrap an application (handler) error so it can travel through a
    /// menu or form flow and be recovered by the caller as-is.
    pub fn application(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Error::Application(Box::new(error))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(error) => write!(f, "{error}"),
            Error::Interrupt(PromptFlow::Back) => f.write_str("form cancelled"),
            Error::Interrupt(PromptFlow::QuitAll) => f.write_str("interactive session ended"),
            Error::Application(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(error) => Some(error),
            Error::Interrupt(_) => None,
            Error::Application(error) => Some(&**error),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Split a finished form/menu action into "navigation happened" versus a
/// real outcome. Menus use this to return to the menu on Back and to leave
/// on QuitAll without treating either as a command failure.
pub fn action_flow(result: Result<()>) -> Result<Option<PromptFlow>> {
    match result {
        Ok(()) => Ok(None),
        Err(Error::Interrupt(flow)) => Ok(Some(flow)),
        Err(error) => Err(error),
    }
}

/// For standalone (non-menu) commands that prompt: navigation ends the
/// command normally, while real failures keep their error status.
pub fn finish_session(result: Result<()>) -> Result<()> {
    action_flow(result).map(|_| ())
}

/// Process exit code for a completed command.
pub const EXIT_OK: i32 = 0;
/// Process exit code for a failed command.
pub const EXIT_ERROR: i32 = 1;
/// Process exit code for a command the user cancelled: 128 + SIGINT,
/// the shell convention, so scripts can tell "cancelled" from both
/// "succeeded" and "failed".
pub const EXIT_CANCELLED: i32 = 130;

/// Map a finished flow to the process exit code the application should
/// exit with. A menu session that ends normally (the user navigated
/// out) reaches the caller as `Ok`, hence 0; an interrupt that escapes
/// a one-shot command or form is a cancellation, hence 130; real errors
/// are 1 (usage errors never reach here — the parser exits with its own
/// code first).
pub fn exit_code(result: &Result<()>) -> i32 {
    match result {
        Ok(()) => EXIT_OK,
        Err(Error::Interrupt(_)) => EXIT_CANCELLED,
        Err(_) => EXIT_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_distinguish_ok_cancel_and_error() {
        assert_eq!(exit_code(&Ok(())), EXIT_OK);
        assert_eq!(
            exit_code(&Err(Error::Interrupt(PromptFlow::Back))),
            EXIT_CANCELLED
        );
        assert_eq!(
            exit_code(&Err(Error::Interrupt(PromptFlow::QuitAll))),
            EXIT_CANCELLED
        );
        assert_eq!(
            exit_code(&Err(Error::Io(io::Error::other("boom")))),
            EXIT_ERROR
        );
    }

    #[test]
    fn application_errors_pass_through_action_flow_unchanged() {
        let result: Result<()> = Err(Error::application(std::io::Error::other("handler failed")));
        let Err(error) = action_flow(result) else {
            panic!("application errors must stay errors, not navigation");
        };
        assert_eq!(format!("{error}"), "handler failed");
        let Error::Application(inner) = error else {
            panic!("application error must keep its variant");
        };
        assert_eq!(format!("{inner}"), "handler failed");
    }
}

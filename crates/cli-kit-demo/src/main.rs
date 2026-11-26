//! Reference binary for the dual-mode pattern:
//!
//! - With arguments, clap parses argv into a [`Commands`] value and the
//!   handler runs directly (scriptable, pipe-friendly).
//! - With no arguments on a terminal, the cli-kit menu guides the user;
//!   each selection constructs the *same* [`Commands`] value and enters
//!   the *same* handler. The menu is an input method, not a second
//!   implementation.
//! - With no arguments and no terminal, it prints the banner and help.

use std::io::{self, IsTerminal};

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use cli_kit::finish_session;
use cli_kit::menu::{MenuItem, MenuSpec, run_submenu};
use cli_kit::prompt::ask_text;
use cli_kit::render::{Table, Tone, kv, print_kv_rows, print_message, print_section, status_badge};

#[derive(Parser, Debug)]
#[command(
    name = "cli-kit-demo",
    version,
    about = "cli-kit dual-mode reference binary"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
enum Commands {
    /// Show a rendered status view (key-value block and a table).
    Status,
    /// Greet someone; asks for the name when it is missing on a terminal.
    Greet {
        /// Who to greet.
        name: Option<String>,
    },
    /// Run the built-in checks and render their outcomes.
    Doctor,
}

const ROOT_MENU: MenuSpec = MenuSpec {
    title: "cli-kit-demo",
    subtitle_lines: &["Dual-mode reference: menus guide, handlers work."],
    items: &[
        MenuItem {
            number: "1",
            key: "status",
            aliases: &["st"],
            label: "Status",
            description: "Show the rendered status view",
        },
        MenuItem {
            number: "2",
            key: "greet",
            aliases: &[],
            label: "Greet",
            description: "Greet someone (asks for the name)",
        },
        MenuItem {
            number: "3",
            key: "doctor",
            aliases: &["check"],
            label: "Doctor",
            description: "Run the built-in checks",
        },
    ],
    q_label: "exit",
    invalid_hint: "Unknown selection; enter a number or action name.",
};

/// The one place menu keys become command values. Keeping this mapping
/// total and trivial is what makes the menu a faithful input method for
/// the command surface.
fn command_for_key(key: &str) -> Option<Commands> {
    match key {
        "status" => Some(Commands::Status),
        "greet" => Some(Commands::Greet { name: None }),
        "doctor" => Some(Commands::Doctor),
        _ => None,
    }
}

fn run_command(command: Commands) -> cli_kit::Result<()> {
    match command {
        Commands::Status => {
            print_section("Status", &["Everything the demo knows about itself."]);
            print_kv_rows(&[
                kv("binary", "cli-kit-demo"),
                kv("mode", "dual (clap + menu)"),
                kv("parser", "clap 4 derive"),
                kv("presentation", "cli-kit (line mode, not a TUI)"),
            ]);
            let mut table = Table::new(vec!["LAYER".into(), "STATE".into(), "OWNER".into()]);
            table.push_row(vec!["parse".into(), status_badge("ready"), "clap".into()]);
            table.push_row(vec![
                "present".into(),
                status_badge("ready"),
                "cli-kit".into(),
            ]);
            table.push_row(vec![
                "work".into(),
                status_badge("ready"),
                "handlers".into(),
            ]);
            println!();
            cli_kit::render::print_table(&table);
            Ok(())
        }
        Commands::Greet { name } => {
            // A navigation interrupt from the prompt propagates as-is:
            // inside a menu it cancels just this action, as a direct
            // command it ends the session via finish_session in main.
            let name = match name {
                Some(name) => name,
                None => ask_text("Name", Some("world"))?,
            };
            print_message(&format!("Hello, {name}."), Tone::Good);
            Ok(())
        }
        Commands::Doctor => {
            print_section("Doctor", &["Built-in checks, rendered as a table."]);
            let mut table = Table::new(vec!["CHECK".into(), "RESULT".into()]);
            table.push_row(vec!["argv parsing".into(), status_badge("ok")]);
            table.push_row(vec!["menu wiring".into(), status_badge("ok")]);
            table.push_row(vec![
                "terminal".into(),
                status_badge(if io::stdout().is_terminal() {
                    "running"
                } else {
                    "probing"
                }),
            ]);
            cli_kit::render::print_table(&table);
            Ok(())
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Some(command) => {
            finish_session(run_command(command))?;
            Ok(())
        }
        None if io::stdout().is_terminal() && io::stdin().is_terminal() => {
            let result = run_submenu(&ROOT_MENU, |key| {
                let command = command_for_key(key).expect("menu keys map to commands");
                run_command(command)
            });
            finish_session(result.map(|_| ()))?;
            Ok(())
        }
        None => {
            println!("cli-kit-demo — dual-mode reference binary");
            println!("Run it in a terminal with no arguments for the menu.\n");
            Cli::command().print_help()?;
            println!();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_item_maps_to_a_command() {
        for item in ROOT_MENU.items {
            assert!(
                command_for_key(item.key).is_some(),
                "menu key {} has no command",
                item.key
            );
        }
    }
}

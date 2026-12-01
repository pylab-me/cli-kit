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

use clap::{CommandFactory, Parser, Subcommand};
use cli_kit::menu::{MenuItem, MenuSpec, run_submenu};
use cli_kit::prompt::{ask_parsed, ask_text};
use cli_kit::render::{
    Banner, Table, Tone, kv, print_banner, print_kv_rows, print_message, print_section,
    status_badge,
};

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
    /// Print a numbered list; asks with validation when count is missing.
    Count {
        /// How many items, 1 to 16.
        count: Option<u32>,
    },
}

const ROOT_MENU: MenuSpec = MenuSpec::new(
    "cli-kit-demo",
    &[
        MenuItem::new("1", "status", "Status", "Show the rendered status view")
            .with_aliases(&["st"]),
        MenuItem::new("2", "greet", "Greet", "Greet someone (asks for the name)"),
        MenuItem::new("3", "doctor", "Doctor", "Run the built-in checks").with_aliases(&["check"]),
        MenuItem::new(
            "4",
            "count",
            "Count",
            "Print a numbered list (asks, validated)",
        ),
    ],
)
.with_subtitle_lines(&["Dual-mode reference: menus guide, handlers work."])
.with_q_label("exit")
.with_invalid_hint("Unknown selection; enter a number or action name.");

/// The one place menu keys become command values. Keeping this mapping
/// total and trivial is what makes the menu a faithful input method for
/// the command surface.
fn command_for_key(key: &str) -> Option<Commands> {
    match key {
        "status" => Some(Commands::Status),
        "greet" => Some(Commands::Greet { name: None }),
        "doctor" => Some(Commands::Doctor),
        "count" => Some(Commands::Count { count: None }),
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
        Commands::Count { count } => {
            let count = match count {
                Some(count) => count,
                None => ask_parsed("Count (1-16)", |value: &str| {
                    value
                        .parse::<u32>()
                        .map_err(|_| "not a number".to_string())
                        .and_then(|n| {
                            if (1..=16).contains(&n) {
                                Ok(n)
                            } else {
                                Err("out of range 1-16".to_string())
                            }
                        })
                })?,
            };
            for index in 1..=count {
                println!("  item {index}");
            }
            Ok(())
        }
    }
}

fn run() -> cli_kit::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Some(command) => run_command(command),
        None if io::stdout().is_terminal() && io::stdin().is_terminal() => {
            run_submenu(&ROOT_MENU, |key| {
                let command = command_for_key(key).expect("menu keys map to commands");
                run_command(command)
            })
            .map(|_| ())
        }
        None => {
            print_banner(
                &Banner::new("cli-kit-demo")
                    .with_version(env!("CARGO_PKG_VERSION"))
                    .with_tagline("Dual-mode reference: menus guide, handlers work."),
            );
            println!("Run it in a terminal with no arguments for the menu.\n");
            Cli::command().print_help()?;
            println!();
            Ok(())
        }
    }
}

/// The process entry point maps the flow result to an exit code with
/// cli-kit's semantics: 0 success (including a menu session the user
/// navigated out of), 130 user cancellation, 1 failure. Real errors are
/// reported on stderr; a cancellation is not an error and stays silent.
fn main() {
    let result = run();
    if let Err(error) = &result
        && !matches!(error, cli_kit::Error::Interrupt(_))
    {
        eprintln!("error: {error}");
    }
    std::process::exit(cli_kit::exit_code(&result));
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

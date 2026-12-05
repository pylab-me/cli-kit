# cli-kit

**The presentation layer for friendly command-line programs.**

cli-kit gives a Rust CLI the parts that make it pleasant to use by hand —
guided menus, form-style prompts, aligned and tone-aware output, one
conversion semantics for values from every source, and a defined exit-code
contract — while staying strictly out of parsing and out of business logic.
It is extracted from the shared design of wg-friend and FlowArk's
`flowark-cli`, and ships as the presentation layer of FlowArk.

Current release: **0.3.1** · Rust 1.100+ · Edition 2024 · Apache-2.0

## Design

A command-line program has three layers, and cli-kit is exactly one of them:

| Layer | Owner | Job |
|---|---|---|
| Parse | clap (not included) | argv → typed command value: subcommands, validation, help, suggestions |
| Present | **cli-kit** | Guide input (menus, form prompts), render output (tables, key-value blocks, tones), convert values, define exit semantics |
| Work | your handlers | Confirmation, persistence, and all command semantics |

Four rules keep the layers honest:

1. **cli-kit never imports a parser** and has no UI-framework dependency.
   Its only dependencies are the `unicode-width` and `unicode-segmentation`
   data tables: terminal cell width and grapheme boundaries are Unicode
   data problems, and approximating them with character counts misaligns
   CJK text and can split combining characters. Swap clap for something
   smaller tomorrow and nothing here changes.
2. **The menu is an input method, not a second implementation.** A menu
   selection constructs the *same command value* the parser would have
   produced and enters the *same handler*.
3. **Menus and prompts are presentation and navigation only.** Handlers
   keep confirmation, persistence, and activation semantics.
4. **One program, one session.** A `Session` bundles input, output, and
   colour policy, so menus, forms, and rendering share one pair of
   channels; menu actions receive the session and never open a hidden
   second channel.

The reference entry shape is dual-mode: arguments → the parser and the
handler directly; no arguments on a terminal → the menu; no arguments
piped → banner and help.

## Not a TUI

cli-kit is line mode, deliberately: no alternate screen, no raw mode, no
key-event loop, no cursor addressing, no redraw. It prints lines and reads
lines. Output survives in scrollback, works through pipes (colour and
interaction degrade to plain text), and Ctrl-C stays the terminal's.

## Modules

### `menu` — guided navigation

Two spec shapes over one core: static `MenuSpec`/`MenuItem` constants for
fixed workflows, and owned `DynMenuSpec`/`DynMenuItem` built at runtime
from live state (interfaces, clients, sessions). Declaration order is
operator workflow order. Specs are constructed through builder methods and
are `#[non_exhaustive]`, so the API can grow without breaking existing
declarations. Runners: `run_menu`, `run_submenu`, `run_dyn_menu`,
`run_dyn_submenu`.

### `prompt` — form-style input

`ask_text`, `ask_yes_no`, `select_one`, and `ask_parsed::<T>` — the latter
parses and validates with retry, so handlers never hand-roll validation
loops; `ask_parsed_with_default` shows the default in brackets and runs it
through the same validation as a typed value. `ask_secret` reads a
password or token raw — no navigation words, no trimming, never echoed
to the output — with terminal echo disabled on a best-effort basis
(`stty` against the controlling terminal on Unix; a plain read when
there is no terminal). Reserved words navigate
(`q`/`back`/`cancel` = back, `qq`/`quit`/`exit` = quit the session, EOF =
quit) and travel as a typed `PromptFlow` interrupt inside `Error`, never
as stringly-typed failures.

### `render` — terminal output

`Tone` (semantic colour roles), `Table`, `KvRow`, `status_badge` — with
`status_badge_with` for applications that inject their own status
vocabulary — section headings, messages, `wrap_text`, `truncate_middle`,
and `Banner`, the compact identity block (name, version, tagline, author)
a program shows when run bare. All alignment uses terminal cell width
(CJK = 2 cells, combining marks = 0; `display_width_cjk` is available for
ambiguous-width locales) and all cutting and wrapping lands on grapheme
boundaries. Colour policy: `NO_COLOR` wins, `CLICOLOR_FORCE` forces,
otherwise a real terminal without `TERM=dumb`.

### `session` — one channel pair, one policy

`Session` bundles a buffered input, an output, and a `ColorChoice`
(`Auto`/`Always`/`Never`, e.g. fed from a `--color` flag). Free functions
exist for one-shot stdio use; a program that mixes menus, forms, and
rendering should drive everything through a session.

### `converters` — one semantics for every value

`parse_bool` (strict: unknown tokens are an error), `parse_human_int` /
`format_human_int` for human quantities — decimal `K/M/G/T/P` suffixes
(powers of 1000) and binary `Ki/Mi/Gi/Ti/Pi` (powers of 1024), parsed with
exact integer arithmetic and truncated toward zero, formatted to at most
one decimal with round-half-even — and `parse_human_int_or_default` for
configuration sources where a bad value must not take the program down.
The truthy/falsy token sets are public constants (`TRUTHY_VALUES`:
`1 true yes on y t enabled`; `FALSY_VALUES`: `0 false no off n f
disabled`, matched case-insensitively). These semantics are shared with
`cells.cli`, cli-kit's Python sister package, so a quantity or a flag
means the same thing in both ecosystems.

### `env` — environment variables, read consistently

`get_env` trims values and treats missing-or-blank as absent, so callers
never distinguish unset from set-but-empty. On top of it: `get_env_or`,
`is_env_true` (lenient read against `TRUTHY_VALUES`, with a default),
`env_human_int`, and `get_env_as::<T>` (`FromStr`). The module also parses
dotenv files (`parse_env_str` / `parse_env_file`: `KEY=VALUE`, optional
`export`, comments, one pair of matching quotes) — **parse-only**: it
returns the entries and never mutates the process environment, because
whether file values may override the real environment is a deployment
decision for the application, not for a parsing helper.

### `resolver` — declarative source precedence

One argument can arrive from several places — argv, an environment
variable, a config file, an interactive prompt, a built-in default. A
`resolver` chain declares the order per argument (`Source::cli`,
`Source::env`, `Source::config`, `Source::prompt`, `Source::default`),
with two structural rules: `cli` is always first and `default` always
last and always carrying a value, so resolution is total. Every
candidate runs through the same converter, so a value means the same
thing wherever it came from; a present-but-invalid winning value is an
error, never a silent fallthrough to the next source. The `Resolution`
reports which source supplied the value (provenance). The pure
`resolve` treats the prompt position as absent; `resolve_in_session`
asks the user when the walk reaches it, offering the chain's default
as the bracketed prompt default.

### Errors and exit codes

`Error` has three variants: `Io`, `Interrupt(PromptFlow)` for navigation,
and `Application`, which carries a handler's own error type through a
menu or form flow unchanged — the presentation layer moves values, not
failure semantics. `finish_session` unwraps navigation for standalone
commands; `exit_code` maps a finished flow to the process exit code:

| Code | Meaning |
|---|---|
| 0 | Success — including a menu session the user navigated out of |
| 130 | User cancellation (128 + SIGINT), so scripts can tell it apart |
| 1 | Failure |

Usage errors never reach this mapping: the parser exits with its own
code first.

## Usage

```rust
use cli_kit::Session;

fn main() {
    let result = run();
    if let Err(error) = &result
        && !matches!(error, cli_kit::Error::Interrupt(_))
    {
        eprintln!("error: {error}");
    }
    std::process::exit(cli_kit::exit_code(&result));
}

fn run() -> cli_kit::Result<()> {
    // Parse argv with clap; when no command was given and the terminal
    // is interactive, run the menu instead — both paths build the same
    // command value and call the same handler.
    Ok(())
}
```

The demo crate is the complete, runnable version of this pattern.


## Demo

`cli-kit-demo` is the reference binary for the dual-mode pattern:

```sh
cargo run -p cli-kit-demo -- status     # parser path
cargo run -p cli-kit-demo -- greet Ada  # parser path, value supplied
cargo run -p cli-kit-demo               # in a terminal: menu path
cargo run -p cli-kit-demo count         # validated prompt (ask_parsed)
```

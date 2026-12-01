# cli-kit

Presentation layer for friendly command-line programs, extracted from the
shared design of wg-friend and FlowArk's `flowark-cli`.

## Layers

| Layer | Owner | Job |
|---|---|---|
| Parse | clap (not included) | argv → typed command value: subcommands, validation, help, suggestions |
| Present | **cli-kit** | Guide input (menus, form prompts) and render output (aligned tables, key-value blocks, semantic tones) |
| Work | your handlers | Confirmation, persistence, and all command semantics |

Rules that keep the layers honest:

- cli-kit never imports a parser and has no UI-framework dependency; its
  only dependencies are the `unicode-width` and `unicode-segmentation`
  data tables (terminal cell width and grapheme boundaries are Unicode
  data problems — approximating them with char counts misaligns CJK text
  and can split combining characters). Swap clap for something smaller
  later and nothing here changes.
- A menu selection constructs the **same command value** the parser would
  have produced and enters the **same handler**. The menu is another input
  method for the command surface, never a second implementation.
- Menus and prompts are **presentation and navigation only**. Handlers
  keep confirmation, persistence, and activation semantics.
- Dual-mode entry: arguments → direct handler; no arguments on a
  terminal → menu; no arguments piped → banner + help.

## Not a TUI

cli-kit is line mode, deliberately: no alternate screen, no raw mode, no
key-event loop, no cursor addressing, no redraw. It prints lines and reads
lines. Output survives in scrollback, works through pipes (colour and
interaction degrade to plain text), and Ctrl-C stays the terminal's.

## Contents

- `menu` — two shapes sharing one core: static `MenuSpec`/`MenuItem`
  constants for fixed workflows, and owned `DynMenuSpec`/`DynMenuItem`
  built at runtime from live state (interfaces, clients, sessions).
  Declaration order is operator workflow order. Specs are built through
  constructors (`#[non_exhaustive]`), so the API can grow fields without
  breaking declarations.
- `prompt` — `ask_text`, `ask_yes_no`, `select_one`, and
  `ask_parsed::<T>` (parse + validate with retry, so handlers never
  hand-roll validation loops). Reserved words navigate (`q`/`cancel` =
  back, `qq`/`quit` = exit) and travel as a typed `PromptFlow`
  interrupt, never as stringly-typed errors.
- `render` — `Tone`, `Table`, `KvRow`, `status_badge` (with
  `status_badge_with` for application-injected vocabulary), section
  headings, `wrap_text`, `truncate_middle`. All alignment uses terminal
  cell width (CJK = 2 cells, combining marks = 0) and all cutting/wrapping
  lands on grapheme boundaries. Colour policy: `NO_COLOR` wins,
  `CLICOLOR_FORCE` forces, otherwise a real terminal without `TERM=dumb`.
- `converters` + `env` — one conversion semantics for every value
  source: `parse_bool`, `parse_human_int`/`format_human_int` (decimal
  K/M/G and binary Ki/Mi/Gi suffixes, exact integer arithmetic), and
  environment reads (`get_env`, `is_env_true`, `env_human_int`) where
  missing-or-blank counts as absent, plus a parse-only dotenv reader
  (it never mutates the process environment). Semantics mirror the
  `cells.cli` Python sister package.
- exit codes — `exit_code()` maps a finished flow to the process exit
  code: 0 success (including a menu session navigated out of), 130 user
  cancellation (128 + SIGINT, so scripts can tell it apart), 1 failure.
- `render::Banner` — the compact identity block (name, version,
  tagline, author) a program shows when run bare.
- `session` — a `Session` bundles input, output, and a `ColorChoice`
  (`Auto`/`Always`/`Never`, e.g. from a `--color` flag) so menus, forms,
  and rendering in one program share one policy and one pair of
  channels; menu actions receive the session, so their prompts never
  open a hidden second channel.

## In development for 0.4.0 (on the `wip/0.4.0` branch)

A `resolver` module: declarative source precedence for argument values
(cli > env > config > prompt > default, order parameterised, `cli`
first and `default` last), with every source sharing the same converter
— previously argv values were validated by the parser and prompt values
by `ask_parsed`, but env/config values were each handler's own problem.
A present-but-invalid winning value is an error, never a silent
fallthrough, and the resolution reports which source supplied the
value.

## Demo

`cli-kit-demo` is the reference binary:

```sh
cargo run -p cli-kit-demo -- status     # clap path
cargo run -p cli-kit-demo -- greet Ada  # clap path, value supplied
cargo run -p cli-kit-demo               # in a terminal: menu path
```

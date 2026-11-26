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

- cli-kit has **zero dependencies** and never imports a parser. Swap clap
  for something smaller later and nothing here changes.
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

- `menu` — static `MenuSpec`/`MenuItem` declarations, `run_menu`,
  `run_submenu`. Declaration order is operator workflow order.
- `prompt` — `ask_text`, `ask_yes_no`, `select_one`. Reserved words
  navigate (`q`/`cancel` = back, `qq`/`quit` = exit) and travel as a typed
  `PromptFlow` interrupt, never as stringly-typed errors.
- `render` — `Tone`, `Table`, `KvRow`, `status_badge`, section headings.
  Colour policy: `NO_COLOR` wins, `CLICOLOR_FORCE` forces, otherwise a
  real terminal without `TERM=dumb`.

## Demo

`cli-kit-demo` is the reference binary:

```sh
cargo run -p cli-kit-demo -- status     # clap path
cargo run -p cli-kit-demo -- greet Ada  # clap path, value supplied
cargo run -p cli-kit-demo               # in a terminal: menu path
```

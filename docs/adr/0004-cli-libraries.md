# ADR 0004: Command-line parsing and terminal input

- Status: Accepted (issue #5, option A, accepted by Dominik on 2026-12-16)
- Issue: [#5](https://github.com/dominik-skorka/gomoku-rs/issues/5)

## Context

The Python CLI uses `click` for arguments, `rich` for coloured output and
`termios`/`tty` for single key presses in `playback` (arrow keys, `q`).
The Rust binary `gomoku` needs the phase 1 subset: `play` and `playback`
with Python's option names, defaults, ranges and exit codes (2 for usage
errors), and arrow keys in `playback`.

The workspace forbids `unsafe` code, so raw terminal mode cannot be set
through `libc` calls written in this repository.

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. `clap` 4 (derive) + `crossterm` 0.29 (`events` only) | Ecosystem standard; generated `--help`; value ranges and errors with exit code 2; portable raw mode and key events, Windows included | About 30 transitive crates in the Linux build |
| B. Standard library only | No new dependencies | Hand-written argument parsing and help; raw mode needs `unsafe` (forbidden), so `playback` could only read lines |
| C. `clap` + `termion` | Smaller terminal crate | Unix only |

## Decision

Option A.

- `clap` with `derive`; `crossterm` with `default-features = false,
  features = ["events"]`: raw mode and key events only, no `derive_more`,
  bracketed paste or extra Windows features.
- Only `gomoku-cli` depends on them; the library crates are unchanged.
- Colours are plain ANSI SGR codes written by `display.rs`, only when stdout
  is a terminal (`std::io::IsTerminal`), so no styling crate is a direct
  dependency (`anstyle`, which `clap` brings, was considered in the plan and
  is not needed for ten fixed codes).
- Raw mode is on only while `playback` waits for a key, as in Python. A guard
  turns it off when dropped, so it is also restored on an error or a panic
  unwinding.
- When stdin is not a terminal, `playback` reads line commands (`n`, `p`,
  `q`; end of input quits) instead of failing like Python (decision
  2026-12-16). This makes it testable and scriptable.

## Consequences

- 31 crates are added to the Linux build graph (`cargo tree -p gomoku-cli
  -e normal`): anstream, anstyle, anstyle-parse, anstyle-query, bitflags,
  clap, clap_builder, clap_derive, clap_lex, colorchoice, crossterm,
  document-features, errno, heck, is_terminal_polyfill, libc,
  linux-raw-sys, litrs, lock_api, log, mio, parking_lot, parking_lot_core,
  rustix, scopeguard, signal-hook, signal-hook-mio, signal-hook-registry,
  smallvec, strsim, utf8parse. `Cargo.lock` also lists Windows-only crates
  that are not built on Linux.
- Usage errors print clap's format (`error: invalid value for '--black':
  ...`, usage line, exit code 2), not click's; the messages after the option
  name follow Python's wording.
- `--help` texts are the doc comments of the argument structs in `main.rs`.

## Validation

- `crates/gomoku-cli/tests/play.rs` and `tests/playback.rs` run the built
  binary: option parsing, exit codes, recording, piped playback.
- The terminal path of `playback` (raw mode, arrow keys, restoring the
  terminal) is checked by hand in a pseudo-terminal; the steps are in the
  pull request of #5.

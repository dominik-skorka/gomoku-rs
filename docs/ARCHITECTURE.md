# Architecture

`gomoku-rs` ports the Python implementation
[`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku) to Rust.
The Python code at the reference commit in [PARITY.md](PARITY.md) is the
specification; this document maps the Rust code onto it.

## Crates

Three crates; each depends only on the ones above it
([ADR 0001](adr/0001-workspace-layout.md)).

```mermaid
flowchart TD
    cli["gomoku-cli<br/>binary gomoku: play, playback"] --> brain["gomoku-brain<br/>brains, evaluation, move generation"]
    cli --> core["gomoku-core<br/>board, rules, game loop, settings, recordings"]
    brain --> core
```

| Crate | Responsibility | Python counterpart |
|---|---|---|
| `crates/gomoku-core` | `Board`, rules and win detection, `Game` loop, `Settings` from `gomoku.toml`, `GameRecorder` and recordings | `packages/gomoku` |
| `crates/gomoku-brain` | `random`, `minimax`, `negamax`; `Evaluator`, `MoveGenerator`; brain aliases | `packages/gomoku-brain` |
| `crates/gomoku-cli` | `gomoku play`, `gomoku playback` | `packages/gomoku-cli` |

## Main types

| Type | Crate | Role | Python |
|---|---|---|---|
| `Stone`, `Move`, `GameConfig`, `GameResult` | core | Values; `Move` prints as `H8` | `gomoku.models` |
| `Board` | core | Immutable board; `place_stone` returns a new board or `MoveError` | `gomoku.board.Board` |
| `check_winner`, `game_status` | core | Win and draw detection | `gomoku.rules` |
| `Player` (trait) | core | `name()`, `get_move(&Board, Stone) -> Move` | `interfaces.Player` |
| `GameObserver` (trait) | core | `on_move`, `on_game_end` | `interfaces.GameObserver` |
| `Game` | core | Alternates two players, checks moves, notifies observers; `play_turn` / `play` | `gomoku.game.Game` |
| `GameRecorder`, `GameRecord` | core | Writes the recording after every move and its `.md5sum` at the end; `load_record` reads one | `gomoku.recorder` |
| `Settings` | core | `[game]`, `[recording]`, raw `[brains]` from `gomoku.toml` | `gomoku.settings.GomokuSettings` |
| `Evaluator`, `MoveGenerator` | brain | Closed enums with Python's names (`pattern`, `pattern_open3`, `radius`) ([ADR 0003](adr/0003-brain-api.md)) | `gomoku.strategies` |
| `MinimaxBrain`, `NegamaxBrain`, `SearchSettings` | brain | Full-width search, Python's candidate order and tie-break | `gomoku_brain.minimax`, `negamax` |
| `RandomBrain` | brain | Seeded `SplitMix64` | `gomoku_brain.random` |
| `BrainSpec`, `resolve_spec` | brain | A brain name or `[brains.<alias>]` to a validated brain; `build(seed)` | `gomoku_brain.resolve_brain` |
| `PlayerSpec`, `Resolved` | cli | `NAME[,KEY=VALUE...]` on the command line; `keyboard` | `gomoku_cli.brain_spec` |
| `KeyboardPlayer` | cli | Human `Player` reading `H8` | `gomoku_cli.keyboard` |

Errors are typed enums in the library crates (`ConfigError`, `MoveError`,
`GameError`, `RecordError`, `SettingsError`, `BrainError`); the CLI turns them
into messages and exit codes.

## `gomoku play`

```mermaid
sequenceDiagram
    participant U as User
    participant C as gomoku-cli
    participant S as Settings
    participant B as gomoku-brain
    participant G as Game
    participant R as GameRecorder
    U->>C: gomoku play --black minimax,depth=2 --white random
    C->>S: from_file(--config) or load()
    C->>C: parse player specs (spec.rs)
    C->>B: resolve_spec(alias table + overrides)
    B-->>C: BrainSpec, built into Box<dyn Player>
    C->>R: GameRecorder::new (if recording)
    loop until win or draw
        C->>G: play_turn()
        G->>B: get_move(board, stone)
        G->>R: on_move (rewrites the JSON)
        C->>U: move number, board (display.rs)
    end
    G->>R: on_game_end (final JSON + .md5sum)
    C->>U: result, recording path
```

- Options, defaults and texts follow Python's `play`; `--seed N` (Rust only)
  seeds random players, Black with `N`, White with `N + 1`.
- The recording's `provider` is the player text as typed and `settings` are
  the resolved settings in Python's field order, so Python reads Rust
  recordings (round trip in [PARITY.md](PARITY.md)).
- An illegal move from a player prints `Error: Invalid move ...` and ends the
  game with exit code 0, as in Python. Closed keyboard input ends it with
  exit code 1.

## `gomoku playback`

`load_record` reads the file; every move is checked to be legal before
anything is shown. The navigator keeps an index in `0..=moves`, rebuilds the
board up to it, and prints the board, the move line and, at the end, the
result. Keys come from a `KeySource`: `TerminalKeys` (crossterm, raw mode
only while waiting for a key) when stdin is a terminal, `LineKeys` (`n`,
`p`, `q`) otherwise ([ADR 0004](adr/0004-cli-libraries.md)).

## Parity

Deterministic brains choose the same moves as Python. Golden fixtures
exported from Python by `tools/parity/export_fixtures.py` are replayed by the
tests of each crate; see [PARITY.md](PARITY.md) for the procedure and the
accepted differences.

## Decisions

- [ADR 0001](adr/0001-workspace-layout.md): workspace with three crates.
- [ADR 0002](adr/0002-parity-fixtures.md): parity fixtures exported from Python.
- [ADR 0003](adr/0003-brain-api.md): brains, evaluators and move generators.
- [ADR 0004](adr/0004-cli-libraries.md): command-line parsing and terminal input.

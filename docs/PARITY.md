# Parity with the Python implementation

`gomoku-rs` is checked against the Python reference implementation
[`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku) with
golden fixtures: JSON files exported from the Python code and replayed by
Rust tests. The Python code is the specification unless an issue accepts a
difference (AGENTS.md P2).

## Reference commit

| | |
|---|---|
| Repository | <https://github.com/dominik-skorka/gomoku> |
| Commit | `57bead3394ff23b77094419eebf1bc186292ae50` (2026-12-15) |
| Generator | `tools/parity/export_fixtures.py`, `generator_version` 1 |

The commit is also recorded in `tests/fixtures/parity/manifest.json`; the
generator refuses to run against another commit unless given
`--update-reference`. Changing the reference commit or regenerating the
fixtures is its own issue, with every changed expectation explained.

## Fixtures

All in `tests/fixtures/parity/`, never edited by hand.

| File | Content | Rust test |
|---|---|---|
| `rules.json` | Move sequences with Python's `get_game_status` after every move: edge cases (each direction, edges, corners, overlines, a move completing two lines, White winning, one short of a win), a full-board draw, seeded random playouts on several board sizes and win lengths | `crates/gomoku-core/tests/parity_rules.rs` |
| `notation.json` | `Move.position` for every cell of a 25x25 board | `parity_models.rs` |
| `config.json` | `GameConfig` accept/reject verdicts for board_size 0-27, win_length 0-28 | `parity_models.rs` |
| `settings.json` | TOML snippets with the values `GomokuSettings` reads, or the first failing field | `parity_settings.rs` |
| `settings/gomoku.toml` | The Python repository's own config file | `parity_settings.rs` |
| `recordings/` | Games recorded by Python's `GameRecorder` with a fixed clock: a win, a draw (5x5), a partial game; player settings with keys in non-alphabetical order and a float; `.md5sum` files | `parity_recordings.rs` |
| `manifest.json` | Reference commit, generator version, playout seeds | (generator) |

Rust must also re-serialize every fixture recording byte for byte; that is
stronger than the compatibility goal (either side loads the other's files)
and catches format drift early. Player settings keep their key order
(`serde_json` with `preserve_order`), as Python writes them in field order.

The generator refuses to run if the Python checkout is not at the pinned
commit or has uncommitted changes (both checks skipped only with
`--update-reference`, in a regeneration issue).

## Regenerating the fixtures

Needs a checkout of the Python repository with its environment (`uv sync`):

```bash
git -C ../gomoku checkout 57bead3394ff23b77094419eebf1bc186292ae50
(cd ../gomoku && uv sync --all-packages --frozen)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku \
  python -I tools/parity/export_fixtures.py
git diff --exit-code tests/fixtures/parity
```

At the reference commit the last command prints nothing: the generator is
deterministic.

## Rust-to-Python recording round trip

Not run in CI (CI has no Python). Run it when the recording code changes:

```bash
rm -rf /tmp/gomoku-rs-roundtrip
cargo run -p gomoku-core --example record_scripted_game -- /tmp/gomoku-rs-roundtrip
(cd /tmp/gomoku-rs-roundtrip && md5sum -c ./*.md5sum)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku python -I -c "
import pathlib
from gomoku.recorder import load_record
path = next(pathlib.Path('/tmp/gomoku-rs-roundtrip').glob('*.json'))
record = load_record(path)
print(path.name, len(record.moves), 'moves, winner', record.result.winner)
"
```

## Known, accepted differences

| Area | Python | Rust |
|---|---|---|
| `Board.place_stone` on an occupied or off-board cell, or with `EMPTY` | Not checked (callers check) | Returns `MoveError` |
| `check_winner` with an off-board last move | `IndexError` | `None` |
| Lax coercion in `gomoku.toml` | All of pydantic's lax mode | Integers as TOML integers, integral floats up to 10^15, or strings `[+-]?digits(_digits)*(.0+)?` after trimming (`"9"`, `"+9"`, `"1_0.0"`); booleans as `true`, `0`/`1`, `0.0`/`1.0` and pydantic's words (`yes`, `off`, ...); pinned in `settings.json`. Anything else is rejected, which may reject a rare value Python accepts |
| Recording fields Python accepts but never writes | Naive or Unix-integer timestamps, string-typed numbers | Rejected (Rust reads everything Python writes) |
| Integers above 2^64 in player settings | Exact | Read and written back as float, e.g. `1e+20` (no brain setting is that large) |
| Wall clock stepping back between moves | Negative `think_time_ms` fails validation, `record_move` raises | `think_time_ms` written as 0 |
| `[brains]`, `[evaluation]`, `[bitboard]`, `[diagnostics]`, `[api]` | Validated | Accepted without validation (brains come with #4) |
| `GOMOKU_*` overrides of single settings | Supported | Only `GOMOKU_CONFIG` |

## Reporting a mismatch

A mismatch is a defect in one of the two implementations until proven
otherwise (AGENTS.md P2). Report it in an issue with the position (move
list), board size, win length or settings, side to move, both results, and
the fixture case name. Do not change a fixture to make Rust pass.

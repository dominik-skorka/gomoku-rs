# ADR 0006: Search board traits, SearchState, Zobrist keys and the transposition table

- Status: Accepted (issue #15 and its plan, option D, accepted by Dominik on 2026-12-16)
- Issue: [#15](https://github.com/dominik-skorka/gomoku-rs/issues/15), part of the `alphabeta` port [#14](https://github.com/dominik-skorka/gomoku-rs/issues/14)
- Extends: [ADR 0005](0005-strategy-traits.md), which deferred the board traits

## Context

Python's `alphabeta` searches one mutable position instead of copying the
board at each node:
- **Search board.** `SearchState` has `make` and `unmake`, and keeps an
  incremental Zobrist hash.
- **Transposition table.** `TranspositionTable` stores search results by
  that hash.
- **Protocols.** In `gomoku/interfaces.py`, `SearchBoard` extends
  `BoardView`. Evaluators and move generators read any `BoardView`.

In Rust, `Evaluator` and `MoveGenerator` took `&Board`, so a search over a
mutable board would have to copy it into a `Board` at every leaf.

The move parity of the port (AGENTS.md P2) needs the same ordering inputs as
Python, and the TT's replacement rules decide which stored moves the search
sees. The key values do not matter to parity: entries are compared by the
full 64-bit key, so a different key table changes a move only on a hash
collision.

## Alternatives

How evaluators and move generators read any board:

| Option | Pros | Cons |
|---|---|---|
| D. `&dyn BoardView`, with a required `cells()` slice | The strategy traits stay dyn-compatible, so `Box<dyn Evaluator>` from ADR 0005 keeps working. One virtual call per evaluation, because the evaluator reads the slice. Smallest change | The row-major `Stone` slice becomes part of the trait contract |
| G. Generic method `evaluate<B: BoardView + ?Sized>` | No virtual call | The strategy traits are no longer dyn-compatible; this reverses part of ADR 0005 |
| A. Board type as a trait parameter, `Evaluator<B = Board>` | Static dispatch | A third generic parameter on every brain |

Zobrist keys:

| Option | Pros | Cons |
|---|---|---|
| Python's values (port Mersenne Twister seeding, or a generated table) | Hashes comparable with Python | Runtime or generated-data cost for no parity benefit |
| Own table computed at compile time (`const fn` SplitMix64) | No initialisation, no data file; fastest | Hashes differ from Python's |

## Decision

- **Board traits.** `gomoku_core::BoardView` has three required methods:
  `size()`, `cells() -> &[Stone]` (row-major, `size * size` cells) and
  `stone_count()`. It provides `get`, `at`, `is_valid_move`, `occupied`
  (row-major) and `is_full`. `SearchBoard: BoardView` adds
  `make(Move, Stone) -> Result<(), MoveError>` and
  `unmake() -> Option<(Move, Stone)>`. Both are checked, so a wrong caller
  gets an error instead of a corrupt state. `Board` implements `BoardView`.
- **Strategies on any view: option D.** `Evaluator::evaluate` and
  `MoveGenerator::candidates` take `&dyn BoardView`. `evaluate::evaluate`
  and `candidates::radius` take `&(impl BoardView + ?Sized)`.
- **`gomoku_brain::SearchState`** holds a flat cell vector, the stone count,
  the hash and an undo stack. `make` and `unmake` are O(1) and update the
  hash incrementally; each flips `SIDE_KEY`, as in Python. Python's
  bitboards, evaluation stack and candidate memo are not ported: they serve
  its kernels and change speed, not results.
- **Zobrist keys** are Rust's own, chosen for speed (decision 2026-12-16,
  Dominik): a 25x25x2 table plus `SIDE_KEY`, filled at compile time by a
  `const fn` SplitMix64 with a fixed seed.
- **`TranspositionTable`** keeps Python's rules: depth-preferred
  replacement, two generations of `max_entries` (default 500,000),
  promotion of an old hit on probe, `ext_left` in the entry, probe and hit
  counters, and `len`. The maps use an identity hasher, because the keys
  are already uniformly random. Scores are `i64` (ADR 0003).

## Consequences

- **Public API change:** a custom `Evaluator` or `MoveGenerator` takes
  `&dyn BoardView` instead of `&Board`. Callers passing `&Board` compile
  unchanged.
- **Comparing with Python:** hashes and TT contents cannot be compared
  with Python's directly. Parity is checked on moves and scores, as before.
- **Speed:** if a later benchmark shows the virtual `cells()` call or the
  missing caches matter, option G or Python's caches can be added under a
  new decision.

## Validation

- Unit tests port Python's `test_zobrist.py` and the applicable parts of
  `test_search_state.py`.
- `crates/gomoku-brain/tests/search_state.rs`, on every `positions.json`
  position, checks that:
  - the incremental hash equals `hash_board`;
  - make/unmake restore the position;
  - the pattern evaluator and the radius generator read a `SearchState`
    exactly like the equal `Board`.

  Seeded random make/unmake walks on 5x5 to 25x25 boards keep the hash
  consistent.
- All parity suites pass with fixtures and assertions unchanged. The only
  test edits are the parameter types of the test strategies in
  `custom_strategies.rs`.
- `bench_depth3`, in the same container (5 runs, median):

  | Brain | Before | After |
  |---|---|---|
  | minimax | 0.643 s | 0.593 s |
  | negamax | 0.606 s | 0.594 s |
  | `alphabeta_basic` | 0.131 s | 0.123 s |

  There is no slowdown.

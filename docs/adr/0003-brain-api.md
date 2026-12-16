# ADR 0003: Brains, evaluators and move generators in Rust

- Status: Accepted (plan of #4, option A, accepted by Dominik on 2026-12-16); superseded in part (evaluators and move generators as closed enums) by [ADR 0005](0005-strategy-traits.md)
- Issue: [#4](https://github.com/dominik-skorka/gomoku-rs/issues/4)

## Context

Python's `gomoku-brain` builds brains from settings models and looks up
evaluators and move generators by name in `gomoku.strategies`, a registry
open to plug-ins (`register_evaluator`, `register_move_generator`). Brain
aliases come from `[brains.<alias>]` tables in `gomoku.toml`, validated by
pydantic only when an alias is used.

Phase 1 of the Rust port needs two evaluators (`pattern`, `pattern_open3`),
one move generator (`radius`) and three brains (`minimax`, `negamax`,
`random`), with the same names and the same settings rules, and no plug-ins.

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. Closed enums (`Evaluator`, `MoveGenerator`) parsed with `FromStr` | Simple; no allocation or dynamic dispatch at every search node; `match` is checked for exhaustiveness; names and the error listing them in one place | Adding a strategy edits the enum |
| B. Name registry of functions (`fn` pointers or `Box<dyn Fn>`) | Mirrors Python; open to extension | Global mutable state or a registry passed around; more lifetime and `Send` plumbing; nothing needs it in phase 1 |

## Decision

Option A.

- `Evaluator::{Pattern, PatternOpen3}` and `MoveGenerator::Radius` carry
  Python's names (`name()`, `FromStr`, `Display`). An unknown name is
  `BrainError::UnknownEvaluator` / `UnknownMoveGenerator`, listing the
  registered names as Python does.
- The pattern evaluation is one function with a `PatternWeights` value
  (Python's `PatternWeights`); `pattern_open3` is the same function with
  `open_three_bonus = 3_000`.
- Scores are `i64`, not `f64`: Python accumulates integer terms in a float,
  all below 2^53, so the ordering and ties of moves are identical.
- `MinimaxBrain` and `NegamaxBrain` share `SearchSettings` (depth 1-10,
  evaluator, move generator). Each has `choose(&Board, Stone) ->
  Result<Move, BrainError>` and implements `gomoku_core::Player`, whose
  `get_move` cannot fail: a full board or an empty side is outside that
  contract and panics with a message; `choose` returns `BrainError::NoMove`.
  The searches copy the board for each move (`Board::place_stone` returns a
  new board, as in Python), so no state needs restoring.
- `RandomBrain` uses an own `SplitMix64` generator (decision of 2026-12-16:
  no `rand` dependency), seeded explicitly or from `RandomState`'s
  operating-system randomness.
- `resolve_spec(name, &brains)` returns a `BrainSpec` (type and validated
  settings) and `BrainSpec::build(seed)` the brain; `resolve_brain` does
  both. A name is first an alias, then a type, as in Python. Brain types of
  later phases (`alphabeta`, `threat`, `mcts`) are known names that give
  `BrainError::NotYetAvailable`, so the Python repository's `gomoku.toml`
  loads and its phase 1 aliases work. `gomoku-core` keeps `[brains]` as raw
  TOML (`Settings::brains`) and does not interpret it.

## Consequences

- A new evaluator or generator is a new enum variant plus its name; a
  plug-in mechanism would be a new ADR (option B or a trait object
  registry) when a phase needs it.
- Settings coercion follows pydantic: integers use `gomoku-core`'s lax
  rules, and a depth also accepts a boolean (`true` is 1), as pydantic's lax
  `int` does.
- Without Python's incremental `SearchState` evaluation cache the searches
  evaluate each leaf from scratch. A depth-3 move on a 15x15 middle-game
  position takes about 0.8-0.9 s in a release build (`examples/bench_depth3.rs`),
  against about 22 s in Python; the cache is not needed in phase 1.

## Validation

- `parity_candidates`, `parity_evaluate`, `parity_brain_settings`,
  `parity_brains` and `parity_games` in `crates/gomoku-brain/tests/` replay
  fixtures exported from Python (`docs/PARITY.md`).
- `registry` and `random` tests cover aliases, errors and seeding.

# ADR 0005: Evaluator and MoveGenerator as traits

- Status: Accepted (issue #10 and its plan, option S, accepted by Dominik on 2026-12-16)
- Issue: [#10](https://github.com/dominik-skorka/gomoku-rs/issues/10)
- Supersedes: the strategy part of [ADR 0003](0003-brain-api.md) (closed enums)

## Context

ADR 0003 made `Evaluator` and `MoveGenerator` closed enums with one
`match` per operation. That works, but the interface the searches depend on
exists only implicitly. `AGENTS.md` P2 asks for "explicit interfaces as
traits mirroring the Python protocols (`Player`/brain, `Evaluator`,
`MoveGenerator`, board views)". Python's `gomoku/interfaces.py` defines
`Evaluator` and `MoveGenerator` as protocols that the searches depend on.
Reading the code, Dominik could not find the brain interfaces.

The brain interface itself is `gomoku_core::Player`, as in Python, where a
brain is a `Player`. It needs no separate trait (decision 2026-12-16).

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| S. Traits; brains generic over them with defaults (`MinimaxBrain<E = PatternEvaluator, G = RadiusGenerator>`); blanket impls for `&T` and `Box<T>` | Explicit interfaces; static dispatch, no cost at the leaves; idiomatic Rust; `Box<dyn Evaluator>` still possible | Type parameters in signatures |
| D. Traits; brains hold `Box<dyn Evaluator>` / `Box<dyn MoveGenerator>` | Simplest types; runtime choice | A virtual call per leaf and a heap allocation per brain on the hot path |
| Keep the enums (ADR 0003) | No change | Interface stays implicit; conflicts with P2 |

## Decision

Option S.

- The traits are `Evaluator::evaluate(&self, &Board, Stone) -> i64` and
  `MoveGenerator::candidates(&self, &Board, Stone) -> Vec<Move>`. Their rustdoc
  states Python's contracts: higher is better for `stone`; `|score| <= 99_000`;
  at least one empty cell on a non-full board; the order decides ties;
  stateless. There is no `Send + Sync` bound until a phase threads the
  searches.
- `PatternEvaluator` (weights `pattern` or `pattern_open3`) and
  `RadiusGenerator` (distance 2 by default) implement them by calling the
  existing functions, so scores and candidate order are unchanged.
- The enums are renamed `EvaluatorName` and `MoveGeneratorName`. They stay as
  Python's names for `gomoku.toml`, the CLI and recordings, and
  `evaluator()` / `generator()` give the implementation. `SearchSettings`
  keeps holding names.
- `MinimaxBrain::new(SearchSettings)` and `NegamaxBrain::new(SearchSettings)`
  build the default-typed brains. `with_strategies(depth, evaluator,
  generator)` takes any implementations. `settings()` is replaced by
  `depth()`, `evaluator()` and `generator()`.

## Consequences

- A new strategy is a new type implementing a trait. Using it from
  `gomoku.toml` also needs a name in `EvaluatorName` / `MoveGeneratorName` and
  a matching type in `BrainSpec::build`. If several implementation types must
  be chosen at runtime, `Box<dyn ...>` works through the blanket impls; a
  plug-in registry would be a new decision.
- Public API changes: `Evaluator` / `MoveGenerator` are now traits; the enums
  are `EvaluatorName` / `MoveGeneratorName`; the brain constructors are as above.
- `BoardView` / `SearchBoard` traits come with the brains that need
  make/unmake search (later phases). Added by
  [ADR 0006](0006-search-board.md) (#15): the traits now take
  `&dyn BoardView` instead of `&Board`.

## Validation

- The parity suites pass with fixtures and assertions unchanged.
- `crates/gomoku-brain/tests/custom_strategies.rs` drives both searches with
  test-only strategies to hand-checked moves, including `Box<dyn ...>` and
  references.
- `examples/bench_depth3.rs` runs main and this change side by side in one
  container. Minimax medians: 0.608 s before, 0.575-0.586 s after. Negamax
  medians: 0.626 s before, 0.589-0.595 s after. There is no slowdown.

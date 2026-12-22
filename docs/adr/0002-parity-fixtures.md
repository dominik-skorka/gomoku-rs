# ADR 0002: Golden parity fixtures generated from the Python implementation

- Status: Accepted (plan of #3, accepted by Dominik on 2026-12-16)
- Issue: [#3](https://github.com/dominik-skorka/gomoku-rs/issues/3)

## Context

The Rust port must behave like the Python reference: the same game status
after every move now, the same brain moves in #4. Rust tests need expected
values that do not come from the Rust code itself (AGENTS.md P2: independent
oracles), and CI runs only Rust.

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. Generator in this repository, run against a Python checkout with `uv run --project`; JSON fixtures committed | No change to the Python repository; fixtures reviewable in diffs; CI needs no Python | Generator depends on Python internals (`gomoku.rules`, `gomoku.recorder`) |
| B. Generator in the Python repository | Lives next to the code it exercises | Every fixture change needs a PR in another repository first |
| C. Run Python at test time (Rust test spawns Python) | Always current | CI needs Python and the other repository; tests slow and environment-dependent |
| D. Hand-written expected values | No tooling | Not independent of the author's reading of Python; does not scale to brain moves |

## Decision

Option A. `tools/parity/export_fixtures.py` imports the Python package and
writes JSON to `tests/fixtures/parity/`:

- expected values always come from Python functions; `random.Random(seed)`
  only chooses playout moves;
- output is byte-stable (sorted keys, one compact row per line for large
  files, fixed clock for recordings), so regeneration can be verified with
  `git diff --exit-code`;
- `manifest.json` pins the reference commit and records the playout seeds;
  the generator refuses another commit, or a Python checkout with
  uncommitted changes, unless `--update-reference` is given in a
  regeneration issue. Since #81 `review.json` has a pin of its own
  (`review_reference_commit`), used with `--only-review`.

## Consequences

- Fixtures (about 0.4 MB) are committed and change only through the
  generator, in a dedicated issue.
- A Python refactoring that renames what the generator imports breaks
  regeneration loudly, not silently.
- #4 extends the same generator with brain-move fixtures.

## Validation

- Rust parity tests replay every fixture (#3).
- Mutation checks during #3: changing the direction order, the overline
  rule or the sorting of `winning_moves` in `rules.rs` makes `parity_rules`
  fail.
- Regenerating at the reference commit reproduces the committed files.

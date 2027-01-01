# Project: Gomoku in Rust (`dominik-skorka/gomoku-rs`)

## P1. Repository

- Default branch: `main`. Do not rename it.
- Dominik's laptop: Ubuntu LTS, bash-compatible shell.
- Cargo workspace (resolver 3, edition 2024). Toolchain pinned in `rust-toolchain.toml`; follow the pinned versions, `Cargo.lock` and configuration in the repository. Do not bump the toolchain, dependencies or the lockfile only because newer releases exist; a bump is its own issue.
- Rust port of the Python reference implementation `dominik-skorka/gomoku`. Goals: learning Rust and an alternative architecture, with move-for-move parity as a regression cross-check between the two implementations.

| Path | Responsibility | Python counterpart |
|---|---|---|
| `crates/gomoku-core/` | Board, rules, win detection, settings, game recordings | `packages/gomoku/` |
| `crates/gomoku-brain/` | Brains, evaluation, move generation | `packages/gomoku-brain/` |
| `crates/gomoku-cli/` | Binary `gomoku`: `play`, `playback`, `match`, `review`, hidden `engine` worker | `packages/gomoku-cli/` |
| `crates/gomoku-api/` | Binary `gomoku-api`: REST API with its own contract (#163) | `packages/gomoku-fastapi/` |
| `tests/fixtures/parity/` | Golden parity fixtures exported from the Python implementation | none |
| `tools/parity/` | Fixture generator run against the Python repository (procedure in `docs/PARITY.md`) | none |
| `tools/coverage/` | Summary of the coverage report for CI (#100) | none |
| `tools/mutants/` | Mutation tests for CI (#102) | none |
| `tools/speed/` | Instruction counts of two checkouts for CI (#103) | `gomoku bench` |
| `tools/clients/` | API clients for CI (#163) | none |
| `Dockerfile`, `tools/image/` | Container image of `gomoku-api` and the check that CI runs on it (#94) | `packages/gomoku-fastapi/Dockerfile` |
| `CHANGELOG.md`, `scripts/version.sh` | News of each version; the version of the checkout | none |
| `gomoku.toml` | Repository configuration with the Python brain aliases (#59) | `gomoku.toml` |
| `docs/` | Architecture, parity verification, ADRs (`docs/adr/`) | `docs/` |

Before changes, read `README.md`, `docs/ARCHITECTURE.md`, the relevant ADRs, root `Cargo.toml`, `rust-toolchain.toml` and `.github/workflows/`. For behaviour being ported, read the Python source at the reference commit recorded in `docs/PARITY.md` first; the Python code is the specification unless an issue says otherwise.

### Phases

Done: phase 1 (#1), `alphabeta_basic` (#12), `alphabeta` (#14), `threat` (#27), `match`/`review` (#43), REST API (#75), quality (#104). Not started: `mcts`, the file opening book (#34). Do not implement scope outside the accepted issue or its parent issue.

### Releases

Skills: `prepare-release`, `publish-release`. The parent issue is dominik-skorka/gomoku-deploy#3. `release` waits only for the jobs of `ci.yml`: before accepting a release PR, look at the other workflows too.

- Version: `version` in `[workspace.package]` of the root `Cargo.toml`, and the four crates in `Cargo.lock` (`cargo update --workspace`); `scripts/version.sh` prints it. CI rejects a change of it in any other PR.
- Image: a release names the image of its commit `X.Y.Z` as well. Images are never replaced or deleted. If a release fails after that, rerun its job on the same commit; after a revert the number is used up.
- First release: 0.1.0.
- The highest matching row decides. Before 1.0.0 an incompatible change raises MINOR; Dominik decides on 1.0.0.

| Raises | Changes |
|---|---|
| MINOR | New feature or setting; a brain plays differently with the same settings (its own kind in the changelog, "Engines play differently"); incompatible change of the API, the CLI, `gomoku.toml` or the recording format |
| PATCH | Fix, speed without a change of play, documentation that users read |

## P2. Engineering conventions

- `unsafe_code = "forbid"` at workspace level. Lints `clippy::all` and `clippy::pedantic` as warnings, treated as errors in CI. Allow a specific lint only locally (`#[allow(...)]` with a reason) or in `[workspace.lints]` with a comment; never disable a lint group.
- Library crates return typed errors (`Result<T, E>` with an error enum); no `unwrap`/`expect`/`panic!` on input-dependent paths in library code. `expect` is acceptable for invariants, with a message stating the invariant. The CLI may convert errors for display.
- Public items of library crates have rustdoc comments; `cargo doc` runs with `-D warnings`.
- Keep explicit interfaces as traits mirroring the Python protocols (`Player`/brain, `Evaluator`, `MoveGenerator`, board views). Do not add generic abstraction layers ahead of the phase that needs them.
- Each brain lives in its own module in `crates/gomoku-brain/src/` (`minimax.rs`, `negamax.rs`, ...), mirroring the Python package; shared search code goes to `search.rs`, strategy traits and implementations to `strategies.rs`.
- Restore board state on search exit, including early returns and errors (prefer make/unmake guarded by scope, or search on copies).
- New dependencies need Dominik's approval in the issue (section 1). Prefer well-maintained crates from the Rust ecosystem; record the reason in the PR.
- Keep test oracles independent of production move generation, win detection and search.
- If a change introduces or reveals significant code duplication, point it out and propose a better solution; ask before taking that approach.
- Use the smallest coherent change that matches the existing architecture. ADRs state alternatives, consequences and validation.
- Do not require backward compatibility (API, config formats, saved games, own levels) before the first official release, unless the issue says so.

### Parity with the Python implementation

- Deterministic brains (`minimax`, `negamax`, and later deterministic brains) must choose the same move as Python for the same position, side to move and settings. This includes tie-breaking: port the Python candidate ordering exactly, not just the scores.
- `random` is seeded in Rust and is not part of move-for-move parity (decision 2026-12-16).
- Parity covers observable behaviour only: moves, scores, decision paths, recordings and CLI output. For internal details (hash keys, iteration order, data structures, error types) prefer the idiomatic and efficient Rust solution and record any visible consequence in `docs/PARITY.md`. Moves under a real-clock time limit are not compared; use the counting clock. Size workloads (CI game counts, benchmarks) for Rust, not for Python's limits.
- Parity fixtures are generated from the Python repository at a pinned commit by the script and procedure in `docs/PARITY.md`. Never hand-edit fixtures. Regenerating them, or changing the reference commit, is its own issue with the diff of changed expectations explained.
- A parity mismatch is a defect in one of the two implementations until proven otherwise. Report it with the position, settings, both moves and both scores; do not change the fixture to match Rust.

## P3. Checks

Run focused tests (e.g. `cargo test -p gomoku-core`), `cargo fmt` and `cargo clippy` during implementation. The required CI checks on the PR head are the full run (section 5); do not repeat them in a local fresh clone. Use the commands below when CI cannot run or to reproduce a CI failure:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
```

If CI commands change, follow CI. If the pinned toolchain cannot be installed, report `NOT RUN` and rely on GitHub Actions.

### Local tooling

- Rust is installed with `rustup`; `rust-toolchain.toml` selects the version automatically. Generating parity fixtures needs a checkout of `dominik-skorka/gomoku` with `uv` (see `docs/PARITY.md`).

### CI map

| Workflow | Trigger | Runs |
|---|---|---|
| `ci.yml` | PR, push to `main`, manual | `fmt` (on a PR also: only a release changes the version), `clippy`, `test`, `doc` on Linux; `image` (Docker image, not a required check); on a push to `main` only, after the others: `publish-image` publishes the checked image as `ghcr.io/dominik-skorka/gomoku-api-rust:sha-<commit>`, `release` publishes a merged `chore(release): vX.Y.Z` with its `test-results.zip` and skips other commits |
| `review.yml` | PR changing `crates/`, `Cargo.*` or the toolchain; manual | `gomoku review`: 20 games, `threat` at the PR base (`rev=`) versus the PR head |
| `match.yml` | PR label `match`; manual | 20-game review gate, then `gomoku match`: 1000 games with `--fail-if-weaker` |
| `deny.yml` | PR, push to `main`; advisories only: weekly, manual | `cargo deny check` with the rules in `deny.toml` (not a required check) |
| `vulnerabilities.yml` | PR, push to `main`, daily, manual | Known vulnerabilities of the crates in `Cargo.lock`, from OSV and from the crates' authors, with the action of `gomoku-deploy` (not a required check) |
| `coverage.yml` | PR changing Rust code, fixtures or the coverage tools; push to `main`; manual | Line coverage without the slow parity test files (`.config/nextest.toml`), no threshold (not a required check) |
| `mutants.yml` | PR changing `crates/` or the mutation test tools; manual | Changes the PR's lines one at a time; red when no test notices a change: add a test, or an entry with a reason in `.cargo/mutants.toml` (not a required check) |
| `speed.yml` | PR changing engine code, dependencies, the toolchain or the check; manual | Instructions of `threat_bench` and `alphabeta_bench` at the PR base versus the PR head; red when the same results need over 5% more: make it cheaper or give the reason in the PR (not a required check) |
| `clients.yml` | API changes; manual | Kotlin and Swift client play (not required) |

`review.yml` and `match.yml` pass `config=.github/gomoku-ci.toml` (no aliases) to both engines, so CI runs default brain settings regardless of the root `gomoku.toml`. They are not required checks.

When `deny.yml` reports a new advisory, open an issue: update the crate, or, if no fixed version exists or the project is not affected, add an `ignore` entry with the reason to `deny.toml`. When `vulnerabilities.yml` does, the same, but its exceptions are in `gomoku-deploy` (`actions/known-vulnerabilities/osv-scanner.toml`) and count here after a new pin of the action. Do not add either to an unrelated PR. GitHub switches the scheduled runs off after 60 days without repository activity; switch them on again under Actions.

Required checks: read them from the live ruleset (`gh api repos/{owner}/{repo}/rulesets`) and `.github/workflows/`; verify them for the exact PR head being merged and for the merge commit.

## P4. Review checklist (in addition to section 6)

- Behaviour differing from the Python reference without an issue that accepts the difference; tie-breaking or candidate ordering changed silently.
- Fixtures edited by hand, regenerated without explanation, or parity tests weakened, skipped or narrowed.
- Panics reachable from user input in library crates; `unsafe`; new dependencies without approval.
- Board state left modified after a search returns early.
- Scope outside the accepted issue or its parent issue.

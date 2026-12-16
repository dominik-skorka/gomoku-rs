# ADR 0001: Workspace layout with three crates

- Status: Accepted (plan of #2, accepted by Dominik on 2026-12-16)
- Issue: [#2](https://github.com/dominik-skorka/gomoku-rs/issues/2)

## Context

`gomoku-rs` ports the Python implementation `dominik-skorka/gomoku`, which is a
uv workspace of packages: `gomoku` (core), `gomoku-brain` (brains),
`gomoku-cli` and `gomoku-fastapi`. The port is verified by move-for-move
parity with Python, so reviewers constantly compare Rust code with the Python
code it ports. The core must not depend on the brains, and the brains must
not depend on the CLI.

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. Three crates: `gomoku-core`, `gomoku-brain`, `gomoku-cli` | Mirrors the Python packages one to one; the compiler enforces the dependency direction | Slightly more boilerplate (one `Cargo.toml` per crate) |
| B. One crate with modules | Simplest start, one compilation unit | Dependency direction not enforced; splitting later costs a refactor |
| C. Four crates, including an empty `gomoku-api` now | Final layout visible from the start | Empty crate for a later phase is speculative scope |

## Decision

Option A. Crates live in `crates/<name>`, share package metadata and lints
through `[workspace.package]` and `[workspace.lints]`, and use resolver 3 and
edition 2024. The toolchain is pinned in `rust-toolchain.toml`; `Cargo.lock`
is committed because the workspace builds a binary.

The REST API crate is added in the phase that implements the API.

## Consequences

- Parity reviews map a Rust crate to its Python package directly.
- `gomoku-core` cannot accidentally use brain code; shared abstractions that
  brains need (traits such as the evaluator or move generator) live in
  `gomoku-core`, as the protocols do in the Python `gomoku` package.
- Adding a crate means adding a directory under `crates/`; the workspace
  picks it up through the `crates/*` glob.

## Validation

- `cargo build --workspace --locked` and the four CI checks pass on the
  skeleton (#2).
- The dependency direction is checked in review of each later PR; a cycle
  fails to compile.

# gomoku-rs

A **Gomoku (Five in a Row)** engine in Rust: a port of the Python reference
implementation [`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku).

## About this project

Two goals:

- learning Rust;
- an alternative architecture for the same engine, with move-for-move parity
  as a cross-check: for the same position and settings, the deterministic
  brains of both implementations must choose the same move, so either one can
  catch regressions in the other.

The port proceeds in phases. Phase 1 (MVP, issue
[#1](https://github.com/dominik-skorka/gomoku-rs/issues/1)) covers the core
rules, the simple brains (`random`, `minimax`, `negamax`), a CLI,
documentation and CI. Stronger brains (`alphabeta`, `threat`, `mcts`) and a
REST API compatible with the existing web frontend come in later phases.

**Status:** `gomoku-core` has the board, rules, game loop, settings and
recordings; `gomoku-brain` has the `random`, `minimax` and `negamax` brains
with the `pattern` evaluation and the `radius` move generator. Both are
checked against fixtures exported from Python (see
[docs/PARITY.md](docs/PARITY.md)). No CLI commands yet.

## Layout

| Crate | Responsibility | Python counterpart |
|---|---|---|
| `crates/gomoku-core` | Board, rules, settings, game recordings | `packages/gomoku` |
| `crates/gomoku-brain` | Brains, evaluation, move generation | `packages/gomoku-brain` |
| `crates/gomoku-cli` | Binary `gomoku` | `packages/gomoku-cli` |

See [ADR 0001](docs/adr/0001-workspace-layout.md) for why the workspace is
split this way.

## Build and test

Install Rust with [rustup](https://rustup.rs/). The toolchain version is
pinned in `rust-toolchain.toml`; rustup installs it on the first `cargo` call.

```bash
cargo run -p gomoku-cli
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
```

CI (`.github/workflows/ci.yml`) runs the same four checks on every pull
request and on every push to `main`.

## Contributing

Work follows [AGENTS.md](AGENTS.md): every change starts from an accepted
issue and lands through a reviewed pull request.

## License

[MIT](LICENSE)

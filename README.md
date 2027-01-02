# gomoku-rs

A **Gomoku (Five in a Row)** engine in Rust: a port of the Python reference
implementation [`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku).

Part of the [Gomoku project](https://github.com/dominik-skorka/gomoku-deploy): start
there for the map of all repositories and the documentation of the whole.

## About this project

Two goals:

- learning Rust;
- an alternative architecture for the same engine, with move-for-move parity
  as a cross-check: for the same position and settings, the deterministic
  brains of both implementations must choose the same move, so either one can
  catch regressions in the other.

## Quick start

Install Rust with [rustup](https://rustup.rs/), then:

```bash
git clone https://github.com/dominik-skorka/gomoku-rs
cd gomoku-rs
cargo install --path crates/gomoku-cli --locked

# Play Black against the threat brain. Type moves like H8.
gomoku play --white threat
```

To play in the browser, run the whole website with
[gomoku-deploy](https://github.com/dominik-skorka/gomoku-deploy).

## Brains

| Brain | How it plays |
|---|---|
| `random` | Random legal moves |
| `minimax`, `negamax` | Full search to a fixed depth |
| `alphabeta_basic` | The moves of `negamax`, with fewer positions searched (Rust only) |
| `alphabeta` | Deeper search with pruning, move ordering and a search for forced wins |
| `threat` | Looks for forced wins of both sides first, otherwise plays `alphabeta` |
| `tictactoe` | Tic-tac-toe, three in a row on 3x3, at three levels; the best one never loses (Rust only) |

## Usage

### Command line

| Command | What it does |
|---|---|
| `gomoku play` | Plays a game: you against a brain, or two brains |
| `gomoku playback` | Replays a recorded game |
| `gomoku match` | Plays many games between two engines and reports which is stronger |
| `gomoku review` | Plays a few games and checks every move for tactical blunders |

```bash
# Two brains on a 9x9 board, recorded to ./recordings.
gomoku play --black minimax --white negamax --board-size 9 --record

# Brain settings go after its name.
gomoku play --black alphabeta,depth=4 --white threat,time_limit_s=2
```

Inside the repository, brains and `gomoku play` take their settings from
[`gomoku.toml`](gomoku.toml); elsewhere the built-in defaults apply. All options
and settings: [docs/CLI.md](docs/CLI.md).

### REST API

```bash
cargo run --release -p gomoku-api
```

The server listens on <http://127.0.0.1:8000>. It has no authentication, so keep
it on the local machine. Endpoints, limits, settings and Docker:
[docs/API.md](docs/API.md).

## Layout

| Crate | Responsibility | Python counterpart |
|---|---|---|
| `crates/gomoku-core` | Board, rules, settings, game recordings | `packages/gomoku` |
| `crates/gomoku-brain` | Brains, evaluation, move generation | `packages/gomoku-brain` |
| `crates/gomoku-cli` | Binary `gomoku` | `packages/gomoku-cli` |
| `crates/gomoku-api` | Binary `gomoku-api`: REST API | `packages/gomoku-fastapi` |

## Documentation

| Document | Content |
|---|---|
| [docs/CLI.md](docs/CLI.md) | Commands, options and brain settings |
| [docs/API.md](docs/API.md) | REST API, its limits, Docker image |
| [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) | Checks, CI and releases |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crates, types and how they work together |
| [docs/PARITY.md](docs/PARITY.md) | How parity with Python is checked, known differences |
| [docs/adr/](docs/adr/) | Architecture decisions |
| [CHANGELOG.md](CHANGELOG.md) | What changed in each version |

## Contributing

Work follows [AGENTS.md](AGENTS.md): every change starts from an accepted
issue and lands through a reviewed pull request. Before a pull request run:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The other checks are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## License

[MIT](LICENSE)

## AI diligence statement

This project is developed with AI assistance. See the
[AI diligence statement of the project](https://github.com/dominik-skorka/gomoku-deploy#ai-diligence-statement).

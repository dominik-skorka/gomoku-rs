# Changelog

What changes for users of the engines, the CLI and the REST API, newest version first. A version has a section `## X.Y.Z - YYYY-MM-DD`, written by the pull request that releases it; its text becomes the text of the [GitHub Release](https://github.com/dominik-skorka/gomoku-rs/releases). Versions follow [Semantic Versioning](https://semver.org/).

## 0.1.0 - 2026-12-24

The first release of the Rust port of [gomoku](https://github.com/dominik-skorka/gomoku).

- Engines `random`, `minimax`, `negamax`, `alphabeta` and `threat`, and `alphabeta_basic`, which only this port has. For the same position and settings `minimax`, `negamax`, `alphabeta` and `threat` choose the same move as in Python, as long as no time limit ends the search. The `gomoku.toml` of the two repositories set `alphabeta` and `threat` differently. `mcts` is not ported.
- The program `gomoku`: play in the terminal, replay a recorded game, let engines play a match, and check them for tactical blunders.
- The server `gomoku-api`: the part of the Python server's REST API that the [page](https://github.com/dominik-skorka/gomoku-web) uses. It has no sessions, no analysis and no diagnostics, and does not offer `alphabeta_basic`; [PARITY.md](https://github.com/dominik-skorka/gomoku-rs/blob/v0.1.0/docs/PARITY.md) lists the differences. It is also a container image for `linux/amd64`.
- Settings from `gomoku.toml`, options or, for one move, the request. The server also reads its `[api]` settings from environment variables `GOMOKU_API__*`.

The programs are built from source; see [README.md](https://github.com/dominik-skorka/gomoku-rs/blob/v0.1.0/README.md).

# Changelog

What changes for users of the engines, the CLI and the REST API, newest version first. A version has a section `## X.Y.Z - YYYY-MM-DD`, written by the pull request that releases it; its text becomes the text of the [GitHub Release](https://github.com/dominik-skorka/gomoku-rs/releases). Versions follow [Semantic Versioning](https://semver.org/).

## 0.2.1 - 2026-12-26

The engines, the program and the REST API work as in 0.2.0.

- Fixed: the libraries `rustix` 1.1.7 and `smallvec` 1.16.7 replace versions with four published security advisories, three of low and one of medium severity ([#152](https://github.com/dominik-skorka/gomoku-rs/pull/152)).
- README links to [gomoku-deploy](https://github.com/dominik-skorka/gomoku-deploy), the entrance to the whole project ([#149](https://github.com/dominik-skorka/gomoku-rs/pull/149)).

## 0.2.0 - 2026-12-25

The same changes as in [gomoku 0.7.0](https://github.com/dominik-skorka/gomoku/releases/tag/v0.7.0), as far as this port has these parts.

Changes of the REST API that a client may notice:

- `minimax` and `negamax` now end near the server's `max_time_limit_s` (10 seconds by default), as `alphabeta` and `threat` did before. They play the move of the last depth they finished, so with a large depth it may be a weaker move than in 0.1.0 ([#147](https://github.com/dominik-skorka/gomoku-rs/pull/147)).
- A request no longer waits without end for a free core: after the time limit and one second it is answered with status 429, `server_busy` and `Retry-After`; only with `max_time_limit_s = 0` it still waits without end. `[api] max_parallel_searches` sets how many searches run at once; by default it is still one per CPU core ([#147](https://github.com/dominik-skorka/gomoku-rs/pull/147)).
- `probe_threads` of a request is cut to the server's own value for that engine ([#147](https://github.com/dominik-skorka/gomoku-rs/pull/147)).

New:

- `time_limit_s` for `minimax` and `negamax`, also in `gomoku.toml` and in the program. Without it they choose the same moves as before. Recorded games and match reports name the setting ([#147](https://github.com/dominik-skorka/gomoku-rs/pull/147)).

Internal: rules for contributors ([#143](https://github.com/dominik-skorka/gomoku-rs/pull/143), [#145](https://github.com/dominik-skorka/gomoku-rs/pull/145)).

## 0.1.0 - 2026-12-24

The first release of the Rust port of [gomoku](https://github.com/dominik-skorka/gomoku).

- Engines `random`, `minimax`, `negamax`, `alphabeta` and `threat`, and `alphabeta_basic`, which only this port has. For the same position and settings `minimax`, `negamax`, `alphabeta` and `threat` choose the same move as in Python, as long as no time limit ends the search. The `gomoku.toml` of the two repositories set `alphabeta` and `threat` differently. `mcts` is not ported.
- The program `gomoku`: play in the terminal, replay a recorded game, let engines play a match, and check them for tactical blunders.
- The server `gomoku-api`: the part of the Python server's REST API that the [page](https://github.com/dominik-skorka/gomoku-web) uses. It has no sessions, no analysis and no diagnostics, and does not offer `alphabeta_basic`; [PARITY.md](https://github.com/dominik-skorka/gomoku-rs/blob/v0.1.0/docs/PARITY.md) lists the differences. It is also a container image for `linux/amd64`.
- Settings from `gomoku.toml`, options or, for one move, the request. The server also reads its `[api]` settings from environment variables `GOMOKU_API__*`.

The programs are built from source; see [README.md](https://github.com/dominik-skorka/gomoku-rs/blob/v0.1.0/README.md).

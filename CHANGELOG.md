# Changelog

What changes for users of the engines, the CLI and the REST API, newest version first. A version has a section `## X.Y.Z - YYYY-MM-DD`, written by the pull request that releases it; its text becomes the text of the [GitHub Release](https://github.com/dominik-skorka/gomoku-rs/releases). Versions follow [Semantic Versioning](https://semver.org/).

## 0.4.0 - 2027-01-02

New:

- Tic-tac-toe, three in a row on a 3x3 board: the brain `tictactoe` with the setting `strength`, `easy` (a random cell), `medium` (wins or blocks if it can) or `hard` (never loses; the default). It plays over the API and in `gomoku play`, and nothing but this game; `gomoku match` and `gomoku review` refuse it ([#181](https://github.com/dominik-skorka/gomoku-rs/pull/181)).
- `POST /v1/move` takes `win_length`, 5 by default. Boards start at 3x3 instead of 5x5, in the API, `gomoku play`, `gomoku.toml` and recordings ([#180](https://github.com/dominik-skorka/gomoku-rs/pull/180)).
- `[api] max_searches_per_client` limits how many searches of one client run at once: by default half of the places for searches, at least one. Its further requests wait, and after the time limit and one second are answered with 429 `server_busy`, so one client no longer keeps the others waiting ([#175](https://github.com/dominik-skorka/gomoku-rs/pull/175)).

Changes of the REST API that a client may notice:

- `GET /v1/brains` also lists `tictactoe`, which plays no gomoku.
- A brain that is asked for a game it is not made for is answered with 422 and the new code `unsupported_game`. `POST /v1/evaluate` uses this code too for a board below 5x5; before, it was `invalid_body` ([#180](https://github.com/dominik-skorka/gomoku-rs/pull/180)).

Changed:

- `gomoku play` with a `win_length` that the brain does not play ends with an error. Before, the brain played on and looked for five in a row ([#180](https://github.com/dominik-skorka/gomoku-rs/pull/180)).

Fixed:

- A search stops when its client closes the connection. Before, it ran to its end and kept its place ([#175](https://github.com/dominik-skorka/gomoku-rs/pull/175)).

The other engines play as in 0.3.0.

Internal: rules for contributors ([#173](https://github.com/dominik-skorka/gomoku-rs/pull/173), [#174](https://github.com/dominik-skorka/gomoku-rs/pull/174)).

## 0.3.0 - 2026-12-31

Incompatible changes of the REST API. `v1` is now a contract of its own and no longer a copy of the Python server's; until the first official release it may still change ([#168](https://github.com/dominik-skorka/gomoku-rs/pull/168)):

- Every error has the form of [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457): `title`, `status`, `detail` and `code`, sent as `application/problem+json`. A client that read `detail.error` now reads `code`. The list of errors is in [API.md](https://github.com/dominik-skorka/gomoku-rs/blob/v0.3.0/docs/API.md#errors).
- The problems of an invalid request are in `errors`, each with its place as a JSON Pointer, such as `#/board/size`, in `pointer`, instead of `loc`.
- Refused settings are in `fields` for a move too, instead of `server_only`.
- A request with `diagnostics` is refused with status 422, like any other unknown field. Before, the field was checked and then ignored.
- The operations have names of their own in the OpenAPI document, such as `chooseMove`, so the methods of generated clients change.

New:

- The OpenAPI document describes every error and `Retry-After`. CI generates a Kotlin and a Swift client from it and plays a move with each ([#168](https://github.com/dominik-skorka/gomoku-rs/pull/168)).
- A release has the file `test-results.zip` with the result of every test ([#170](https://github.com/dominik-skorka/gomoku-rs/pull/170)).

The engines and the program `gomoku` work as in 0.2.1.

Documentation: a short README, with the details in [docs/](https://github.com/dominik-skorka/gomoku-rs/tree/v0.3.0/docs) ([#159](https://github.com/dominik-skorka/gomoku-rs/pull/159), [#161](https://github.com/dominik-skorka/gomoku-rs/pull/161)), and a link to the AI diligence statement ([#156](https://github.com/dominik-skorka/gomoku-rs/pull/156)).

Internal: a check of `Cargo.lock` against published advisories and rules for contributors ([#154](https://github.com/dominik-skorka/gomoku-rs/pull/154), [#157](https://github.com/dominik-skorka/gomoku-rs/pull/157)).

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

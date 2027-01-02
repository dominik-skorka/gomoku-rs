# REST API

`gomoku-api` answers move requests over HTTP, on
<http://127.0.0.1:8000> (`--host` and `--port` change it). It reads the same
`gomoku.toml` as `gomoku`, found the same way.

```bash
cargo run --release -p gomoku-api

# In another terminal: White's answer to a stone in the middle of a 5x5 board.
curl -s http://127.0.0.1:8000/v1/move -H 'Content-Type: application/json' -d '{
  "board": {"size": 5, "grid": [
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,1,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0]]},
  "side_to_move": 2,
  "brain": "alphabeta",
  "brain_overrides": {"depth": 4}}'
# {"move":{"row":1,"col":2,"position":"C2"},"brain":"alphabeta","settings":{"depth":4,...},"engine":{"name":"gomoku-rs",...}}
```

## Endpoints

| Endpoint | Request | Reply |
|---|---|---|
| `POST /v1/move` | `board` (`size` 3-25, default 15; `grid` of rows with 0 empty, 1 black, 2 white; no grid is an empty board), `side_to_move` (1 or 2), `brain` (a brain type or an alias), optional `win_length` (stones in a row that win, default 5; the brain must play that game, `tictactoe` plays 3 on a board of size 3, the others 5), optional `brain_overrides` | 200 with `move`, `brain` (its type), `settings` (every setting the move was played with, after `brain_overrides` and the time cap, except those only the server may choose; the `fallback` of a `threat` brain is always complete) and `engine` (as below); 404 for an unknown brain; 422 for an invalid request |
| `GET /v1/brains` | | 200 with `brains`: the brain types, each with `name` and `settings_schema`, the JSON Schema of its settings (limits, defaults, descriptions), from which a client can build a form |
| `GET /v1/brains/{name}/settings` | `name`: a brain type or an alias | 200 with `name`, `type`, `settings` (what a move without `brain_overrides` plays with, `gomoku.toml` and the time cap included) and `engine` (`name` `gomoku-rs`, `version` and `revision`, the commit the server was built from or `unknown`); 404 for an unknown brain; 422 for an invalid alias |
| `POST /v1/brains/{name}/settings` | `name` as above and optional `brain_overrides` | The question whether a move with these settings, for example those of a saved game, is possible; nothing is searched or stored. 200 with the reply of `GET`, where `settings` are those a move would report; 404 for an unknown brain; 422 when a setting is not valid here, with its dotted path in `fields` (only the first one that is unknown or out of range), or for an invalid request or alias |
| `POST /v1/evaluate` | `board` (from 5x5) and `side_to_move` as for a move | 200 with `score`, the static score of the position for that side in five in a row (no search); 422 for an invalid request |
| `GET /v1` and `GET /versions` | | The API version with its path, status and release date; the list of versions |
| `GET /v1/openapi.json` | | The OpenAPI document of these `/v1` endpoints |
| `GET /healthz` | | `{"status": "ok"}` |

## Errors

Every error is a problem of [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457)
with the content type `application/problem+json`:

```json
{
  "title": "Not Found",
  "status": 404,
  "detail": "unknown brain \"nobody\"",
  "code": "unknown_brain",
  "available": ["alphabeta", "minimax", "negamax", "random", "threat", "tictactoe"]
}
```

A program decides by `code`; `detail` is for a person, and its text may change.

| Status | `code` | When | More |
|---|---|---|---|
| 404 | `not_found` | No such path | |
| 404 | `unsupported_version` | The path starts with another API version | |
| 404 | `unknown_brain` | No brain has this name | `available`: the names a request may use |
| 405 | `method_not_allowed` | The path does not take this method | |
| 413 | `body_too_large` | The body has more than 256 KiB | |
| 422 | `invalid_body` | The body is not JSON, or a field is missing, unknown or has a wrong value | `errors`: every problem with `pointer` (where, as a [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901#section-6), e.g. `#/board/size`; `#` is the whole body), `code` and `detail` |
| 422 | `invalid_side_to_move` | `side_to_move` is 0 | |
| 422 | `board_full` | There is no empty cell | |
| 422 | `unsupported_game` | The brain does not play `win_length` in a row on a board of this size, or the board to evaluate is smaller than 5x5 | |
| 422 | `invalid_brain_overrides` | A setting is unknown, out of range or the server's own | `fields`: the settings as dotted paths; of unknown ones and of ones out of range only the first |
| 422 | `brain_resolution_failed` | The alias in the server's `gomoku.toml` is invalid | |
| 429 | `rate_limit_exceeded` | More requests than the server allows | Header `Retry-After` in seconds |
| 429 | `server_busy` | No place for a search got free in time | Header `Retry-After` in seconds |
| 500 | `internal_error` | The search failed | |

## Clients in other languages

The OpenAPI document describes every reply and error, so a client can be
generated from it. CI does that for Kotlin and Swift
([DEVELOPMENT.md](DEVELOPMENT.md#clients)). A client must

- ignore fields that it does not know, because new ones may be added;
- treat a `code` that it does not know by its `status`, because new ones may
  be added;
- wait as long as `Retry-After` says after a 429.

`v1` may still change incompatibly until the first official release or the first
published app, whichever comes first.

## Time limit and settings

A search takes at most `[api] max_time_limit_s` seconds (default 10), whatever
brain and `brain_overrides` a request names. One search runs per CPU core, or as
many as `[api] max_parallel_searches` says. A further request waits for its turn
up to that time limit and one second, so an answer can take about twice the
limit; then the reply is 429 with the code `server_busy` and `Retry-After`.
With `max_time_limit_s = 0` it waits without end.

One client address gets half of these places, at least one, or as many as
`[api] max_searches_per_client` says. Its further requests wait for its own
earlier ones first, within the same time, so a client that sends many does not
keep the others from being served. Clients that share an address, such as
players in one home or behind an unlisted proxy ([below](#rate-limits-and-access)),
share its places.

A client that no longer needs a move closes the connection: the search stops and
its place is free again at once. Send nothing after the request on that
connection: with further bytes unread, the server does not notice that it closed.

The `probe_threads` of a
request are cut to the server's own value for that brain, which is what the
settings in the reply show.

`threat` of the repository's `gomoku.toml` may use 4 threads in each search: with
several players at once set its `probe_threads` to 1.

Every reply carries `X-Request-ID`, the client's value or a new one, and
every reply under `/v1` `API-Version: v1`, except answers to CORS preflights.

The settings `defence_policy`, `defence_search_time_s`, `top_candidates` and
`opening_book` belong to the server's `gomoku.toml`: no reply shows their values
and no request can change them.

## Rate limits and access

One client address may send 120 requests per minute to each endpoint
(`[api] rate_limit_default`) and ask for 30 moves per minute
(`rate_limit_compute`); beyond that the reply is 429 with the limit and
`Retry-After`. Clients behind a proxy share one address, unless the proxy
sends `X-Forwarded-For` and runs on the same machine as the server or is
listed in `trusted_proxies`, e.g. `["172.16.0.0/12"]`. A client in a listed
network can choose its address and so avoid the limits, if it connects
directly or if the proxy adds to the client's `X-Forwarded-For` instead of
replacing it.

Web pages of other origins cannot call the API until `cors_origins` lists them. The
server has no authentication: keep it on the local machine. What it accepts and
plays differently from Python's API is listed in [PARITY.md](PARITY.md).

## Environment variables

Environment variables override the settings of `[api]`, with the names of
Python's server:

| Variable | Example |
|---|---|
| `GOMOKU_API__MAX_TIME_LIMIT_S` | `5` |
| `GOMOKU_API__MAX_PARALLEL_SEARCHES` | `4` |
| `GOMOKU_API__MAX_SEARCHES_PER_CLIENT` | `2` |
| `GOMOKU_API__RATE_LIMIT_DEFAULT` | `240/minute`; empty for no limit |
| `GOMOKU_API__RATE_LIMIT_COMPUTE` | `60/minute`; empty for no limit |
| `GOMOKU_API__CORS_ORIGINS` | `["http://localhost:5173"]` (JSON) |
| `GOMOKU_API__TRUSTED_PROXIES` | `["172.16.0.0/12"]` (JSON) |

The server does not start with an invalid setting and names it, or its
variable.

## Docker

The image contains `gomoku-api` and the repository's `gomoku.toml`, and
serves on port 8000 as a user without rights:

```bash
docker build -t gomoku-api-rust .
docker run --rm -p 127.0.0.1:8000:8000 -e GOMOKU_API__RATE_LIMIT_COMPUTE=60/minute gomoku-api-rust
```

Add `--build-arg REVISION="$(git rev-parse HEAD)"` to the build and the server
names this commit as the `revision` of its `engine`; the image passes it in
the variable `GOMOKU_BUILD_REVISION`. Without it, and for a server started
with `cargo run`, the revision is `unknown`.

For other brain settings mount a file of your own:
`-v "$PWD/my.toml:/etc/gomoku/gomoku.toml:ro"`. Behind a proxy that
intercepts TLS, add its CA certificate to the build:
`--secret id=extra_ca,src=/path/to/ca.pem`. `tools/image/check.sh
gomoku-api-rust` checks a built image, as CI does.

## Play in the browser

The page of the website, [gomoku-web](https://github.com/dominik-skorka/gomoku-web),
plays on `gomoku-api`. The whole site is run by
[gomoku-deploy](https://github.com/dominik-skorka/gomoku-deploy).

To try the page with a server from this repository, you need
[Node.js](https://nodejs.org/) 22.12 or later and
[pnpm](https://pnpm.io/installation):

```bash
# Terminal 1: the server, from this repository
cargo run --release -p gomoku-api -- --port 8001

# Terminal 2: the page, from the directory next to this repository
git clone https://github.com/dominik-skorka/gomoku-web
cd gomoku-web
pnpm install
pnpm dev
```

Then open <http://localhost:5173> and choose an algorithm of the server "Rust"
in the settings of a level (the button "Difficulty levels"). Without the
Python server, levels that stay on its algorithms, as all shipped ones do,
cannot play. For another address of the Rust server start the page with
`API_RUST_TARGET=http://HOST:PORT pnpm dev`.

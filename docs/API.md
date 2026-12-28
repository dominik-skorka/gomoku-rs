# REST API

`gomoku-api` answers move requests over HTTP like Python's `gomoku-api`, on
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
# {"move":{"row":1,"col":2,"position":"C2"},"brain":"alphabeta","diagnostics":null,"settings":{"depth":4,...},"engine":{"name":"gomoku-rs",...}}
```

## Endpoints

| Endpoint | Request | Reply |
|---|---|---|
| `POST /v1/move` | `board` (`size` 5-25, default 15; `grid` of rows with 0 empty, 1 black, 2 white; no grid is an empty board), `side_to_move` (1 or 2), `brain` (a brain type or an alias), optional `brain_overrides` and `diagnostics` | 200 with `move`, `brain` (its type), `diagnostics` (always `null`), `settings` (every setting the move was played with, after `brain_overrides` and the time cap, except those only the server may choose; the `fallback` of a `threat` brain is always complete) and `engine` (as below); 404 for an unknown brain; 422 for an invalid request |
| `GET /v1/brains` | | 200 with `brains`: the brain types, each with `name` and `settings_schema`, the JSON Schema of its settings (limits, defaults, descriptions), from which a client can build a form |
| `GET /v1/brains/{name}/settings` | `name`: a brain type or an alias | 200 with `name`, `type`, `settings` (what a move without `brain_overrides` plays with, `gomoku.toml` and the time cap included) and `engine` (`name` `gomoku-rs`, `version` and `revision`, the commit the server was built from or `unknown`); 404 for an unknown brain; 422 for an invalid alias |
| `POST /v1/brains/{name}/settings` | `name` as above and optional `brain_overrides` | The question whether a move with these settings, for example those of a saved game, is possible; nothing is searched or stored. 200 with the reply of `GET`, where `settings` are those a move would report; 404 for an unknown brain; 422 when a setting is not valid here, with its dotted path in `detail.fields` (only the first one that is unknown or out of range), or for an invalid request or alias |
| `POST /v1/evaluate` | `board` and `side_to_move` as for a move | 200 with `score`, the static score of the position for that side (no search); 422 for an invalid request |
| `GET /v1` and `GET /versions` | | The API version with its path, status and release date; the list of versions |
| `GET /v1/openapi.json` | | The OpenAPI document of these `/v1` endpoints |
| `GET /healthz` | | `{"status": "ok"}` |

## Time limit and settings

A search takes at most `[api] max_time_limit_s` seconds (default 10), whatever
brain and `brain_overrides` a request names. One search runs per CPU core, or as
many as `[api] max_parallel_searches` says. A further request waits for its turn
up to that time limit and one second, so an answer can take about twice the
limit; then the reply is 429 with the error `server_busy` and `Retry-After`.
With `max_time_limit_s = 0` it waits without end. The `probe_threads` of a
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
server has no authentication: keep it on the local machine. The differences
from Python's API are listed in [PARITY.md](PARITY.md).

## Environment variables

Environment variables override the settings of `[api]`, with the names of
Python's server:

| Variable | Example |
|---|---|
| `GOMOKU_API__MAX_TIME_LIMIT_S` | `5` |
| `GOMOKU_API__MAX_PARALLEL_SEARCHES` | `2` |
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
plays on `gomoku-api` and on the Python server. The whole site, with both
servers, is run by [gomoku-deploy](https://github.com/dominik-skorka/gomoku-deploy).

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

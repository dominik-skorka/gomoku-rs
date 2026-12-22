# ADR 0008: REST API server

- Status: Accepted (framework and endpoints: issue #75; parallel searches: issue #76, option A; OpenAPI document: issue #78, option A; accepted by Dominik on 2026-12-22)
- Issues: [#75](https://github.com/dominik-skorka/gomoku-rs/issues/75), [#76](https://github.com/dominik-skorka/gomoku-rs/issues/76), [#78](https://github.com/dominik-skorka/gomoku-rs/issues/78)

## Context

The web frontend plays through Python's REST API (`packages/gomoku-fastapi`).
The Rust engine needs the same endpoints, so that the frontend can use
either server unchanged. A move is a computation of up to several seconds
that keeps one CPU core busy, while the server has to keep answering other
requests. Python runs moves on a pool of 40 threads and validates requests
with pydantic, which reports every problem of a request at once.

## Alternatives

**Framework**

| Option | Pros | Cons |
|---|---|---|
| A. `axum` + `tokio` | Maintained by the tokio project; routes are plain functions; the router can be tested without a port; `tower` middleware for CORS (#78) | 27 crates more than the CLI needs |
| B. `actix-web` | Mature and fast | Its own runtime and middleware; more dependencies; speed does not matter when a search takes seconds |
| C. Standard library only | No dependencies | Hand-written HTTP: parsing, keep-alive, limits, shutdown |

**Searches at the same time**

| Option | Pros | Cons |
|---|---|---|
| A. One per CPU core, the rest wait | Every search gets a whole core, so the time limit buys full strength | A request may wait for its turn |
| B. 40, as Python | Nobody waits to start | On 4 cores each of 40 searches gets a tenth of a core and plays weaker moves |

**Validation**

| Option | Pros | Cons |
|---|---|---|
| A. By hand over `serde_json::Value` | Every problem in one reply, with pydantic's `type` and `loc` | About 300 lines |
| B. `serde` derive | Little code | Stops at the first problem; its messages carry no `type` or `loc`; pydantic's lax numbers need custom code anyway |

## Decision

A in all three.

- A new crate `gomoku-api`: a library whose only public item is `router`,
  and a thin binary. `gomoku-core` and `gomoku-brain` get no HTTP types and
  no async code.
- `axum` without default features (`http1`, `json`, `tokio`): no HTTP/2,
  forms or query strings.
- A search runs through `tokio::task::spawn_blocking` and owns a permit of a
  semaphore with one permit per CPU core. Its time limit starts when it
  starts, not while it waits.
- Overrides are merged into the alias's TOML table and validated by
  `gomoku_brain::resolve_spec`, the code that validates `gomoku.toml`, so
  the ranges exist once. JSON `null` has no TOML form; it is accepted only
  for the `threat` brain's `fallback`, where it removes the table.
- Settings Python marks as server-only (`defence_policy`, `top_candidates`,
  `opening_book`) cannot be changed by a request, as in Python.
- `[api] max_time_limit_s` caps the search time, as in Python.
- The JSON Schemas of `GET /v1/brains` come from the lists of settings in
  `gomoku-brain` that `resolve_spec` reads too (option A of #77, accepted
  2026-12-22), so a limit cannot differ between the form and the parser.
  Schemas written by hand would repeat every limit. Python's schema file
  embedded in the binary would need an export for each change in Rust. A
  derive crate would be a new dependency with another output than
  pydantic's.
- Rate limits are a module of our own (about 200 lines with the reading of
  Python's limit texts): a fixed window per client address and endpoint, in
  memory, because the server is one process. Fixed windows let a client send
  twice the limit around the end of a window; Python has the same property.
- CORS comes from `tower-http` with only its `cors` feature. Rules that a
  browser relies on are better not written twice.
- The OpenAPI document is a JSON file in the crate. Deriving it from the Rust
  types (`utoipa`) would be a new dependency, and the requests are validated
  by hand, so their schemas would be written by hand anyway. Python's
  document cut down at the start would describe Python's internals and have
  no place for Rust's own endpoints.

## Consequences

- With more players than cores, requests queue without a limit on the
  queue's length; the limit of 30 moves per minute and client slows its
  growth.
- `X-Forwarded-For` counts only from a peer on the same machine. Behind a
  proxy on another machine all clients share one limit, because trusting the
  header from anyone would let a client choose its address.
- A new endpoint or field must be added to `openapi.json` by hand. The test
  finds a missing endpoint only if Python has it too.
- `minimax` and `negamax` have no time limit, and a client may ask for depth
  10: such a search keeps a core for as long as it takes, also after the
  client has gone. Python has the same property.
- A client may set `probe_threads` up to 64, so one search can use more than
  its core. The default is 1, but `threat` in the repository's `gomoku.toml`
  sets 4 (#69), so parallel searches of it share the cores. On a server with
  several players at once, set 1 there.
- The server has no authentication. It listens on `127.0.0.1` unless told
  otherwise.
- Accepted values follow pydantic only as far as the fixture shows; the
  known differences are in [PARITY.md](../PARITY.md).

## Validation

- `crates/gomoku-api/tests/parity_move.rs`: 372 requests against Python's
  replies (`api_move.json`).
- `crates/gomoku-api/tests/parity_brains.rs`: 60 replies about brains and
  settings (`api_brains.json`); `crates/gomoku-brain/tests/settings_schema.rs`:
  schemas against the parser.
- `crates/gomoku-api/tests/parity_service.rs`: limits, CORS, versions,
  evaluation and the OpenAPI document (`api_service.json`).
- `tests/server.rs`: `/healthz` during a search on a single server thread,
  two searches behind one permit, an abandoned request, request ids, body
  limit, clients behind a proxy.
- `tests/binary.rs`: SIGTERM and SIGINT during a search, a second signal, an
  invalid `gomoku.toml`.
- Unit tests of the time cap with the cases of Python's `test_time_cap.py`.

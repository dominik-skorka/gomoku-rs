# ADR 0008: REST API server

- Status: Accepted (framework and endpoints: issue #75; parallel searches: issue #76, option A; OpenAPI document: issue #78, option A; proxies, environment and image: issue #94; accepted by Dominik on 2026-12-22; time limit of every brain and the wait for a permit: issue #146, accepted on 2026-12-25; a contract of its own: issue #163, accepted on 2026-12-31)
- Issues: [#75](https://github.com/dominik-skorka/gomoku-rs/issues/75), [#76](https://github.com/dominik-skorka/gomoku-rs/issues/76), [#78](https://github.com/dominik-skorka/gomoku-rs/issues/78), [#94](https://github.com/dominik-skorka/gomoku-rs/issues/94), [#163](https://github.com/dominik-skorka/gomoku-rs/issues/163)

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

**Errors** (#163)

| Option | Pros | Cons |
|---|---|---|
| A. RFC 9457 with `code` | A standard; one type for every client | The page has to change with it |
| B. A field `code` beside Python's `detail` | The page works unchanged | `detail` stays a text, a list or an object, which typed clients cannot read |

## Decision

A in all four.

- A new crate `gomoku-api`: a library whose only public item is `router`,
  and a thin binary. `gomoku-core` and `gomoku-brain` get no HTTP types and
  no async code.
- `axum` without default features (`http1`, `json`, `tokio`): no HTTP/2,
  forms or query strings.
- A search runs through `tokio::task::spawn_blocking` and owns a permit of a
  semaphore with one permit per CPU core, or as many as
  `[api] max_parallel_searches`. Its time limit starts when it starts, not
  while it waits. A request waits for a permit up to the time limit and one
  second and then gets a 429 `server_busy` with `Retry-After` (#146), as in
  Python. Not a 503, after which the edge of the website takes the whole
  server out of use for 30 seconds.
- When a request is dropped, because its client has gone, a flag in the
  search's budget is set and the search ends at its next checkpoint (#164). A
  clock that jumps past the deadline would need no flag, but would not stop
  searches without a time limit, the first depth or parallel probes, which
  have a clock of their own. The flag costs at most 0.1% more instructions.
- One client address gets a share of the permits, `[api]
  max_searches_per_client`, by default half (#164). Its further requests wait
  for the client's own permits before they stand in line for a common one, so
  another client is next even with one permit. Refusing them at once was the
  alternative: then players who share an address, at home or in a mobile
  network, would disturb each other while places are free.
- Overrides are merged into the alias's TOML table and validated by
  `gomoku_brain::resolve_spec`, the code that validates `gomoku.toml`, so
  the ranges exist once. JSON `null` has no TOML form; it is accepted only
  for the `threat` brain's `fallback`, where it removes the table.
- Settings Python marks as server-only (`defence_policy`, `top_candidates`,
  `opening_book`) cannot be changed by a request, as in Python.
- `[api] max_time_limit_s` caps the search time of every brain offered, as in
  Python; since #146 `minimax` and `negamax` have a time limit too. The
  server's own `probe_threads` caps that of a request.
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
- Proxies on other machines are trusted only when `[api] trusted_proxies`
  lists their address or network. Trusting everyone, as Python's image does,
  is simpler, but then one published port lets any client choose its address
  and so avoid the limits. The networks are parsed by hand (about 40 lines)
  rather than with a new crate.
- The `[api]` settings can come from environment variables with Python's
  names, because containers are configured that way. They pass through the
  parser of `gomoku.toml`. Only `gomoku-api` reads them, so they cannot
  change or stop the `gomoku` command.
- The contract is this server's own since #163, no longer a copy of Python's.
  The page does not offer the Python engines any more, and clients for phones
  are to be generated from the document. Python stays the reference for which
  requests are accepted and for the moves. `code` is a text in the document,
  not an `enum`: a generated client fails on a value that its `enum` lacks, so
  a new code would break it.
- The container image is Debian slim with the binary and `gomoku.toml`. Its
  health check uses `bash`, which the base image has; `curl` would be one more
  package to update.

## Consequences

- With more players than cores, some requests are refused after a wait. With
  `max_time_limit_s = 0` they queue without end.
- `X-Forwarded-For` counts only from a peer on the same machine or a listed
  one. Behind any other proxy all clients share one limit. A client in a
  listed network can choose its address, if it connects without the proxy or
  if the first proxy adds to the client's header instead of replacing it.
- The image pins the Rust version a second time; CI compares it with
  `rust-toolchain.toml`.
- A new endpoint or field must be added to `openapi.json` by hand.
  `contract.rs` finds a field that a reply has and the document lacks; a new
  endpoint needs a line there.
- Players who share an address share its places for searches, as they share
  its rate limits.
- `threat` in the repository's `gomoku.toml` uses 4 `probe_threads` (#69), so
  one search can use more than its core and parallel searches share the
  cores. On a server with several players at once, set 1 there.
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
  evaluation (`api_service.json`).
- `crates/gomoku-api/tests/contract.rs`: replies and every error against the
  OpenAPI document. The test checks the few keywords that the document
  uses. The crate `jsonschema` was tried: its dependencies break `deny.toml`
  (`syn` in two versions, a licence that is not allowed), and it needs more
  memory to build than the mutation tests give a process.
- `tools/clients/check.sh`, run by the workflow `clients.yml`: a Kotlin and a
  Swift client, generated and compiled, play a move and read an error.
- `tests/server.rs`: `/healthz` during a search on a single server thread,
  searches behind one permit, the 429 of a busy server, an abandoned request, request ids, body
  limit, clients behind a proxy.
- `tests/binary.rs`: SIGTERM and SIGINT during a search, a second signal, an
  invalid `gomoku.toml`.
- `crates/gomoku-core/tests/settings_env.rs`, unit tests of `proxies` and
  `rate_limit`: environment variables, networks, the client behind proxies.
- `tools/image/check.sh`, run by the CI job `image`: health, moves, limits per
  client behind a proxy, user, `docker stop`.
- Unit tests of the time cap with the cases of Python's `test_time_cap.py`.

//! REST API of the Gomoku engine, compatible with Python's
//! `gomoku-fastapi` for the endpoints it has: `POST /v1/move`,
//! `POST /v1/evaluate`, `GET /v1/brains`, `GET` and `POST`
//! `/v1/brains/{name}/settings`,
//! `GET /v1/openapi.json`, `GET /v1`, `GET /versions` and `GET /healthz`.
//!
//! [`router`] builds the application; the binary `gomoku-api` serves it.
//! A move request goes through four steps:
//!
//! 1. `request`: validate the JSON body the way pydantic does and build the
//!    board.
//! 2. `brains`: look the brain up in `gomoku.toml`, apply the request's
//!    overrides and cap the search time.
//! 3. `routes`: wait for a free search slot and search on a blocking thread.
//! 4. `error`: every failure becomes a status code and Python's `detail`.
//!
//! Around the endpoints, outermost first: `cors`, `versions` (the
//! `API-Version` header), `request_id` and `rate_limit`, which finds out the
//! client with the help of `proxies`.
//!
//! Differences from Python are listed in `docs/PARITY.md`.

mod brains;
mod cors;
mod error;
mod places;
mod proxies;
mod rate_limit;
mod request;
mod request_id;
mod routes;
mod versions;

pub use routes::router;

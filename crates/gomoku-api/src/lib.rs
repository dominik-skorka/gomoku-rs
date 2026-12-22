//! REST API of the Gomoku engine, compatible with Python's
//! `gomoku-fastapi` for the endpoints it has: `POST /v1/move` and
//! `GET /healthz`.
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
//! Differences from Python are listed in `docs/PARITY.md`.

mod brains;
mod error;
mod request;
mod request_id;
mod routes;

pub use routes::router;

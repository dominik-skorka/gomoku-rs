//! Engines in worker processes, for `gomoku match` and `gomoku review`.
//!
//! Port of the engine half of Python's `gomoku_cli/match.py` and of
//! `match_worker.py`. An *engine* is a brain alias plus, optionally, the
//! git revision its code comes from and the config file it reads
//! ([`spec::EngineSpec`]). Each engine runs in its own process, the hidden
//! `gomoku engine` subcommand ([`worker`]), and answers one JSON object per
//! line ([`protocol`]); [`client::Engine`] drives it with a timeout.
//! [`source`] finds the binary: the running one for the working tree, or a
//! build of another revision cached per commit.

#[allow(dead_code, reason = "used by gomoku match and review (#45, #47)")]
pub mod client;
pub mod protocol;
#[allow(dead_code, reason = "used by gomoku match and review (#45, #47)")]
pub mod source;
#[allow(dead_code, reason = "used by gomoku match and review (#45, #47)")]
pub mod spec;
pub mod worker;

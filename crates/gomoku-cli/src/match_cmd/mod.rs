//! `gomoku match`: engine against engine over generated openings (port of
//! Python's `gomoku_cli/match.py`, the playing and statistics half).
//!
//! Every opening is played twice with colours swapped. [`openings`]
//! draws the openings, [`game`] plays one game, [`schedule`] runs the
//! games on worker threads, [`stats`] and [`report`] summarise them.

mod erf;
pub mod game;
pub mod report;
pub mod stats;

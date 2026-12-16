//! Core of the Gomoku (Five in a Row) engine: board, rules, game loop,
//! settings and game recordings.
//!
//! Rust port of the `gomoku` package of the Python reference implementation
//! (<https://github.com/dominik-skorka/gomoku>). Behaviour follows the
//! Python code; parity is checked against fixtures exported from it (see
//! `docs/PARITY.md`).

mod board;
mod error;
mod game;
mod models;
pub mod recorder;
mod rules;
pub mod settings;
mod view;

pub use board::Board;
pub use error::{ConfigError, MoveError};
pub use game::{Game, GameError, GameObserver, ObserverError, Player};
pub use models::{
    GameConfig, GameResult, MAX_BOARD_SIZE, MIN_BOARD_SIZE, MIN_WIN_LENGTH, Move, Stone,
};
pub use rules::{DIRECTIONS, check_winner, game_status};
pub use view::{BoardView, SearchBoard};

/// Returns the version of this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(gomoku_core::version(), env!("CARGO_PKG_VERSION"));
/// ```
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

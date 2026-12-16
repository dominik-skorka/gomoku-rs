//! Error types of the core crate.

use crate::models::{MAX_BOARD_SIZE, MIN_BOARD_SIZE, MIN_WIN_LENGTH, Move};

/// An invalid [`GameConfig`](crate::GameConfig) or board size.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// Board side outside the supported range.
    #[error("board_size {0} is outside {MIN_BOARD_SIZE}-{MAX_BOARD_SIZE}")]
    BoardSize(usize),
    /// Winning line too short.
    #[error("win_length {0} is below {MIN_WIN_LENGTH}")]
    WinLength(usize),
    /// Winning line longer than the board.
    #[error("win_length ({win_length}) cannot exceed board_size ({board_size})")]
    WinLengthExceedsBoard {
        /// Requested winning line length.
        win_length: usize,
        /// Board side length.
        board_size: usize,
    },
}

/// A move that cannot be played.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    /// The cell is not on the board.
    #[error("{mv} is out of bounds (board_size={board_size})")]
    OutOfBounds {
        /// The rejected move.
        mv: Move,
        /// Board side length.
        board_size: usize,
    },
    /// The cell already holds a stone.
    #[error("{0} is occupied")]
    Occupied(Move),
    /// [`Stone::Empty`](crate::Stone::Empty) cannot be placed.
    #[error("cannot place an empty stone")]
    EmptyStone,
}

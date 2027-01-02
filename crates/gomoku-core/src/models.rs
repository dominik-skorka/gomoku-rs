//! Core data types: stones, moves, game configuration and results.
//!
//! Port of `gomoku/models.py`.

use std::fmt;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

use crate::error::ConfigError;

/// Smallest supported board side: tic-tac-toe. Python's is 5.
pub const MIN_BOARD_SIZE: usize = 3;
/// Largest supported board side.
pub const MAX_BOARD_SIZE: usize = 25;
/// Shortest supported winning line.
pub const MIN_WIN_LENGTH: usize = 3;

/// The state of a board cell, or the colour of a player.
///
/// Serialized as the integers used by the Python implementation:
/// `EMPTY = 0`, `BLACK = 1`, `WHITE = 2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Stone {
    /// No stone.
    Empty = 0,
    /// The first player.
    Black = 1,
    /// The second player.
    White = 2,
}

impl Stone {
    /// The other player's colour, or `None` for [`Stone::Empty`].
    ///
    /// ```
    /// use gomoku_core::Stone;
    /// assert_eq!(Stone::Black.opponent(), Some(Stone::White));
    /// assert_eq!(Stone::Empty.opponent(), None);
    /// ```
    #[must_use]
    pub fn opponent(self) -> Option<Self> {
        match self {
            Self::Black => Some(Self::White),
            Self::White => Some(Self::Black),
            Self::Empty => None,
        }
    }

    /// The stone for an integer code (`0`, `1`, `2`), as in recordings.
    #[must_use]
    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            0 => Some(Self::Empty),
            1 => Some(Self::Black),
            2 => Some(Self::White),
            _ => None,
        }
    }

    /// The integer code of this stone.
    #[must_use]
    pub fn code(self) -> u8 {
        self as u8
    }
}

impl fmt::Display for Stone {
    /// `Empty`, `Black` or `White`, as Python's `str(Stone)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "Empty",
            Self::Black => "Black",
            Self::White => "White",
        })
    }
}

impl Serialize for Stone {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.code())
    }
}

impl<'de> Deserialize<'de> for Stone {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = u64::deserialize(deserializer)?;
        Self::from_code(code).ok_or_else(|| de::Error::custom(format!("invalid stone code {code}")))
    }
}

/// A board position, both coordinates zero-indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Move {
    /// Row, from 0 at the top.
    pub row: u8,
    /// Column, from 0 at the left.
    pub col: u8,
}

impl Move {
    /// A move at `row`, `col`.
    #[must_use]
    pub fn new(row: u8, col: u8) -> Self {
        Self { row, col }
    }

    /// Human-readable notation: column letter from `A`, row number from 1.
    ///
    /// No letter is skipped, as in the Python implementation.
    ///
    /// ```
    /// use gomoku_core::Move;
    /// assert_eq!(Move::new(7, 7).position(), "H8");
    /// ```
    #[must_use]
    pub fn position(self) -> String {
        let letter = char::from(b'A'.wrapping_add(self.col));
        format!("{letter}{}", u16::from(self.row) + 1)
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.position())
    }
}

/// Wire form of [`Move`]: Python writes the computed `position` and ignores it on input.
#[derive(Serialize, Deserialize)]
struct MoveRepr {
    row: u8,
    col: u8,
    #[serde(default, skip_deserializing)]
    position: String,
}

impl Serialize for Move {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        MoveRepr {
            row: self.row,
            col: self.col,
            position: self.position(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Move {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = MoveRepr::deserialize(deserializer)?;
        Ok(Self::new(repr.row, repr.col))
    }
}

/// Configuration of a game: board side and winning line length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "GameConfigRepr")]
pub struct GameConfig {
    board_size: usize,
    win_length: usize,
}

#[derive(Deserialize)]
struct GameConfigRepr {
    #[serde(default = "default_board_size")]
    board_size: usize,
    #[serde(default = "default_win_length")]
    win_length: usize,
}

fn default_board_size() -> usize {
    15
}

fn default_win_length() -> usize {
    5
}

impl TryFrom<GameConfigRepr> for GameConfig {
    type Error = ConfigError;

    fn try_from(repr: GameConfigRepr) -> Result<Self, Self::Error> {
        Self::new(repr.board_size, repr.win_length)
    }
}

impl GameConfig {
    /// A validated configuration.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when `board_size` is outside 3-25, `win_length` is
    /// below 3, or `win_length` exceeds `board_size`.
    pub fn new(board_size: usize, win_length: usize) -> Result<Self, ConfigError> {
        if !(MIN_BOARD_SIZE..=MAX_BOARD_SIZE).contains(&board_size) {
            return Err(ConfigError::BoardSize(board_size));
        }
        if win_length < MIN_WIN_LENGTH {
            return Err(ConfigError::WinLength(win_length));
        }
        if win_length > board_size {
            return Err(ConfigError::WinLengthExceedsBoard {
                win_length,
                board_size,
            });
        }
        Ok(Self {
            board_size,
            win_length,
        })
    }

    /// Board side length.
    #[must_use]
    pub fn board_size(&self) -> usize {
        self.board_size
    }

    /// Stones in a row needed to win.
    #[must_use]
    pub fn win_length(&self) -> usize {
        self.win_length
    }
}

impl Default for GameConfig {
    /// 15x15 board, five in a row.
    fn default() -> Self {
        Self {
            board_size: default_board_size(),
            win_length: default_win_length(),
        }
    }
}

/// Outcome of a finished game.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GameResult {
    /// The winner, or `None` for a draw.
    #[serde(default)]
    pub winner: Option<Stone>,
    /// The cells of the winning line sorted by (row, col), `None` for a draw.
    #[serde(default)]
    pub winning_moves: Option<Vec<Move>>,
}

impl GameResult {
    /// Whether the game ended without a winner.
    #[must_use]
    pub fn is_draw(&self) -> bool {
        self.winner.is_none()
    }
}

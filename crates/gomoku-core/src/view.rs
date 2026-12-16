//! Board interfaces: a position to read, and a position a search changes
//! in place.
//!
//! Port of the `BoardView` and `SearchBoard` protocols of Python's
//! `gomoku/interfaces.py` (ADR 0006). [`Board`](crate::Board) is a
//! `BoardView`; a search board (`gomoku_brain::SearchState`) is also a
//! `SearchBoard`. Evaluators and move generators read any `BoardView`, so
//! a search can evaluate its own board without copying it.

use crate::error::MoveError;
use crate::models::{Move, Stone};

/// A position to read: its size and the stone on each cell (Python's
/// `BoardView` protocol).
///
/// Contract:
/// - [`cells`](Self::cells) has `size * size` entries, row-major: the cell
///   `(row, col)` is at `row * size + col`;
/// - [`stone_count`](Self::stone_count) is the number of cells that are
///   not [`Stone::Empty`].
///
/// The provided methods are defined on top of these three, so an
/// implementation only supplies the storage. Code reading a view (the
/// evaluators, move generators and Zobrist hashing) relies on this
/// contract and on `size` being within the board limits (5-25); a view
/// that breaks it may make them panic.
pub trait BoardView {
    /// Side length; cells are `0 <= row, col < size`.
    fn size(&self) -> usize;

    /// Every cell, row-major.
    fn cells(&self) -> &[Stone];

    /// Number of stones on the board.
    fn stone_count(&self) -> usize;

    /// The stone at `(row, col)`, or `None` off the board.
    fn get(&self, row: usize, col: usize) -> Option<Stone> {
        let size = self.size();
        if row < size && col < size {
            self.cells().get(row * size + col).copied()
        } else {
            None
        }
    }

    /// The stone at `mv`, or `None` off the board.
    fn at(&self, mv: Move) -> Option<Stone> {
        self.get(usize::from(mv.row), usize::from(mv.col))
    }

    /// Whether `mv` is an empty cell on the board.
    fn is_valid_move(&self, mv: Move) -> bool {
        self.at(mv) == Some(Stone::Empty)
    }

    /// The cells holding a stone, row-major.
    fn occupied(&self) -> Vec<Move> {
        let size = self.size();
        self.cells()
            .iter()
            .enumerate()
            .filter(|&(_, &stone)| stone != Stone::Empty)
            .map(|(i, _)| move_at(i, size))
            .collect()
    }

    /// Whether every cell holds a stone.
    fn is_full(&self) -> bool {
        self.stone_count() == self.cells().len()
    }
}

/// A position a search changes in place and takes back, last move first
/// (Python's `SearchBoard` protocol).
pub trait SearchBoard: BoardView {
    /// Put `stone` on the empty cell `mv`.
    ///
    /// # Errors
    ///
    /// [`MoveError`] when `mv` is off the board or occupied, or `stone` is
    /// [`Stone::Empty`]; the board is then unchanged. (Python does not
    /// check; its search only plays empty candidates.)
    fn make(&mut self, mv: Move, stone: Stone) -> Result<(), MoveError>;

    /// Take back the most recent [`make`](Self::make): the move and stone
    /// removed, or `None` when nothing is left to take back.
    fn unmake(&mut self) -> Option<(Move, Stone)>;
}

/// The move of cell `index` on a board of side `size`.
fn move_at(index: usize, size: usize) -> Move {
    let to_u8 = |v: usize| u8::try_from(v).expect("coordinates are below MAX_BOARD_SIZE (25)");
    Move::new(to_u8(index / size), to_u8(index % size))
}

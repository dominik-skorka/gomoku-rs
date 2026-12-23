//! The game board.
//!
//! Port of `gomoku/board.py`: like the Python `Board`, placing a stone
//! returns a new board and leaves the original unchanged.

use crate::error::{ConfigError, MoveError};
use crate::models::{MAX_BOARD_SIZE, MIN_BOARD_SIZE, Move, Stone};
use crate::view::BoardView;

/// A square Gomoku board.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Board {
    size: usize,
    cells: Vec<Stone>,
    stones: usize,
}

impl Board {
    /// An empty board of side `size`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::BoardSize`] when `size` is outside 5-25.
    pub fn new(size: usize) -> Result<Self, ConfigError> {
        if !(MIN_BOARD_SIZE..=MAX_BOARD_SIZE).contains(&size) {
            return Err(ConfigError::BoardSize(size));
        }
        Ok(Self {
            size,
            cells: vec![Stone::Empty; size * size],
            stones: 0,
        })
    }

    /// Side length.
    #[must_use]
    pub fn size(&self) -> usize {
        self.size
    }

    fn index(&self, row: usize, col: usize) -> Option<usize> {
        (row < self.size && col < self.size).then(|| row * self.size + col)
    }

    /// The stone on a cell, or `None` if the cell is off the board.
    #[must_use]
    pub fn get(&self, row: usize, col: usize) -> Option<Stone> {
        self.index(row, col).map(|i| self.cells[i])
    }

    /// The stone at `mv`, or `None` if it is off the board.
    #[must_use]
    pub fn at(&self, mv: Move) -> Option<Stone> {
        self.get(usize::from(mv.row), usize::from(mv.col))
    }

    /// Whether `mv` is on the board and empty.
    #[must_use]
    pub fn is_valid_move(&self, mv: Move) -> bool {
        self.at(mv) == Some(Stone::Empty)
    }

    /// All empty cells, row by row.
    #[must_use]
    pub fn valid_moves(&self) -> Vec<Move> {
        self.cells_matching(|stone| stone == Stone::Empty)
    }

    /// All occupied cells, row by row.
    #[must_use]
    pub fn occupied(&self) -> Vec<Move> {
        self.cells_matching(|stone| stone != Stone::Empty)
    }

    fn cells_matching(&self, keep: impl Fn(Stone) -> bool) -> Vec<Move> {
        self.cells
            .iter()
            .enumerate()
            .filter(|&(_, &stone)| keep(stone))
            .map(|(i, _)| self.move_at_index(i))
            .collect()
    }

    fn move_at_index(&self, index: usize) -> Move {
        let to_u8 = |v: usize| u8::try_from(v).expect("coordinates are below MAX_BOARD_SIZE (25)");
        Move::new(to_u8(index / self.size), to_u8(index % self.size))
    }

    /// Whether every cell holds a stone.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.stones == self.cells.len()
    }

    /// Number of stones on the board.
    #[must_use]
    pub fn stone_count(&self) -> usize {
        self.stones
    }

    /// Temporary: code without a test, for the mutation tests of #102.
    #[must_use]
    pub fn empty_count(&self) -> usize {
        self.cells.len() - self.stones
    }

    /// A new board with `stone` placed at `mv`; `self` is unchanged.
    ///
    /// # Errors
    ///
    /// [`MoveError`] when `mv` is off the board or occupied, or `stone` is
    /// [`Stone::Empty`]. (The Python `Board.place_stone` does not check;
    /// its callers do.)
    pub fn place_stone(&self, mv: Move, stone: Stone) -> Result<Self, MoveError> {
        if stone == Stone::Empty {
            return Err(MoveError::EmptyStone);
        }
        let index =
            self.index(usize::from(mv.row), usize::from(mv.col))
                .ok_or(MoveError::OutOfBounds {
                    mv,
                    board_size: self.size,
                })?;
        if self.cells[index] != Stone::Empty {
            return Err(MoveError::Occupied(mv));
        }
        let mut next = self.clone();
        next.cells[index] = stone;
        next.stones += 1;
        Ok(next)
    }
}

/// `Board`'s inherent methods are the same as the provided ones; the
/// trait lets evaluators and move generators read a search board too.
impl BoardView for Board {
    fn size(&self) -> usize {
        self.size
    }

    fn cells(&self) -> &[Stone] {
        &self.cells
    }

    fn stone_count(&self) -> usize {
        self.stones
    }
}

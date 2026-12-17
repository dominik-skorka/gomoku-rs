//! The board the alpha-beta search changes in place.
//!
//! Port of `gomoku_brain/search_state.py`: `make` and `unmake` instead of a
//! new board per move, with the stone count and the Zobrist hash kept up
//! to date incrementally. Python's bitboards, per-ply evaluation stack and
//! candidate memo only speed up its own kernels and are not ported (#15).

use gomoku_core::{Board, BoardView, Move, MoveError, SearchBoard, Stone};

use crate::zobrist::{self, SIDE_KEY};

/// A mutable position with an undo stack and an incremental Zobrist hash.
///
/// The hash covers the stones and the side to move: every
/// [`make`](SearchBoard::make) and [`unmake`](SearchBoard::unmake) flips
/// [`SIDE_KEY`], as in Python.
///
/// # Examples
///
/// ```
/// use gomoku_brain::SearchState;
/// use gomoku_brain::zobrist::hash_board;
/// use gomoku_core::{Board, Move, SearchBoard, Stone};
///
/// let board = Board::new(9)?;
/// let mut state = SearchState::from_board(&board, Stone::Black);
/// state.make(Move::new(4, 4), Stone::Black)?;
/// let after = board.place_stone(Move::new(4, 4), Stone::Black)?;
/// assert_eq!(state.zobrist(), hash_board(&after, Stone::White));
/// assert_eq!(state.unmake(), Some((Move::new(4, 4), Stone::Black)));
/// assert_eq!(state.zobrist(), hash_board(&board, Stone::Black));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchState {
    size: usize,
    cells: Vec<Stone>,
    stones: usize,
    zobrist: u64,
    /// Moves made since construction, last on top.
    undo: Vec<(Move, Stone)>,
}

impl SearchState {
    /// The position of `board` with `side_to_move` to play.
    #[must_use]
    pub fn from_board(board: &Board, side_to_move: Stone) -> Self {
        let cells = board.cells().to_vec();
        let empty = cells.len() - board.stone_count();
        Self {
            size: board.size(),
            stones: board.stone_count(),
            zobrist: zobrist::hash_board(board, side_to_move),
            cells,
            undo: Vec::with_capacity(empty),
        }
    }

    /// The Zobrist hash of the stones and the side to move.
    #[must_use]
    pub fn zobrist(&self) -> u64 {
        self.zobrist
    }

    /// Passes the turn: flips the side-to-move bit of the hash, nothing
    /// else (the null move of the `alphabeta` search; Python's
    /// `state.zobrist ^= SIDE_KEY`). A second call restores the state.
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::SearchState;
    /// use gomoku_brain::zobrist::hash_board;
    /// use gomoku_core::{Board, Stone};
    ///
    /// let board = Board::new(9)?;
    /// let mut state = SearchState::from_board(&board, Stone::Black);
    /// state.pass_turn();
    /// assert_eq!(state.zobrist(), hash_board(&board, Stone::White));
    /// state.pass_turn();
    /// assert_eq!(state.zobrist(), hash_board(&board, Stone::Black));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn pass_turn(&mut self) {
        self.zobrist ^= SIDE_KEY;
    }

    /// Moves made and not yet taken back.
    #[must_use]
    pub fn ply(&self) -> usize {
        self.undo.len()
    }

    /// The most recent move made, or `None` at the root.
    #[must_use]
    pub fn last_move(&self) -> Option<(Move, Stone)> {
        self.undo.last().copied()
    }

    /// The current position as a [`Board`].
    ///
    /// # Panics
    ///
    /// Never: the size comes from a valid board and every cell is placed
    /// once.
    #[must_use]
    pub fn to_board(&self) -> Board {
        let mut board = Board::new(self.size).expect("a search state has a valid board size");
        for (i, &stone) in self.cells.iter().enumerate() {
            if stone != Stone::Empty {
                let mv = Move::new(coord(i / self.size), coord(i % self.size));
                board = board
                    .place_stone(mv, stone)
                    .expect("each cell of the state is placed once");
            }
        }
        board
    }

    fn index(&self, mv: Move) -> Option<usize> {
        let (row, col) = (usize::from(mv.row), usize::from(mv.col));
        (row < self.size && col < self.size).then(|| row * self.size + col)
    }
}

impl BoardView for SearchState {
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

impl SearchBoard for SearchState {
    fn make(&mut self, mv: Move, stone: Stone) -> Result<(), MoveError> {
        if stone == Stone::Empty {
            return Err(MoveError::EmptyStone);
        }
        let index = self.index(mv).ok_or(MoveError::OutOfBounds {
            mv,
            board_size: self.size,
        })?;
        if self.cells[index] != Stone::Empty {
            return Err(MoveError::Occupied(mv));
        }
        self.cells[index] = stone;
        self.stones += 1;
        self.zobrist ^= zobrist::key(usize::from(mv.row), usize::from(mv.col), stone) ^ SIDE_KEY;
        self.undo.push((mv, stone));
        Ok(())
    }

    fn unmake(&mut self) -> Option<(Move, Stone)> {
        let (mv, stone) = self.undo.pop()?;
        let index = self
            .index(mv)
            .expect("moves on the undo stack were on the board");
        self.cells[index] = Stone::Empty;
        self.stones -= 1;
        self.zobrist ^= zobrist::key(usize::from(mv.row), usize::from(mv.col), stone) ^ SIDE_KEY;
        Some((mv, stone))
    }
}

/// Board coordinates are below `MAX_BOARD_SIZE` (25).
fn coord(value: usize) -> u8 {
    u8::try_from(value).expect("coordinates are below MAX_BOARD_SIZE (25)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(size: usize) -> SearchState {
        SearchState::from_board(&Board::new(size).unwrap(), Stone::Black)
    }

    // test_search_state.py, the parts that apply without bitboards.

    #[test]
    fn passing_flips_only_the_side_to_move() {
        let board = Board::new(15)
            .unwrap()
            .place_stone(Move::new(7, 7), Stone::Black)
            .unwrap();
        let mut s = SearchState::from_board(&board, Stone::White);
        let before = s.clone();
        s.pass_turn();
        assert_eq!(s.zobrist(), zobrist::hash_board(&board, Stone::Black));
        assert_eq!(
            (s.cells(), s.ply(), s.stone_count()),
            (before.cells(), 0, 1)
        );
        s.pass_turn();
        assert_eq!(s, before);
    }

    #[test]
    fn starts_at_ply_zero_without_a_last_move() {
        let s = state(9);
        assert_eq!((s.ply(), s.last_move(), s.stone_count()), (0, None, 0));
    }

    #[test]
    fn make_places_and_counts() {
        let mut s = state(9);
        s.make(Move::new(4, 4), Stone::Black).unwrap();
        s.make(Move::new(4, 5), Stone::White).unwrap();
        assert_eq!(s.get(4, 4), Some(Stone::Black));
        assert_eq!(s.get(4, 5), Some(Stone::White));
        assert_eq!((s.ply(), s.stone_count()), (2, 2));
        assert_eq!(s.last_move(), Some((Move::new(4, 5), Stone::White)));
        assert_eq!(s.occupied(), vec![Move::new(4, 4), Move::new(4, 5)]);
    }

    #[test]
    fn unmake_restores_everything() {
        let mut s = state(9);
        let root = s.clone();
        s.make(Move::new(0, 0), Stone::Black).unwrap();
        s.make(Move::new(8, 8), Stone::White).unwrap();
        assert_eq!(s.unmake(), Some((Move::new(8, 8), Stone::White)));
        assert_eq!(s.unmake(), Some((Move::new(0, 0), Stone::Black)));
        assert_eq!(s, root);
        assert_eq!(s.unmake(), None);
        assert_eq!(s, root);
    }

    #[test]
    fn invalid_makes_are_errors_and_change_nothing() {
        let mut s = state(5);
        s.make(Move::new(2, 2), Stone::Black).unwrap();
        let before = s.clone();
        assert_eq!(
            s.make(Move::new(2, 2), Stone::White),
            Err(MoveError::Occupied(Move::new(2, 2)))
        );
        assert!(matches!(
            s.make(Move::new(5, 0), Stone::White),
            Err(MoveError::OutOfBounds { .. })
        ));
        assert_eq!(
            s.make(Move::new(0, 0), Stone::Empty),
            Err(MoveError::EmptyStone)
        );
        assert_eq!(s, before);
    }

    #[test]
    fn hash_flips_side_on_every_move() {
        let mut s = state(9);
        s.make(Move::new(4, 4), Stone::Black).unwrap();
        assert_eq!(s.zobrist(), zobrist::key(4, 4, Stone::Black) ^ SIDE_KEY);
    }

    #[test]
    fn to_board_round_trips() {
        let mut s = state(7);
        s.make(Move::new(1, 2), Stone::Black).unwrap();
        s.make(Move::new(3, 3), Stone::White).unwrap();
        let board = s.to_board();
        assert_eq!(board.cells(), s.cells());
        assert_eq!(
            SearchState::from_board(&board, Stone::Black).zobrist(),
            s.zobrist()
        );
    }
}

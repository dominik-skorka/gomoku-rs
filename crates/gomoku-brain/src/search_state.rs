//! The board the alpha-beta search changes in place.
//!
//! Port of `gomoku_brain/search_state.py`: `make` and `unmake` instead of a
//! new board per move, with the stone count and the Zobrist hash kept up
//! to date incrementally. Python's bitboards, per-ply evaluation stack and
//! candidate memo only speed up its own kernels and are not ported (#15).
//!
//! A search that asks for threats at many positions can have the state keep
//! a [`PatternMap`] up to date too (ADR 0007, #73). The crate's searches ask
//! the state for threats and get the same answer with and without the map.

use gomoku_core::{Board, BoardView, Move, MoveError, SearchBoard, Stone};

use crate::pattern_map::PatternMap;
use crate::threat_detect::{
    find_four_threats, find_three_threats, find_winning_move, has_any_four_threat,
};
use crate::zobrist::{self, SIDE_KEY};

/// A mutable position with an undo stack and an incremental Zobrist hash.
///
/// The hash covers the stones and the side to move: every
/// [`make`](SearchBoard::make) and [`unmake`](SearchBoard::unmake) flips
/// [`SIDE_KEY`], as in Python.
///
/// Two states are equal when they hold the same position, hash and moves
/// made. Whether a search left a threat map in one of them does not count.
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
#[derive(Debug, Clone)]
pub struct SearchState {
    size: usize,
    cells: Vec<Stone>,
    stones: usize,
    zobrist: u64,
    /// Moves made since construction, last on top.
    undo: Vec<(Move, Stone)>,
    /// The threats of the position, once a search asked for them with
    /// [`track_threats`](Self::track_threats).
    map: Option<PatternMap>,
    /// Keeps the map away, for tests that compare with the full scans.
    #[cfg(test)]
    scan_only: bool,
}

impl PartialEq for SearchState {
    fn eq(&self, other: &Self) -> bool {
        // Names every field, so that a new one cannot be forgotten. The map
        // follows from the cells.
        let Self {
            size,
            cells,
            stones,
            zobrist,
            undo,
            map: _,
            #[cfg(test)]
                scan_only: _,
        } = self;
        *size == other.size
            && *cells == other.cells
            && *stones == other.stones
            && *zobrist == other.zobrist
            && *undo == other.undo
    }
}

impl Eq for SearchState {}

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
            map: None,
            #[cfg(test)]
            scan_only: false,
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

    /// Keeps the threats up to date from now on, so that the queries below
    /// read them instead of scanning the board. Costs a map now and an
    /// update with every move made or taken back.
    pub(crate) fn track_threats(&mut self) {
        #[cfg(test)]
        if self.scan_only {
            return;
        }
        if self.map.is_none() {
            self.map = Some(PatternMap::new(self));
        }
    }

    /// Hands over the map, or a new one if the state keeps none. The state
    /// scans the board until [`return_map`](Self::return_map).
    pub(crate) fn take_map(&mut self) -> PatternMap {
        self.map.take().unwrap_or_else(|| PatternMap::new(self))
    }

    /// Takes the map of the current position, to keep it up to date.
    pub(crate) fn return_map(&mut self, map: PatternMap) {
        #[cfg(test)]
        if self.scan_only {
            return;
        }
        self.map = Some(map);
        self.debug_check_map();
    }

    /// In debug builds, compares the map with a new one.
    pub(crate) fn debug_check_map(&self) {
        debug_assert!(
            self.map
                .as_ref()
                .is_none_or(|map| *map == PatternMap::new(self)),
            "the map follows the state"
        );
    }

    /// The map, if it answers for `stone`: it knows only the two players.
    /// [`Stone::Empty`] is left to the scans, so that its (meaningless)
    /// answer does not depend on whether a search left a map.
    fn map_for(&self, stone: Stone) -> Option<&PatternMap> {
        self.map.as_ref().filter(|_| stone != Stone::Empty)
    }

    /// [`find_winning_move`].
    pub(crate) fn winning_move(&self, stone: Stone) -> Option<Move> {
        match self.map_for(stone) {
            Some(map) => map.winning_move(self, stone),
            None => find_winning_move(self, stone),
        }
    }

    /// [`find_four_threats`].
    pub(crate) fn four_threats(&self, stone: Stone, split: bool) -> Vec<(Move, Option<Move>)> {
        match self.map_for(stone) {
            Some(map) => map.four_threats(self, stone, split),
            None => find_four_threats(self, stone, split),
        }
    }

    /// [`has_any_four_threat`].
    pub(crate) fn has_any_four_threat(&self, stone: Stone, split: bool) -> bool {
        match self.map_for(stone) {
            Some(map) => map.has_any_four_threat(self, stone, split),
            None => has_any_four_threat(self, stone, split),
        }
    }

    /// [`find_three_threats`].
    pub(crate) fn three_threats(&self, stone: Stone, split: bool) -> Vec<(Move, Vec<Move>)> {
        match self.map_for(stone) {
            Some(map) => map.three_threats(self, stone, split),
            None => find_three_threats(self, stone, split),
        }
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
        // Temporary, for the speed check of #103: work without a use.
        std::hint::black_box(zobrist::hash_board(self, stone));
        self.zobrist ^= zobrist::key(usize::from(mv.row), usize::from(mv.col), stone) ^ SIDE_KEY;
        self.undo.push((mv, stone));
        if let Some(map) = &mut self.map {
            map.play(mv, stone);
        }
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
        if let Some(map) = &mut self.map {
            map.undo(mv, stone);
        }
        Some((mv, stone))
    }
}

/// Board coordinates are below `MAX_BOARD_SIZE` (25).
fn coord(value: usize) -> u8 {
    u8::try_from(value).expect("coordinates are below MAX_BOARD_SIZE (25)")
}

#[cfg(test)]
impl SearchState {
    /// The same position, always scanned.
    pub(crate) fn scanning(&self) -> Self {
        Self {
            map: None,
            scan_only: true,
            ..self.clone()
        }
    }

    pub(crate) fn tracks_threats(&self) -> bool {
        self.map.is_some()
    }

    /// Up to 16 random moves on a board of `size`, in a 7x7 square so that
    /// patterns form: at the first corner, the last or the centre, by
    /// `game`.
    pub(crate) fn random(size: usize, game: usize, rng: &mut crate::rng::SplitMix64) -> Self {
        let span = size.min(7);
        let corner = [0, size - span, (size - span) / 2][game % 3];
        let mut state = Self::from_board(&Board::new(size).unwrap(), Stone::Black);
        for ply in 0..8 + rng.below(9) {
            let mut at = || coord(corner + rng.below(span));
            // An occupied cell loses the turn.
            let _ = state.make(Move::new(at(), at()), [Stone::Black, Stone::White][ply % 2]);
        }
        state
    }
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
    fn states_that_differ_in_one_field_are_not_equal() {
        let mut s = state(9);
        s.make(Move::new(4, 4), Stone::Black).unwrap();
        s.make(Move::new(4, 5), Stone::White).unwrap();
        let changes: [fn(&mut SearchState); 5] = [
            |s| s.size = 10,
            |s| s.cells[0] = Stone::Black,
            |s| s.stones += 1,
            |s| s.zobrist ^= 1,
            |s| s.undo.swap(0, 1),
        ];
        for (field, change) in changes.iter().enumerate() {
            let mut other = s.clone();
            change(&mut other);
            assert_ne!(s, other, "field {field}");
        }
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
        // As an index, the second one would be a cell of the next row.
        for mv in [Move::new(5, 0), Move::new(0, 5)] {
            assert!(matches!(
                s.make(mv, Stone::White),
                Err(MoveError::OutOfBounds { .. })
            ));
        }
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

    #[test]
    fn the_map_follows_the_moves_and_does_not_count_for_equality() {
        let mut s = state(9);
        let plain = s.clone();
        s.track_threats();
        assert_eq!(s, plain);
        for (row, col) in [(4, 4), (0, 0), (4, 5), (8, 8), (4, 6)] {
            let stone = [Stone::Black, Stone::White][s.ply() % 2];
            s.make(Move::new(row, col), stone).unwrap();
            s.debug_check_map();
        }
        assert!(s.make(Move::new(4, 4), Stone::White).is_err());
        s.debug_check_map();
        assert_eq!(s.four_threats(Stone::Black, true).len(), 4);
        while s.unmake().is_some() {
            s.debug_check_map();
        }
        assert_eq!(s, plain);
        let map = s.take_map();
        assert!(!s.tracks_threats());
        s.return_map(map);
        assert!(s.tracks_threats());
    }

    #[test]
    fn answers_for_no_player_do_not_depend_on_the_map() {
        let answers = |s: &SearchState| {
            (
                s.winning_move(Stone::Empty),
                s.four_threats(Stone::Empty, true),
                s.has_any_four_threat(Stone::Empty, true),
                s.three_threats(Stone::Empty, true),
            )
        };
        // A two, from which Black makes threes but no four; then also a
        // three, from which it makes fours.
        for cells in [
            &[(7, 3), (7, 4)][..],
            &[(7, 3), (7, 4), (4, 3), (4, 4), (4, 5)],
        ] {
            let mut s = state(9);
            for &(row, col) in cells {
                s.make(Move::new(row, col), Stone::Black).unwrap();
            }
            let scanned = answers(&s);
            s.track_threats();
            assert_eq!(answers(&s), scanned);
        }
    }
}

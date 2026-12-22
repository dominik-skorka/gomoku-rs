//! Threat detection shared by the searches.
//!
//! Port of `gomoku_brain/threat_detect.py` at Python `57bead3`, following
//! the JIT kernels Python runs by default (`find_winning_move_grid`,
//! `find_four_threats_grid`, `find_three_threats_grid`,
//! `has_any_four_threat_grid`, `has_unblockable_four_grid`,
//! `count_distinct_three_cells_grid`). Every scan tries the empty cells
//! within distance 2 of a stone, in row-major order (Python's
//! `get_candidates_grid`); an empty board has none. The functions read any
//! [`BoardView`]; none changes it.

use gomoku_core::{BoardView, DIRECTIONS, Move, Stone};

use crate::alphabeta_ordering::winning_move;
use crate::candidates::{self, NearCells};
use crate::line_patterns::{
    Cell, Cells, five_cells_through, stone_at, straight_three_defences, three_defences,
};

/// The cells a scan tries: empty cells within distance 2 of a stone,
/// row-major; none on an empty board.
pub(crate) fn scan_cells(board: &(impl BoardView + ?Sized)) -> NearCells {
    candidates::near_cells(board, 2)
}

fn cell(mv: Move) -> Cell {
    (usize::from(mv.row), usize::from(mv.col))
}

/// Board coordinates fit in `u8` (boards are at most 25 cells wide).
pub(crate) fn to_move((row, col): Cell) -> Move {
    let coord = |v: usize| u8::try_from(v).unwrap_or(u8::MAX);
    Move::new(coord(row), coord(col))
}

/// A cell where `stone` makes five or more at once, or `None` (Python's
/// `_find_winning_move`, JIT `find_winning_move_grid`).
///
/// The cells tried are the empty cells within distance 2 of a stone, in
/// row-major order, and the first winning one is returned; an empty board
/// has none.
///
/// # Examples
///
/// ```
/// use gomoku_brain::threat_detect::find_winning_move;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = (3..7).fold(Board::new(15).unwrap(), |b, col| {
///     b.place_stone(Move::new(7, col), Stone::Black).unwrap()
/// });
/// assert_eq!(find_winning_move(&board, Stone::Black), Some(Move::new(7, 2)));
/// assert_eq!(find_winning_move(&board, Stone::White), None);
/// ```
#[must_use]
pub fn find_winning_move(board: &(impl BoardView + ?Sized), stone: Stone) -> Option<Move> {
    winning_move(board, scan_cells(board), stone)
}

/// `(count, open ends, end cells)` of the unbroken run of `stone` through
/// `cell` along `dir` (Python's `_line_cells`).
///
/// `count` is the number of `stone` neighbours in both directions, not
/// counting `cell` itself, which is never read. The end cells are the
/// empty cells just past each end of the run, the `dir` end first; `open
/// ends` is their number. A cell off the board, or a `dir` that is not a
/// unit step, gives `(0, 0, [])`.
///
/// # Examples
///
/// ```
/// use gomoku_brain::threat_detect::line_cells;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(15).unwrap()
///     .place_stone(Move::new(7, 5), Stone::Black).unwrap()
///     .place_stone(Move::new(7, 6), Stone::Black).unwrap()
///     .place_stone(Move::new(7, 8), Stone::White).unwrap();
/// // `_XX.O` through (7, 7): two neighbours, one open end at (7, 4).
/// assert_eq!(line_cells(&board, (7, 7), (0, 1), Stone::Black), (2, 1, vec![(7, 4)]));
/// ```
#[must_use]
pub fn line_cells(
    board: &(impl BoardView + ?Sized),
    (row, col): Cell,
    (dr, dc): (isize, isize),
    stone: Stone,
) -> (usize, usize, Vec<Cell>) {
    let step_ok = (-1..=1).contains(&dr) && (-1..=1).contains(&dc) && (dr, dc) != (0, 0);
    let (Ok(r0), Ok(c0)) = (isize::try_from(row), isize::try_from(col)) else {
        return (0, 0, Vec::new());
    };
    if !step_ok || board.get(row, col).is_none() {
        return (0, 0, Vec::new());
    }
    let mut count = 0;
    let mut ends = Vec::with_capacity(2);
    for sign in [1, -1] {
        let (mut r, mut c) = (r0 + sign * dr, c0 + sign * dc);
        while stone_at(board, r, c) == Some(stone) {
            count += 1;
            r += sign * dr;
            c += sign * dc;
        }
        if stone_at(board, r, c) == Some(Stone::Empty) {
            // On the board, so both coordinates are non-negative.
            ends.push((r.unsigned_abs(), c.unsigned_abs()));
        }
    }
    (count, ends.len(), ends)
}

/// Every move that makes a four for `stone`, with its defence: the one
/// cell that stops it, or `None` when it cannot be blocked (Python's
/// `_find_four_threats`, JIT `find_four_threats_grid`).
///
/// A four is a move after which an empty cell would complete five or more
/// through it on some line; with `split`, the split fours `XXX_X` and
/// `XX_XX` count. A move is unblockable when it makes five or more at
/// once, a live four (two completion cells on one line), or fours on two
/// or more lines. Unblockable moves come first; within each group the
/// order is row-major.
///
/// # Examples
///
/// ```
/// use gomoku_brain::threat_detect::find_four_threats;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = (5..8).fold(Board::new(15).unwrap(), |b, col| {
///     b.place_stone(Move::new(7, col), Stone::Black).unwrap()
/// });
/// let fours = find_four_threats(&board, Stone::Black, true);
/// // (7, 4) and (7, 8) make live fours; (7, 3) and (7, 9) split fours.
/// assert_eq!(fours, vec![
///     (Move::new(7, 4), None),
///     (Move::new(7, 8), None),
///     (Move::new(7, 3), Some(Move::new(7, 4))),
///     (Move::new(7, 9), Some(Move::new(7, 8))),
/// ]);
/// ```
#[must_use]
pub fn find_four_threats(
    board: &(impl BoardView + ?Sized),
    stone: Stone,
    split: bool,
) -> Vec<(Move, Option<Move>)> {
    collect_fours(scan_cells(board), |mv, line| {
        let (run, cells) = five_cells_through(board, cell(mv), DIRECTIONS[line], stone, split);
        match cells[..] {
            [] if run < 5 => LineFour::None,
            [only] => LineFour::Blockable(to_move(only)),
            _ => LineFour::Open,
        }
    })
}

/// What a move makes on one line, for [`collect_fours`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum LineFour {
    None,
    /// A four with one completion cell.
    Blockable(Move),
    /// Five or more, or a live four.
    Open,
}

/// The result of [`find_four_threats`] from the moves `cells` (row-major)
/// and what each makes on a line (an index into [`DIRECTIONS`]).
pub(crate) fn collect_fours(
    cells: impl Iterator<Item = Move>,
    four: impl Fn(Move, usize) -> LineFour,
) -> Vec<(Move, Option<Move>)> {
    let mut unblockable = Vec::new();
    let mut blockable = Vec::new();
    for mv in cells {
        let mut open = false;
        let mut defences = 0;
        let mut defence = None;
        for line in 0..DIRECTIONS.len() {
            match four(mv, line) {
                LineFour::None => {}
                LineFour::Blockable(only) => {
                    defences += 1;
                    defence = Some(only);
                }
                LineFour::Open => open = true,
            }
        }
        if open || defences >= 2 {
            unblockable.push((mv, None));
        } else if defences == 1 {
            blockable.push((mv, defence));
        }
    }
    unblockable.extend(blockable);
    unblockable
}

/// The three defences of `stone` at `cell` along `dir`: split or straight.
fn threes_at(
    board: &(impl BoardView + ?Sized),
    at: Cell,
    dir: (isize, isize),
    stone: Stone,
    split: bool,
) -> Cells<3> {
    if split {
        three_defences(board, at, dir, stone)
    } else {
        straight_three_defences(board, at, dir, stone)
    }
}

/// Every move that makes a three for `stone`, with the cells that stop it
/// (Python's `_find_three_threats`, JIT `find_three_threats_grid`).
///
/// A three is a move after which one more stone makes a live four; without
/// `split` only moves completing an unbroken run of three count (see
/// [`three_defences`] and [`straight_three_defences`]). There is one entry
/// per move and direction, with up to three defence cells. Moves making
/// threes on more lines come first; otherwise the order is row-major, then
/// by direction.
///
/// # Examples
///
/// ```
/// use gomoku_brain::threat_detect::find_three_threats;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(15).unwrap()
///     .place_stone(Move::new(7, 6), Stone::Black).unwrap()
///     .place_stone(Move::new(7, 7), Stone::Black).unwrap();
/// let threes = find_three_threats(&board, Stone::Black, false);
/// assert_eq!(threes[0], (Move::new(7, 5), vec![Move::new(7, 4), Move::new(7, 8)]));
/// ```
#[must_use]
pub fn find_three_threats(
    board: &(impl BoardView + ?Sized),
    stone: Stone,
    split: bool,
) -> Vec<(Move, Vec<Move>)> {
    collect_threes(scan_cells(board), |mv, line| {
        let cells = threes_at(board, cell(mv), DIRECTIONS[line], stone, split);
        (!cells.is_empty()).then(|| cells.into_iter().map(to_move))
    })
}

/// The result of [`find_three_threats`] from the moves `cells` (row-major)
/// and the defences of the three each makes on a line (an index into
/// [`DIRECTIONS`]), `None` if it makes no three.
pub(crate) fn collect_threes<D: Iterator<Item = Move>>(
    cells: impl Iterator<Item = Move>,
    defences: impl Fn(Move, usize) -> Option<D>,
) -> Vec<(Move, Vec<Move>)> {
    let mut threats: Vec<(Move, Vec<Move>, usize)> = Vec::new();
    for mv in cells {
        let first = threats.len();
        for line in 0..DIRECTIONS.len() {
            if let Some(cells) = defences(mv, line) {
                threats.push((mv, cells.collect(), 0));
            }
        }
        let degree = threats.len() - first;
        for entry in &mut threats[first..] {
            entry.2 = degree;
        }
    }
    // Stable: equal degrees keep the scan order.
    threats.sort_by_key(|entry| std::cmp::Reverse(entry.2));
    threats
        .into_iter()
        .map(|(mv, cells, _)| (mv, cells))
        .collect()
}

/// Whether `stone` has a move that makes a four (Python's
/// `_has_any_four_threat`, JIT `has_any_four_threat_grid`); with `split`,
/// split fours count. Stops at the first one.
#[must_use]
pub fn has_any_four_threat(board: &(impl BoardView + ?Sized), stone: Stone, split: bool) -> bool {
    scan_cells(board).any(|mv| {
        DIRECTIONS
            .iter()
            .any(|&dir| makes_four(board, cell(mv), dir, stone, split))
    })
}

/// Whether `stone` on the empty `at` would make a four (or five) along
/// `dir`.
fn makes_four(
    board: &(impl BoardView + ?Sized),
    at: Cell,
    dir: (isize, isize),
    stone: Stone,
    split: bool,
) -> bool {
    let (run, cells) = five_cells_through(board, at, dir, stone, split);
    run >= 5 || !cells.is_empty()
}

/// The fours of `stone` in one position, to answer for many moves of
/// `stone` whether it has a four after them without scanning the board
/// again.
///
/// [`after`](Self::after) equals [`has_any_four_threat`] on the position
/// with one more `stone` on `mv`, because:
///
/// - a cell that makes a four is within distance 2 of a stone (its run is
///   joined to a stone, or a split four has one just past the gap), so the
///   radius-2 limit of the scan leaves none out;
/// - what a cell makes along a line depends on that line alone, and one
///   more `stone` there can only lengthen a run or fill a gap. So a cell
///   that makes a four still does after `mv`, unless it is `mv` itself;
/// - a cell that makes a four only after `mv` does so on a line through
///   `mv`, at most four cells away: with `mv` farther off, the stones
///   between them would already have made five.
#[derive(Debug)]
pub(crate) struct FoursBefore {
    stone: Stone,
    split: bool,
    /// The first two cells where `stone` makes a four: with two, one is
    /// always left after a move.
    cells: [Option<Move>; 2],
}

impl FoursBefore {
    /// Scans `board` once for the fours of `stone`.
    pub(crate) fn new(board: &(impl BoardView + ?Sized), stone: Stone, split: bool) -> Self {
        let mut fours = scan_cells(board).filter(|&mv| {
            DIRECTIONS
                .iter()
                .any(|&dir| makes_four(board, cell(mv), dir, stone, split))
        });
        Self {
            stone,
            split,
            cells: [fours.next(), fours.next()],
        }
    }

    /// Whether `stone` has a move that makes a four once it also holds
    /// `mv`. `board` is the scanned position with `stone` on `mv`.
    pub(crate) fn after(&self, board: &(impl BoardView + ?Sized), mv: Move) -> bool {
        self.cells.iter().flatten().any(|&four| four != mv)
            || DIRECTIONS
                .iter()
                .any(|&dir| self.four_on_line(board, mv, dir))
    }

    /// Whether an empty cell within four of `mv` along `dir` makes a four
    /// on that line.
    fn four_on_line(
        &self,
        board: &(impl BoardView + ?Sized),
        mv: Move,
        (dr, dc): (isize, isize),
    ) -> bool {
        (-4..=4).any(|off: isize| {
            let at = usize::from(mv.row)
                .checked_add_signed(off * dr)
                .zip(usize::from(mv.col).checked_add_signed(off * dc));
            at.is_some_and(|(row, col)| {
                board.get(row, col) == Some(Stone::Empty)
                    && makes_four(board, (row, col), (dr, dc), self.stone, self.split)
            })
        })
    }
}

/// Whether `stone` on the empty `mv` could not be blocked (JIT
/// `is_unblockable_four_at`): five or more, a live four, or fours on two
/// lines with different completion cells.
pub(crate) fn is_unblockable_four_at(
    board: &(impl BoardView + ?Sized),
    mv: Move,
    stone: Stone,
    split: bool,
) -> bool {
    let mut first: Option<Cell> = None;
    for &dir in &DIRECTIONS {
        let (run, cells) = five_cells_through(board, cell(mv), dir, stone, split);
        if run >= 5 || cells.len() == 2 {
            return true;
        }
        if let [only] = cells[..] {
            if first.is_some_and(|seen| seen != only) {
                return true;
            }
            first = Some(only);
        }
    }
    false
}

/// Whether `stone` has a move that cannot be blocked (Python's
/// `_has_unblockable_four`, JIT `has_unblockable_four_grid`): five or
/// more, a live four, or fours on two lines with different completion
/// cells (a completion cell lies on one line only, so this is the
/// unblockable class of [`find_four_threats`]). Stops at the first one.
#[must_use]
pub fn has_unblockable_four(board: &(impl BoardView + ?Sized), stone: Stone, split: bool) -> bool {
    scan_cells(board).any(|mv| is_unblockable_four_at(board, mv, stone, split))
}

/// The number of distinct moves that make a three for `stone`, counting
/// stops once it reaches `cap` (Python's `_count_distinct_three_cells`, JIT
/// `count_distinct_three_cells_grid`); with `split`, split threes count.
///
/// As in the kernel, the cap is checked after each move found, so a `cap`
/// of 0 still reports the first one.
#[must_use]
pub fn count_distinct_three_cells(
    board: &(impl BoardView + ?Sized),
    stone: Stone,
    cap: usize,
    split: bool,
) -> usize {
    let mut count = 0;
    for mv in scan_cells(board) {
        if DIRECTIONS
            .iter()
            .any(|&dir| !threes_at(board, cell(mv), dir, stone, split).is_empty())
        {
            count += 1;
            if count >= cap {
                return count;
            }
        }
    }
    count
}

/// A tactical shortcut found before a search (Python's `probe_immediate`
/// tags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Immediate {
    /// The side to move completes five here (`"instant_win"`).
    Win(Move),
    /// The opponent would complete five here; playing it blocks
    /// (`"instant_block"`).
    Block(Move),
}

impl Immediate {
    /// The move to play.
    #[must_use]
    pub fn mv(self) -> Move {
        match self {
            Self::Win(mv) | Self::Block(mv) => mv,
        }
    }
}

/// An immediate win for `stone`, else the block of the opponent's
/// immediate win, else `None` (Python's `probe_immediate`).
///
/// `Stone::Empty` has no side to play and gives `None` (Python raises).
///
/// # Examples
///
/// ```
/// use gomoku_brain::threat_detect::{probe_immediate, Immediate};
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = (3..7).fold(Board::new(15).unwrap(), |b, col| {
///     b.place_stone(Move::new(7, col), Stone::Black).unwrap()
/// });
/// assert_eq!(probe_immediate(&board, Stone::Black), Some(Immediate::Win(Move::new(7, 2))));
/// assert_eq!(probe_immediate(&board, Stone::White), Some(Immediate::Block(Move::new(7, 2))));
/// ```
#[must_use]
pub fn probe_immediate(board: &(impl BoardView + ?Sized), stone: Stone) -> Option<Immediate> {
    let opponent = stone.opponent()?;
    find_winning_move(board, stone)
        .map(Immediate::Win)
        .or_else(|| find_winning_move(board, opponent).map(Immediate::Block))
}

#[cfg(test)]
mod tests {
    use gomoku_core::{Board, SearchBoard};

    use super::*;
    use crate::rng::SplitMix64;
    use crate::search_state::SearchState;

    fn board(stones: &[(u8, u8, Stone)]) -> Board {
        stones
            .iter()
            .fold(Board::new(15).expect("valid size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("empty cell")
            })
    }

    fn row(cols: &[u8], stone: Stone) -> Vec<(u8, u8, Stone)> {
        cols.iter().map(|&c| (7, c, stone)).collect()
    }

    /// `FoursBefore::after` against the full scan, for every empty cell of
    /// random positions: sizes 5-25, sparse to nearly full, either colour
    /// dominating.
    #[test]
    fn fours_after_a_move_equal_the_full_scan() {
        let mut rng = SplitMix64::new(58);
        // Answers seen, by (some four before the move, a four after it).
        let mut seen = [[0_u32; 2]; 2];
        for round in 0..1_500 {
            // Mostly small boards: only a five blocked on every side leaves
            // no four after it, which is rare on a large one.
            let size = 5 + rng.below(if round % 5 == 0 { 21 } else { 5 });
            let density = 5 + rng.below(90);
            let black_share = 20 + rng.below(61);
            let mut b = Board::new(size).expect("valid size");
            for i in 0..size * size {
                if rng.below(100) < density {
                    let stone = if rng.below(100) < black_share {
                        Stone::Black
                    } else {
                        Stone::White
                    };
                    b = b
                        .place_stone(to_move((i / size, i % size)), stone)
                        .expect("empty cell");
                }
            }
            let mut state = SearchState::from_board(&b, Stone::Black);
            for (stone, split) in [
                (Stone::Black, true),
                (Stone::Black, false),
                (Stone::White, true),
                (Stone::White, false),
            ] {
                let fours = FoursBefore::new(&state, stone, split);
                let before = has_any_four_threat(&state, stone, split);
                for i in 0..size * size {
                    let mv = to_move((i / size, i % size));
                    if state.make(mv, stone).is_err() {
                        continue;
                    }
                    let full = has_any_four_threat(&state, stone, split);
                    assert_eq!(
                        fours.after(&state, mv),
                        full,
                        "round {round}, {stone:?} at {mv:?}, split {split}: {:?}",
                        state.cells()
                    );
                    seen[usize::from(before)][usize::from(full)] += 1;
                    state.unmake();
                }
            }
        }
        assert!(seen.iter().flatten().all(|&n| n > 100), "{seen:?}");
    }

    #[test]
    fn empty_board_has_no_winning_cell() {
        assert_eq!(find_winning_move(&board(&[]), Stone::Black), None);
    }

    #[test]
    fn open_four_wins_at_its_first_end_in_row_major_order() {
        let b = board(&row(&[3, 4, 5, 6], Stone::Black));
        assert_eq!(find_winning_move(&b, Stone::Black), Some(Move::new(7, 2)));
    }

    #[test]
    fn split_four_wins_in_the_gap() {
        let b = board(&row(&[3, 4, 6, 7], Stone::Black));
        assert_eq!(find_winning_move(&b, Stone::Black), Some(Move::new(7, 5)));
    }

    #[test]
    fn blocked_four_wins_at_the_open_end_only() {
        let mut stones = row(&[3, 4, 5, 6], Stone::Black);
        stones.push((7, 2, Stone::White));
        let b = board(&stones);
        assert_eq!(find_winning_move(&b, Stone::Black), Some(Move::new(7, 7)));
        // Blocked at both ends: no cell.
        stones.push((7, 7, Stone::White));
        assert_eq!(find_winning_move(&board(&stones), Stone::Black), None);
    }

    #[test]
    fn vertical_win_earlier_in_row_major_order_comes_first() {
        // A horizontal four on row 9 wins at (9, 2); a vertical four in
        // column 12, rows 4-7, wins at (3, 12), which comes first.
        let mut stones = vec![
            (9, 3, Stone::Black),
            (9, 4, Stone::Black),
            (9, 5, Stone::Black),
            (9, 6, Stone::Black),
        ];
        stones.extend((4..8).map(|r| (r, 12, Stone::Black)));
        assert_eq!(
            find_winning_move(&board(&stones), Stone::Black),
            Some(Move::new(3, 12))
        );
    }

    #[test]
    fn three_is_not_a_win() {
        let b = board(&row(&[3, 4, 5], Stone::Black));
        assert_eq!(find_winning_move(&b, Stone::Black), None);
    }

    fn mv(r: u8, c: u8) -> Move {
        Move::new(r, c)
    }

    #[test]
    fn empty_board_has_no_threats() {
        let b = board(&[]);
        assert_eq!(find_four_threats(&b, Stone::Black, true), Vec::new());
        assert_eq!(find_three_threats(&b, Stone::Black, true), Vec::new());
        assert!(!has_any_four_threat(&b, Stone::Black, true));
        assert!(!has_unblockable_four(&b, Stone::Black, true));
        assert_eq!(count_distinct_three_cells(&b, Stone::Black, 99, true), 0);
        assert_eq!(probe_immediate(&b, Stone::Black), None);
    }

    #[test]
    fn split_fours_count_only_with_split() {
        let b = board(&row(&[5, 6, 7], Stone::Black));
        assert_eq!(
            find_four_threats(&b, Stone::Black, false),
            vec![(mv(7, 4), None), (mv(7, 8), None)]
        );
        assert_eq!(find_four_threats(&b, Stone::Black, true).len(), 4);
    }

    #[test]
    fn filling_the_gap_of_xx_xx_makes_five() {
        let b = board(&row(&[3, 4, 6, 7], Stone::Black));
        for split in [false, true] {
            assert_eq!(
                find_four_threats(&b, Stone::Black, split)[0],
                (mv(7, 5), None)
            );
        }
        // (7, 2) extends XX to a split four XXX_XX completed at the gap.
        assert!(find_four_threats(&b, Stone::Black, true).contains(&(mv(7, 2), Some(mv(7, 5)))));
        assert!(
            !find_four_threats(&b, Stone::Black, false)
                .iter()
                .any(|&(m, _)| m == mv(7, 2))
        );
    }

    #[test]
    fn an_overline_is_unblockable() {
        let b = board(&row(&[2, 3, 4, 6, 7, 8], Stone::Black));
        // (7, 5) joins both runs into seven.
        assert!(find_four_threats(&b, Stone::Black, false).contains(&(mv(7, 5), None)));
        assert!(has_unblockable_four(&b, Stone::Black, false));
    }

    #[test]
    fn a_four_at_the_edge_has_one_defence() {
        let b = board(&[
            (0, 0, Stone::Black),
            (0, 1, Stone::Black),
            (0, 2, Stone::Black),
        ]);
        let fours = find_four_threats(&b, Stone::Black, false);
        assert_eq!(fours, vec![(mv(0, 3), Some(mv(0, 4)))]);
        assert!(has_any_four_threat(&b, Stone::Black, false));
        assert!(!has_unblockable_four(&b, Stone::Black, false));
    }

    #[test]
    fn dead_fours_on_two_lines_are_unblockable() {
        let mut stones = row(&[3, 4, 5], Stone::Black);
        stones.push((7, 2, Stone::White));
        stones.extend([
            (4, 6, Stone::Black),
            (5, 6, Stone::Black),
            (6, 6, Stone::Black),
        ]);
        stones.push((3, 6, Stone::White));
        let b = board(&stones);
        let fours = find_four_threats(&b, Stone::Black, false);
        assert!(fours.contains(&(mv(7, 6), None)));
        assert!(has_unblockable_four(&b, Stone::Black, false));
        // Unblockable moves come first.
        let first_blocked = fours
            .iter()
            .position(|(_, d)| d.is_some())
            .unwrap_or(fours.len());
        assert!(fours[first_blocked..].iter().all(|(_, d)| d.is_some()));
    }

    #[test]
    fn a_three_needs_room_for_a_live_four() {
        // O_XX__O: (7, 7) makes O_XXX_O and (7, 4) OXXX__O, neither of
        // which can become _XXXX_, so no move makes a three.
        let mut stones = row(&[5, 6], Stone::Black);
        stones.extend([(7, 3, Stone::White), (7, 9, Stone::White)]);
        let b = board(&stones);
        for split in [false, true] {
            assert_eq!(find_three_threats(&b, Stone::Black, split), Vec::new());
            assert_eq!(count_distinct_three_cells(&b, Stone::Black, 99, split), 0);
        }
    }

    #[test]
    fn split_threes_count_only_with_split() {
        let b = board(&row(&[5, 6], Stone::Black));
        let split = find_three_threats(&b, Stone::Black, true);
        assert!(split.contains(&(mv(7, 8), vec![mv(7, 4), mv(7, 7), mv(7, 9)])));
        let straight = find_three_threats(&b, Stone::Black, false);
        assert!(!straight.iter().any(|(m, _)| *m == mv(7, 8)));
        assert_eq!(
            straight,
            vec![
                (mv(7, 4), vec![mv(7, 3), mv(7, 7)]),
                (mv(7, 7), vec![mv(7, 4), mv(7, 8)]),
            ]
        );
    }

    #[test]
    fn threes_on_more_lines_come_first() {
        // (7, 7) makes threes along row 7 and column 7; (7, 4) only one.
        let b = board(&[
            (7, 5, Stone::Black),
            (7, 6, Stone::Black),
            (5, 7, Stone::Black),
            (6, 7, Stone::Black),
        ]);
        let threes = find_three_threats(&b, Stone::Black, false);
        assert_eq!(threes[0].0, mv(7, 7));
        assert_eq!(threes[1].0, mv(7, 7));
        assert!(threes[2..].iter().all(|(m, _)| *m != mv(7, 7)));
        // Row 7, column 7 and two anti-diagonals: (7, 7), (4, 7), (5, 8), (6, 6),
        // (7, 4), (8, 5).
        assert_eq!(count_distinct_three_cells(&b, Stone::Black, 99, false), 6);
        assert_eq!(count_distinct_three_cells(&b, Stone::Black, 2, false), 2);
        // As in the kernel, a cap of 0 still reports the first cell.
        assert_eq!(count_distinct_three_cells(&b, Stone::Black, 0, false), 1);
    }

    #[test]
    fn line_cells_count_neighbours_and_open_ends() {
        let mut stones = row(&[4, 5], Stone::Black);
        stones.push((7, 7, Stone::White));
        let b = board(&stones);
        assert_eq!(
            line_cells(&b, (7, 6), (0, 1), Stone::Black),
            (2, 1, vec![(7, 3)])
        );
        assert_eq!(
            line_cells(&b, (7, 6), (1, 0), Stone::Black),
            (0, 2, vec![(8, 6), (6, 6)])
        );
        assert_eq!(
            line_cells(&b, (0, 0), (-1, 0), Stone::Black),
            (0, 1, vec![(1, 0)])
        );
        assert_eq!(
            line_cells(&b, (15, 0), (0, 1), Stone::Black),
            (0, 0, vec![])
        );
        assert_eq!(line_cells(&b, (7, 6), (2, 0), Stone::Black), (0, 0, vec![]));
    }

    #[test]
    fn probe_prefers_the_own_win_over_the_block() {
        let mut stones = row(&[3, 4, 5, 6], Stone::White);
        stones.extend((3..7).map(|r| (r, 12, Stone::Black)));
        let b = board(&stones);
        assert_eq!(
            probe_immediate(&b, Stone::Black),
            Some(Immediate::Win(mv(2, 12)))
        );
        assert_eq!(
            probe_immediate(&b, Stone::White),
            Some(Immediate::Win(mv(7, 2)))
        );
        let only_black = board(&(3..7).map(|r| (r, 12, Stone::Black)).collect::<Vec<_>>());
        assert_eq!(
            probe_immediate(&only_black, Stone::White),
            Some(Immediate::Block(mv(2, 12)))
        );
        assert_eq!(probe_immediate(&b, Stone::Empty), None);
        assert_eq!(Immediate::Block(mv(1, 1)).mv(), mv(1, 1));
    }
}

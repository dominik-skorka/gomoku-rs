//! Move classification for the `alphabeta` search: wins, fours, threes
//! and forks.
//!
//! Port of `gomoku_brain/alphabeta_ordering.py` and the static
//! `AlphaBetaBrain._find_urgent_move` at Python `57bead3`, following the
//! JIT kernels Python runs by default (`check_winner_grid`,
//! `is_four_threat`, `makes_four_threat`, `find_four_threats_grid`,
//! `find_three_threats_grid`, `find_winning_move_grid`). The helpers read
//! any [`BoardView`]; none changes it, except [`scored_moves`], which plays
//! each move on a [`SearchState`] and takes it back.

use std::fmt;

use gomoku_core::{BoardView, DIRECTIONS, Move, SearchBoard, Stone};

use crate::evaluate::{PatternWeights, evaluate};
use crate::line_patterns::{five_cells_through, stone_at, straight_three_defences};
use crate::search_budget::SearchBudget;
use crate::search_state::SearchState;

/// Win length the search checks, whatever the game's (as Python).
const WIN_LENGTH: usize = 5;

fn cell(mv: Move) -> (usize, usize) {
    (usize::from(mv.row), usize::from(mv.col))
}

fn signed(value: u8) -> isize {
    isize::from(value)
}

/// Length of the unbroken run of `stone` through `mv`, counting `mv` as
/// `stone`, along `(dr, dc)`.
fn run_through(
    board: &(impl BoardView + ?Sized),
    mv: Move,
    (dr, dc): (isize, isize),
    stone: Stone,
) -> usize {
    let mut count = 1;
    for sign in [1, -1] {
        let (mut r, mut c) = (signed(mv.row) + sign * dr, signed(mv.col) + sign * dc);
        while stone_at(board, r, c) == Some(stone) {
            count += 1;
            r += sign * dr;
            c += sign * dc;
        }
    }
    count
}

fn opponent(stone: Stone) -> Stone {
    stone.opponent().unwrap_or(Stone::Empty)
}

/// Whether the stone on `mv` is part of five or more in a row (Python's
/// `_check_win`, JIT `check_winner_grid` with length 5). `false` when `mv`
/// is empty or off the board.
#[must_use]
pub fn check_win(board: &(impl BoardView + ?Sized), mv: Move) -> bool {
    match board.at(mv) {
        Some(stone) if stone != Stone::Empty => DIRECTIONS
            .iter()
            .any(|&dir| run_through(board, mv, dir, stone) >= WIN_LENGTH),
        _ => false,
    }
}

/// Open threes through `mv` if `stone` were placed there: exactly three in
/// a row, the placed stone included, with both ends empty (0-4).
#[must_use]
pub fn count_open_threes_at(board: &(impl BoardView + ?Sized), mv: Move, stone: Stone) -> usize {
    DIRECTIONS
        .iter()
        .filter(|&&(dr, dc)| {
            let mut count = 1;
            let mut open = 0;
            for sign in [1, -1] {
                let (mut r, mut c) = (signed(mv.row) + sign * dr, signed(mv.col) + sign * dc);
                while stone_at(board, r, c) == Some(stone) {
                    count += 1;
                    r += sign * dr;
                    c += sign * dc;
                }
                if stone_at(board, r, c) == Some(Stone::Empty) {
                    open += 1;
                }
            }
            count == 3 && open == 2
        })
        .count()
}

/// Whether `stone` on `mv` makes four or more in a row, unbroken, blocked
/// or not (JIT `is_four_threat`; split fours are left out on purpose).
fn makes_unbroken_four(board: &(impl BoardView + ?Sized), mv: Move, stone: Stone) -> bool {
    DIRECTIONS
        .iter()
        .any(|&dir| run_through(board, mv, dir, stone) >= 4)
}

/// Whether `mv` makes an unbroken four for `stone` or blocks one of the
/// opponent's (Python's `_is_four_threat_move`). The cell itself is not
/// read, so the board may be the one before or after the move.
#[must_use]
pub fn is_four_threat_move(board: &(impl BoardView + ?Sized), mv: Move, stone: Stone) -> bool {
    makes_unbroken_four(board, mv, stone) || makes_unbroken_four(board, mv, opponent(stone))
}

/// `moves` split into threats and the rest, each in their original order
/// (Python's `_split_threats`): a threat makes an unbroken four for either
/// side, or with `include_forks` two open threes for either side.
#[must_use]
pub fn split_threats(
    board: &(impl BoardView + ?Sized),
    moves: &[Move],
    stone: Stone,
    include_forks: bool,
) -> (Vec<Move>, Vec<Move>) {
    let other = opponent(stone);
    moves.iter().partition(|&&mv| {
        is_four_threat_move(board, mv, stone)
            || (include_forks
                && (count_open_threes_at(board, mv, stone) >= 2
                    || count_open_threes_at(board, mv, other) >= 2))
    })
}

/// Whether `stone` on `mv` threatens five next move: five already, or a
/// four, straight or split, with an empty completion cell (Python's
/// `_makes_four_threat_move`, JIT `makes_four_threat`). The board is the
/// one before the move.
#[must_use]
pub fn makes_four_threat_move(board: &(impl BoardView + ?Sized), mv: Move, stone: Stone) -> bool {
    DIRECTIONS.iter().any(|&dir| {
        let (run, cells) = five_cells_through(board, cell(mv), dir, stone, true);
        run >= 5 || !cells.is_empty()
    })
}

/// The moves of `moves` that make a four for `stone`, in their order
/// (Python's `_own_four_moves`, JIT `find_four_threats_grid`; Python
/// returns a set, only membership is used). Occupied cells are skipped.
#[must_use]
pub fn own_four_moves(
    board: &(impl BoardView + ?Sized),
    moves: &[Move],
    stone: Stone,
) -> Vec<Move> {
    moves
        .iter()
        .copied()
        .filter(|&mv| board.is_valid_move(mv) && makes_four_threat_move(board, mv, stone))
        .collect()
}

/// Whether `stone` on `mv` completes an unbroken run of exactly three that
/// can still become a live four (Python's `_is_three_threat_move`, JIT
/// `find_three_threats_grid` without split threes). The board is the one
/// before the move; an occupied `mv` is no three.
#[must_use]
pub fn is_three_threat_move(board: &(impl BoardView + ?Sized), mv: Move, stone: Stone) -> bool {
    board.is_valid_move(mv)
        && DIRECTIONS
            .iter()
            .any(|&dir| !straight_three_defences(board, cell(mv), dir, stone).is_empty())
}

/// The first empty candidate where `stone` would make five or more.
pub(crate) fn winning_move(
    board: &(impl BoardView + ?Sized),
    candidates: impl IntoIterator<Item = Move>,
    stone: Stone,
) -> Option<Move> {
    candidates.into_iter().find(|&mv| {
        board.is_valid_move(mv)
            && DIRECTIONS
                .iter()
                .any(|&dir| run_through(board, mv, dir, stone) >= WIN_LENGTH)
    })
}

/// A candidate that wins at once for `stone`, else one that blocks the
/// opponent's immediate win, else `None` (Python's
/// `AlphaBetaBrain._find_urgent_move`, JIT path). The first such candidate
/// in `candidates` order; occupied candidates are skipped.
#[must_use]
pub fn find_urgent_move(
    board: &(impl BoardView + ?Sized),
    candidates: &[Move],
    stone: Stone,
) -> Option<Move> {
    winning_move(board, candidates.iter().copied(), stone)
        .or_else(|| winning_move(board, candidates.iter().copied(), opponent(stone)))
}

/// [`scored_moves`] ran out of time (Python's `ScoringTimeout`): the
/// ranking is incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoringTimeout {
    /// The first move with the highest score among those scored before the
    /// timeout, `None` if none was.
    pub best: Option<Move>,
}

impl fmt::Display for ScoringTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("scoring the moves ran out of time")
    }
}

impl std::error::Error for ScoringTimeout {}

/// Each move scored for `stone` by the static evaluation after playing it,
/// best first (Python's `_scored_moves`).
///
/// The evaluation is [`evaluate`] with the default weights, as Python's
/// JIT state evaluation, so scores are clamped to
/// `±`[`EVAL_CLAMP`](crate::evaluate::EVAL_CLAMP). Equal scores keep the
/// order of `moves` (a stable sort). `state` is left as it was.
///
/// Calls `budget.checkpoint()` before each move. A move that cannot be
/// played (off the board or occupied, or `stone` is [`Stone::Empty`]) is
/// left out; Python's callers never pass one.
///
/// # Errors
///
/// [`ScoringTimeout`] when the budget expires before every move is
/// scored, carrying the best move scored so far.
///
/// # Examples
///
/// ```
/// use gomoku_brain::SearchState;
/// use gomoku_brain::alphabeta_ordering::scored_moves;
/// use gomoku_brain::search_budget::SearchBudget;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(15)
///     .unwrap()
///     .place_stone(Move::new(7, 7), Stone::Black)
///     .unwrap();
/// let mut state = SearchState::from_board(&board, Stone::Black);
/// let moves = [Move::new(0, 0), Move::new(7, 8)];
/// let scored = scored_moves(&mut state, &moves, Stone::Black, SearchBudget::UNLIMITED).unwrap();
/// assert_eq!(scored[0].1, Move::new(7, 8)); // next to the stone: a two
/// assert!(scored[0].0 > scored[1].0);
/// ```
pub fn scored_moves(
    state: &mut SearchState,
    moves: &[Move],
    stone: Stone,
    budget: SearchBudget<'_>,
) -> Result<Vec<(i64, Move)>, ScoringTimeout> {
    let weights = PatternWeights::default();
    let mut scored: Vec<(i64, Move)> = Vec::with_capacity(moves.len());
    for &mv in moves {
        if budget.checkpoint().is_err() {
            let mut best: Option<(i64, Move)> = None;
            for &(score, mv) in &scored {
                if best.is_none_or(|(top, _)| score > top) {
                    best = Some((score, mv));
                }
            }
            return Err(ScoringTimeout {
                best: best.map(|(_, mv)| mv),
            });
        }
        if state.make(mv, stone).is_err() {
            continue;
        }
        let score = evaluate(&*state, stone, &weights);
        let undone = state.unmake();
        debug_assert_eq!(undone, Some((mv, stone)), "the move played is taken back");
        scored.push((score, mv));
    }
    scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    Ok(scored)
}

#[cfg(test)]
mod tests {
    use gomoku_core::Board;

    use super::*;

    fn board(stones: &[(u8, u8, Stone)]) -> Board {
        let mut b = Board::new(15).unwrap();
        for &(r, c, s) in stones {
            b = b.place_stone(Move::new(r, c), s).unwrap();
        }
        b
    }

    fn row(cols: &[u8], stone: Stone) -> Vec<(u8, u8, Stone)> {
        cols.iter().map(|&c| (7, c, stone)).collect()
    }

    const X: Stone = Stone::Black;
    const O: Stone = Stone::White;

    #[test]
    fn check_win_needs_five_through_the_stone() {
        let b = board(&row(&[3, 4, 5, 6, 7], X));
        assert!(check_win(&b, Move::new(7, 5)));
        assert!(!check_win(&b, Move::new(7, 8)), "empty cell");
        let b = board(&row(&[3, 4, 5, 6], X));
        assert!(!check_win(&b, Move::new(7, 6)));
        let b = board(&row(&[0, 1, 2, 3, 4, 5], O));
        assert!(check_win(&b, Move::new(7, 0)), "overline at the edge");
    }

    #[test]
    fn unbroken_fours_for_either_side_are_threats() {
        let b = board(&[row(&[3, 4, 5], X), row(&[10, 11, 12], O)].concat());
        assert!(is_four_threat_move(&b, Move::new(7, 6), X), "own four");
        assert!(is_four_threat_move(&b, Move::new(7, 9), X), "blocks a four");
        assert!(!is_four_threat_move(&b, Move::new(8, 8), X));
        // Split four XX_X + move: not unbroken.
        let b = board(&row(&[3, 4, 6], X));
        assert!(!is_four_threat_move(&b, Move::new(7, 7), X));
        assert!(
            makes_four_threat_move(&b, Move::new(7, 7), X),
            "split four counts here"
        );
    }

    #[test]
    fn split_threats_keeps_order_and_counts_forks_on_request() {
        // A double open three for Black at (7,7): row 7 cols 5,6 and column
        // 7 rows 5,6.
        let b = board(&[row(&[5, 6], X), vec![(5, 7, X), (6, 7, X)]].concat());
        let moves = [Move::new(0, 0), Move::new(7, 7), Move::new(1, 1)];
        assert_eq!(count_open_threes_at(&b, Move::new(7, 7), X), 2);
        assert_eq!(
            split_threats(&b, &moves, O, true),
            (
                vec![Move::new(7, 7)],
                vec![Move::new(0, 0), Move::new(1, 1)]
            )
        );
        assert_eq!(split_threats(&b, &moves, O, false).0, vec![]);
    }

    #[test]
    fn own_fours_skip_occupied_cells() {
        let b = board(&row(&[3, 4, 5], X));
        let moves = [
            Move::new(7, 5),
            Move::new(7, 6),
            Move::new(7, 2),
            Move::new(0, 0),
        ];
        assert_eq!(
            own_four_moves(&b, &moves, X),
            vec![Move::new(7, 6), Move::new(7, 2)]
        );
    }

    #[test]
    fn three_threats_are_straight_and_live() {
        let b = board(&row(&[5, 6], X));
        assert!(is_three_threat_move(&b, Move::new(7, 7), X));
        assert!(!is_three_threat_move(&b, Move::new(7, 6), X), "occupied");
        // O_XX[.]_O blocked.
        let b = board(&[row(&[2, 8], O), row(&[4, 5], X)].concat());
        assert!(!is_three_threat_move(&b, Move::new(7, 6), X));
        // Split three is not straight.
        let b = board(&row(&[4, 5], X));
        assert!(!is_three_threat_move(&b, Move::new(7, 7), X));
    }

    #[test]
    fn urgent_move_prefers_own_win_then_block() {
        let b = board(
            &[
                row(&[0, 1, 2, 3], O),
                vec![(9, 0, X), (9, 1, X), (9, 2, X), (9, 3, X)],
            ]
            .concat(),
        );
        let candidates = [Move::new(7, 4), Move::new(9, 4)];
        assert_eq!(find_urgent_move(&b, &candidates, X), Some(Move::new(9, 4)));
        assert_eq!(find_urgent_move(&b, &candidates, O), Some(Move::new(7, 4)));
        let b = board(&row(&[0, 1, 2, 3], O));
        assert_eq!(
            find_urgent_move(&b, &candidates, X),
            Some(Move::new(7, 4)),
            "block"
        );
        assert_eq!(find_urgent_move(&b, &[Move::new(9, 9)], X), None);
    }

    #[test]
    fn scored_moves_are_best_first_and_stable() {
        let b = board(&row(&[6, 7], X));
        let mut state = SearchState::from_board(&b, X);
        let before = state.clone();
        // Two corners score the same; the extension of the two scores higher.
        let moves = [
            Move::new(0, 0),
            Move::new(7, 8),
            Move::new(14, 14),
            Move::new(7, 7),
        ];
        let scored = scored_moves(&mut state, &moves, X, SearchBudget::UNLIMITED).unwrap();
        let order: Vec<Move> = scored.iter().map(|&(_, m)| m).collect();
        assert_eq!(
            order,
            [Move::new(7, 8), Move::new(0, 0), Move::new(14, 14)],
            "occupied (7, 7) left out"
        );
        assert_eq!(scored[1].0, scored[2].0);
        assert!(scored[0].0 > scored[1].0);
        assert_eq!(state, before);
        let empty = scored_moves(&mut state, &moves, Stone::Empty, SearchBudget::UNLIMITED);
        assert_eq!(empty, Ok(Vec::new()));
    }

    #[test]
    fn a_scoring_timeout_keeps_the_first_best_move() {
        let reads = std::cell::Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let b = board(&row(&[6, 7], X));
        let mut state = SearchState::from_board(&b, X);
        let moves = [
            Move::new(0, 0),
            Move::new(14, 14),
            Move::new(7, 8),
            Move::new(7, 9),
        ];
        // Read 1 starts the budget: deadline 1 + ticks; checkpoint k is read
        // k + 1, so `ticks` moves are checked and `ticks - 1` scored.
        let mut best = |ticks: u32| {
            let budget = SearchBudget::start(f64::from(ticks), &clock);
            scored_moves(&mut state, &moves, X, budget)
                .unwrap_err()
                .best
        };
        assert_eq!(best(1), None);
        assert_eq!(best(3), Some(Move::new(0, 0)), "equal scores: the first");
        assert_eq!(best(4), Some(Move::new(7, 8)));
        assert_eq!(state.ply(), 0);
    }
}

//! Cheap pattern-based move priors, shared by the `alphabeta` move ordering
//! and (in a later phase) MCTS.
//!
//! Port of `gomoku_brain/priors.py` at Python `57bead3`, following the JIT
//! kernel `compute_priors_grid` that Python runs by default. The values are
//! computed with the same `f64` operations in the same order, so they equal
//! Python's bit for bit.

use gomoku_core::{BoardView, Move, Stone};

use crate::line_patterns::{DIRECTIONS, stone_at};

/// Weight of the opponent's line that a move blocks, relative to the
/// mover's own line.
pub const DEFENCE_WEIGHT: f64 = 0.8;

/// Score of a line of `count` stones (neighbours of the move, the move
/// itself not counted) with `open_ends` empty ends (Python's JIT
/// `_PATTERN_TABLE` and `_pattern_score`). Counts above 5 score 0.
#[must_use]
pub fn pattern_score(count: usize, open_ends: usize) -> f64 {
    match (count, open_ends) {
        (5, 0..=2) => 100_000.0,
        (4, 2) => 10_000.0,
        (4, 1) | (3, 2) => 1_000.0,
        (3, 1) | (2, 2) => 100.0,
        (2, 1) | (1, 2) => 10.0,
        (1, 1) => 1.0,
        _ => 0.0,
    }
}

/// Neighbours of `mv` in an unbroken run of `stone` along `(dr, dc)`, both
/// ways, and the number of empty cells that end the run.
fn line_through(
    board: &(impl BoardView + ?Sized),
    mv: Move,
    (dr, dc): (isize, isize),
    stone: Stone,
) -> (usize, usize) {
    let mut count = 0;
    let mut open_ends = 0;
    for sign in [1, -1] {
        let mut r = isize::from(mv.row) + sign * dr;
        let mut c = isize::from(mv.col) + sign * dc;
        while stone_at(board, r, c) == Some(stone) {
            count += 1;
            r += sign * dr;
            c += sign * dc;
        }
        if stone_at(board, r, c) == Some(Stone::Empty) {
            open_ends += 1;
        }
    }
    (count, open_ends)
}

/// Raw, unnormalised prior of `mv` for `stone`: 1, plus per direction the
/// [`pattern_score`] of the mover's line through `mv` and
/// [`DEFENCE_WEIGHT`] times that of the opponent's line.
fn raw_prior(board: &(impl BoardView + ?Sized), mv: Move, stone: Stone) -> f64 {
    let opponent = stone.opponent().unwrap_or(Stone::Empty);
    let mut score = 1.0;
    for &dir in &DIRECTIONS {
        let (count, open) = line_through(board, mv, dir, stone);
        score += pattern_score(count, open);
        let (count, open) = line_through(board, mv, dir, opponent);
        score += DEFENCE_WEIGHT * pattern_score(count, open);
    }
    score
}

/// Normalised priors of `candidates` for `stone` to move, in candidate
/// order, summing to 1 (Python's `compute_priors`).
///
/// Each candidate scores 1 plus, per direction, the pattern score of the
/// line it would extend for `stone` plus 0.8 times that of the opponent
/// line it would block. As in Python's JIT kernel, an occupied candidate
/// is scored like an empty one, and a total of 0 gives uniform priors.
/// Returns an empty vector for no candidates.
///
/// # Examples
///
/// ```
/// use gomoku_brain::priors::compute_priors;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(15).unwrap();
/// let priors = compute_priors(&board, &[Move::new(7, 7), Move::new(0, 0)], Stone::Black);
/// assert_eq!(priors, [0.5, 0.5]);
/// ```
#[must_use]
pub fn compute_priors(
    board: &(impl BoardView + ?Sized),
    candidates: &[Move],
    stone: Stone,
) -> Vec<f64> {
    let raw: Vec<f64> = candidates
        .iter()
        .map(|&mv| raw_prior(board, mv, stone))
        .collect();
    let total: f64 = raw.iter().fold(0.0, |sum, &x| sum + x);
    if total == 0.0 {
        let n = raw.len();
        if n == 0 {
            return raw;
        }
        #[allow(
            clippy::cast_precision_loss,
            reason = "a candidate count is far below 2^52"
        )]
        return vec![1.0 / n as f64; n];
    }
    raw.into_iter().map(|x| x / total).collect()
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "priors must equal Python's bit for bit")]
mod tests {
    use super::*;
    use gomoku_core::Board;

    fn board(stones: &[(u8, u8, Stone)]) -> Board {
        stones
            .iter()
            .fold(Board::new(15).expect("valid size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("empty cell")
            })
    }

    #[test]
    fn table_matches_the_jit_kernel() {
        assert!((0..=2).all(|open| pattern_score(5, open) == 100_000.0));
        assert_eq!(pattern_score(4, 2), 10_000.0);
        assert_eq!(pattern_score(4, 1), 1_000.0);
        assert_eq!(pattern_score(4, 0), 0.0);
        assert_eq!(pattern_score(3, 2), 1_000.0);
        assert_eq!(pattern_score(3, 1), 100.0);
        assert_eq!(pattern_score(2, 2), 100.0);
        assert_eq!(pattern_score(2, 1), 10.0);
        assert_eq!(pattern_score(1, 2), 10.0);
        assert_eq!(pattern_score(1, 1), 1.0);
        assert_eq!(pattern_score(0, 2), 0.0);
        assert_eq!(pattern_score(6, 2), 0.0);
    }

    #[test]
    fn empty_candidates_give_no_priors() {
        assert_eq!(
            compute_priors(&board(&[]), &[], Stone::Black),
            Vec::<f64>::new()
        );
    }

    #[test]
    fn raw_scores_add_own_and_weighted_opponent_lines() {
        // Black at (7,6), White at (7,8). Through (7,7), the black run of
        // one ends at (7,5) (empty) and at the white stone: one open end,
        // score 1. The white run of one is the mirror image: 0.8 * 1. The
        // other three directions are empty and score 0.
        let b = board(&[(7, 6, Stone::Black), (7, 8, Stone::White)]);
        assert_eq!(
            raw_prior(&b, Move::new(7, 7), Stone::Black),
            1.0 + 1.0 + 0.8 * 1.0
        );
        // A far cell scores the baseline only.
        assert_eq!(raw_prior(&b, Move::new(0, 0), Stone::Black), 1.0);
    }

    #[test]
    fn normalised_values_follow_python_arithmetic() {
        let b = board(&[(7, 6, Stone::Black), (7, 8, Stone::White)]);
        let moves = [Move::new(7, 7), Move::new(0, 0)];
        let priors = compute_priors(&b, &moves, Stone::Black);
        let total = 2.8 + 1.0;
        assert_eq!(priors, [2.8 / total, 1.0 / total]);
    }

    #[test]
    fn neighbour_counts_exclude_the_move_and_five_is_scored() {
        // Four black neighbours (7,3)..(7,6), both ends of the line through
        // (7,7) empty: count 4 with two open ends, 10000.
        let four = [
            (7, 3, Stone::Black),
            (7, 4, Stone::Black),
            (7, 5, Stone::Black),
            (7, 6, Stone::Black),
        ];
        let b = board(&four);
        assert_eq!(raw_prior(&b, Move::new(7, 7), Stone::Black), 1.0 + 10_000.0);
        assert_eq!(
            raw_prior(&b, Move::new(7, 7), Stone::White),
            1.0 + 0.8 * 10_000.0
        );
        // Five neighbours (7,2)..(7,6): count 5, scored 100000 (the JIT
        // table row that the pure-Python fallback lacks).
        let mut five = four.to_vec();
        five.push((7, 2, Stone::Black));
        let b = board(&five);
        assert_eq!(
            raw_prior(&b, Move::new(7, 7), Stone::Black),
            1.0 + 100_000.0
        );
        // Five on the left plus one on the right is six neighbours: 0.
        five.push((7, 8, Stone::Black));
        let b = board(&five);
        assert_eq!(raw_prior(&b, Move::new(7, 7), Stone::Black), 1.0);
    }
}

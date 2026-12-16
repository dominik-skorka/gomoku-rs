//! Threat detection shared by the searches.
//!
//! Port of `gomoku_brain/threat_detect.py` at Python `57bead3`, so far only
//! `_find_winning_move`, which the `alphabeta` quiescence search needs. The
//! VCF and PNS scans of that module come with the `threat` phase.

use gomoku_core::{BoardView, Move, Stone};

use crate::alphabeta_ordering::winning_move;
use crate::candidates;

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
    if board.stone_count() == 0 {
        return None;
    }
    winning_move(board, &candidates::radius(board, 2), stone)
}

#[cfg(test)]
mod tests {
    use gomoku_core::Board;

    use super::*;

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
}

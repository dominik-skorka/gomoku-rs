//! Candidate moves: the `radius` move generator.
//!
//! Port of `gomoku_brain/candidates.py`.

use gomoku_core::{BoardView, Move};

/// Radius used by the phase 1 brains (Python `_RADIUS`).
pub const DEFAULT_RADIUS: usize = 2;

/// Empty cells within Chebyshev distance `radius` of any stone, row-major.
///
/// On an empty board, the centre cell `(size / 2, size / 2)` alone.
///
/// # Examples
///
/// ```
/// use gomoku_core::{BoardView, Move};
/// use gomoku_brain::candidates::radius;
///
/// let board = Board::new(15).unwrap();
/// assert_eq!(radius(&board, 2), vec![Move::new(7, 7)]);
/// ```
#[must_use]
pub fn radius(board: &(impl BoardView + ?Sized), radius: usize) -> Vec<Move> {
    let size = board.size();
    let occupied = board.occupied();
    if occupied.is_empty() {
        let centre = to_u8(size / 2);
        return vec![Move::new(centre, centre)];
    }
    let mut near = vec![false; size * size];
    for stone in &occupied {
        let (row, col) = (usize::from(stone.row), usize::from(stone.col));
        for r in row.saturating_sub(radius)..=row.saturating_add(radius).min(size - 1) {
            for c in col.saturating_sub(radius)..=col.saturating_add(radius).min(size - 1) {
                near[r * size + c] = true;
            }
        }
    }
    let cells = board.cells();
    let mut moves = Vec::new();
    for r in 0..size {
        for c in 0..size {
            if near[r * size + c] && cells[r * size + c] == gomoku_core::Stone::Empty {
                moves.push(Move::new(to_u8(r), to_u8(c)));
            }
        }
    }
    moves
}

/// Board coordinates are below `MAX_BOARD_SIZE` (25).
fn to_u8(value: usize) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gomoku_core::{Board, Stone};

    #[test]
    fn huge_radius_covers_the_board() {
        let board = Board::new(5)
            .unwrap()
            .place_stone(Move::new(2, 2), Stone::Black)
            .unwrap();
        assert_eq!(radius(&board, usize::MAX).len(), 24);
    }
}

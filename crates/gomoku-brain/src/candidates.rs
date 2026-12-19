//! Candidate moves: the `radius` move generator.
//!
//! Port of `gomoku_brain/candidates.py`.

use gomoku_core::{BoardView, MAX_BOARD_SIZE, Move, Stone};

/// Cells of the largest legal board.
const MAX_CELLS: usize = MAX_BOARD_SIZE * MAX_BOARD_SIZE;

/// Radius used by the phase 1 brains (Python `_RADIUS`).
pub const DEFAULT_RADIUS: usize = 2;

/// Empty cells within Chebyshev distance `radius` of any stone, row-major.
///
/// On an empty board, the centre cell `(size / 2, size / 2)` alone.
///
/// # Examples
///
/// ```
/// use gomoku_core::{Board, Move};
/// use gomoku_brain::candidates::radius;
///
/// let board = Board::new(15).unwrap();
/// assert_eq!(radius(&board, 2), vec![Move::new(7, 7)]);
/// ```
#[must_use]
pub fn radius(board: &(impl BoardView + ?Sized), radius: usize) -> Vec<Move> {
    let size = board.size();
    let cells = board.cells();
    // The near-mask lives on the stack for every legal board size; a
    // larger board view (not built by `Board`) falls back to the heap.
    let mut stack = [false; MAX_CELLS];
    let mut heap = Vec::new();
    let near: &mut [bool] = if size * size <= MAX_CELLS {
        &mut stack[..size * size]
    } else {
        heap.resize(size * size, false);
        &mut heap
    };
    let mut any_stone = false;
    for (index, _) in cells
        .iter()
        .enumerate()
        .filter(|&(_, &stone)| stone != Stone::Empty)
    {
        any_stone = true;
        let (row, col) = (index / size, index % size);
        let cols = col.saturating_sub(radius)..=col.saturating_add(radius).min(size - 1);
        for r in row.saturating_sub(radius)..=row.saturating_add(radius).min(size - 1) {
            near[r * size + cols.start()..=r * size + cols.end()].fill(true);
        }
    }
    if !any_stone {
        let centre = to_u8(size / 2);
        return vec![Move::new(centre, centre)];
    }
    near.iter()
        .zip(cells)
        .enumerate()
        .filter(|&(_, (&near, &stone))| near && stone == Stone::Empty)
        .map(|(index, _)| Move::new(to_u8(index / size), to_u8(index % size)))
        .collect()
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

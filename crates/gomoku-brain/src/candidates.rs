//! Candidate moves: the `radius` move generator.
//!
//! Port of `gomoku_brain/candidates.py`.

use gomoku_core::{BoardView, MAX_BOARD_SIZE, Move, Stone};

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
///
/// # Panics
///
/// When `board` is wider than 25 cells, which breaks the [`BoardView`]
/// contract.
#[must_use]
pub fn radius(board: &(impl BoardView + ?Sized), radius: usize) -> Vec<Move> {
    if board.stone_count() == 0 {
        let centre = to_u8(board.size() / 2);
        return vec![Move::new(centre, centre)];
    }
    near_cells(board, radius).collect()
}

/// The cells of [`radius`] one by one, without collecting them; none on an
/// empty board.
///
/// The cells are those of `board` at the time of the call: the iterator
/// does not borrow it, so the board may change while it runs.
pub(crate) fn near_cells(board: &(impl BoardView + ?Sized), radius: usize) -> NearCells {
    let size = board.size();
    assert!(size <= MAX_BOARD_SIZE, "boards are at most 25 cells wide");
    let mut stones = [0_u32; MAX_BOARD_SIZE];
    for (row, cells) in stones.iter_mut().zip(board.cells().chunks_exact(size)) {
        for (col, &stone) in cells.iter().enumerate() {
            *row |= u32::from(stone != Stone::Empty) << col;
        }
    }
    let radius = radius.min(size - 1);
    // Stones spread sideways, then over the rows above and below.
    // A loop, not `stones.map`: the compiler does not always inline that,
    // and then every scan executes more instructions (#73).
    let mut wide = stones;
    for row in &mut wide[..size] {
        *row = (1..=radius).fold(*row, |near, d| near | *row << d | *row >> d);
    }
    let on_board = (1 << size) - 1;
    let mut rows = [0; MAX_BOARD_SIZE];
    for (r, row) in rows[..size].iter_mut().enumerate() {
        let near = &wide[r.saturating_sub(radius)..=(r + radius).min(size - 1)];
        *row = near.iter().fold(0, |all, w| all | w) & on_board & !stones[r];
    }
    NearCells { rows, row: 0 }
}

/// Iterator over the cells of [`near_cells`], row-major.
#[derive(Debug, Clone)]
pub(crate) struct NearCells {
    /// The cells left in each row: bit `c` is column `c`.
    rows: [u32; MAX_BOARD_SIZE],
    /// The first row that may have cells left.
    row: usize,
}

impl Iterator for NearCells {
    type Item = Move;

    fn next(&mut self) -> Option<Move> {
        loop {
            let cells = self.rows.get_mut(self.row)?;
            if *cells != 0 {
                let col = cells.trailing_zeros() as usize;
                *cells &= *cells - 1;
                return Some(Move::new(to_u8(self.row), to_u8(col)));
            }
            self.row += 1;
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.rows.iter().map(|row| row.count_ones() as usize).sum();
        (left, Some(left))
    }
}

/// Board coordinates are below `MAX_BOARD_SIZE` (25).
fn to_u8(value: usize) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::SplitMix64;
    use gomoku_core::{Board, Stone};

    #[test]
    fn huge_radius_covers_the_board() {
        let board = Board::new(5)
            .unwrap()
            .place_stone(Move::new(2, 2), Stone::Black)
            .unwrap();
        assert_eq!(radius(&board, usize::MAX).len(), 24);
    }

    /// Against the definition, on random boards of every size.
    #[test]
    fn radius_equals_its_definition() {
        let mut rng = SplitMix64::new(58);
        for size in 5..=25 {
            for density in [1, 10, 50, 97] {
                let mut board = Board::new(size).unwrap();
                for i in 0..size * size {
                    if rng.below(100) < density {
                        let mv = Move::new(to_u8(i / size), to_u8(i % size));
                        board = board.place_stone(mv, Stone::White).unwrap();
                    }
                }
                if board.stone_count() == 0 {
                    continue;
                }
                let stones = board.occupied();
                for r in [0, 1, 2, 3, size, usize::MAX] {
                    let expected: Vec<Move> = (0..size * size)
                        .map(|i| Move::new(to_u8(i / size), to_u8(i % size)))
                        .filter(|&mv| board.is_valid_move(mv))
                        .filter(|mv| {
                            stones.iter().any(|s| {
                                let apart = s.row.abs_diff(mv.row).max(s.col.abs_diff(mv.col));
                                usize::from(apart) <= r
                            })
                        })
                        .collect();
                    assert_eq!(radius(&board, r), expected, "size {size}, radius {r}");
                    assert_eq!(near_cells(&board, r).size_hint().0, expected.len());
                }
            }
        }
    }
}

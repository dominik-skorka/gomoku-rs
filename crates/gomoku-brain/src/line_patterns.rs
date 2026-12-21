//! Line patterns: which cells complete five, which stop a three.
//!
//! Port of Python's JIT kernels `_five_cells_through`, `_three_defences`
//! and `_straight_three_defences` (`gomoku_brain/evaluate_jit.py` at
//! `57bead3`; `line_patterns.py` is their pure-Python fallback). Each
//! function looks at one line through a cell as if `stone` were placed
//! there; the cell itself is not read.

use gomoku_core::{BoardView, Stone};

/// A cell `(row, col)`.
pub type Cell = (usize, usize);

/// At most `N` cells, kept on the stack: the result of the line-pattern
/// functions, which find 0-3 cells each and run in the innermost loops of
/// the threat searches.
///
/// It derefs to `&[Cell]`, so `len`, `is_empty`, indexing, slice patterns
/// and iteration work as on a slice.
///
/// # Examples
///
/// ```
/// use gomoku_brain::line_patterns::five_cells_through;
/// use gomoku_core::{Board, Move, Stone};
///
/// let mut board = Board::new(15).unwrap();
/// for col in 3..6 {
///     board = board.place_stone(Move::new(7, col), Stone::Black).unwrap();
/// }
/// let (run, cells) = five_cells_through(&board, (7, 6), (0, 1), Stone::Black, true);
/// assert_eq!(run, 4);
/// assert_eq!(cells[..], [(7, 7), (7, 2)]);
/// ```
#[derive(Clone, Copy)]
pub struct Cells<const N: usize> {
    cells: [Cell; N],
    len: usize,
}

impl<const N: usize> Cells<N> {
    /// No cells.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cells: [(0, 0); N],
            len: 0,
        }
    }

    /// Appends `cell`; a list already holding `N` cells is left unchanged
    /// (the line-pattern functions never write more than `N`).
    fn push(&mut self, cell: Cell) {
        debug_assert!(self.len < N, "at most {N} cells");
        if let Some(slot) = self.cells.get_mut(self.len) {
            *slot = cell;
            self.len += 1;
        }
    }
}

impl<const N: usize> Default for Cells<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> std::ops::Deref for Cells<N> {
    type Target = [Cell];

    fn deref(&self) -> &[Cell] {
        &self.cells[..self.len]
    }
}

impl<const N: usize> std::fmt::Debug for Cells<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<const N: usize> PartialEq for Cells<N> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<const N: usize> Eq for Cells<N> {}

impl<const N: usize> PartialEq<[Cell]> for Cells<N> {
    fn eq(&self, other: &[Cell]) -> bool {
        **self == *other
    }
}

impl<const N: usize, const M: usize> PartialEq<[Cell; M]> for Cells<N> {
    fn eq(&self, other: &[Cell; M]) -> bool {
        **self == other[..]
    }
}

impl<'a, const N: usize> IntoIterator for &'a Cells<N> {
    type Item = &'a Cell;
    type IntoIter = std::slice::Iter<'a, Cell>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<const N: usize> IntoIterator for Cells<N> {
    type Item = Cell;
    type IntoIter = std::iter::Take<std::array::IntoIter<Cell, N>>;

    fn into_iter(self) -> Self::IntoIter {
        self.cells.into_iter().take(self.len)
    }
}

impl<const N: usize> FromIterator<Cell> for Cells<N> {
    /// The first `N` cells of `iter`; the rest are dropped.
    fn from_iter<I: IntoIterator<Item = Cell>>(iter: I) -> Self {
        let mut cells = Self::new();
        for cell in iter.into_iter().take(N) {
            cells.push(cell);
        }
        cells
    }
}

/// The stone at `(row, col)`, or `None` off the board.
pub(crate) fn stone_at(board: &(impl BoardView + ?Sized), row: isize, col: isize) -> Option<Stone> {
    let (row, col) = (usize::try_from(row).ok()?, usize::try_from(col).ok()?);
    board.get(row, col)
}

/// `cell` as signed coordinates, or `None` when it is off the board.
fn signed_cell(board: &(impl BoardView + ?Sized), (row, col): Cell) -> Option<(isize, isize)> {
    board.get(row, col)?;
    Some((isize::try_from(row).ok()?, isize::try_from(col).ok()?))
}

/// Whether `(dr, dc)` is a line step: each part -1, 0 or 1, not both 0.
fn is_step((dr, dc): (isize, isize)) -> bool {
    (-1..=1).contains(&dr) && (-1..=1).contains(&dc) && (dr, dc) != (0, 0)
}

/// The cell `(row, col)` if it is on the board.
fn on_board(board: &(impl BoardView + ?Sized), row: isize, col: isize) -> Option<Cell> {
    stone_at(board, row, col)?;
    Some((usize::try_from(row).ok()?, usize::try_from(col).ok()?))
}

/// `(run, cells)`: the unbroken run of `stone` through `(row, col)` (the
/// cell counted as `stone`), and the empty cells (0-2) that would then
/// complete five or more on this line, the end in the `dir` direction
/// first.
///
/// Only the first cell past each end of the run can complete five, when the
/// run, that cell and the `stone` run beyond it add up to five; that catches
/// the split fours `XXX_X` and `XX_XX`. With `split = false` the stones
/// beyond are not counted. A run of five or more has no cells. A cell off
/// the board, or a `dir` that is not a unit step (each part -1, 0 or 1,
/// not both 0), gives `(1, [])`.
#[must_use]
pub fn five_cells_through(
    board: &(impl BoardView + ?Sized),
    (row, col): Cell,
    (dr, dc): (isize, isize),
    stone: Stone,
    split: bool,
) -> (usize, Cells<2>) {
    let size = board.size();
    if row >= size || col >= size || !is_step((dr, dc)) {
        return (1, Cells::new());
    }
    let rays = [
        Ray::new(board, (row, col), (dr, dc)),
        Ray::new(board, (row, col), (-dr, -dc)),
    ];
    let reach = rays
        .each_ref()
        .map(|ray| ray.run_after(0, stone, usize::MAX));
    let run = 1 + reach[0] + reach[1];
    if run >= 5 {
        return (run, Cells::new());
    }
    let need = 4 - run;
    let mut cells = Cells::new();
    for (ray, reach) in rays.iter().zip(reach) {
        let end = reach + 1;
        if ray.at(end) == Some(Stone::Empty)
            && (need == 0 || split && ray.run_after(end, stone, need) == need)
        {
            cells.push(ray.cell(end));
        }
    }
    (run, cells)
}

/// The cells from `start` to the edge of the board in one direction,
/// numbered by their distance from `start`. It reads the cell slice by
/// index, with the edge worked out once instead of at every step.
struct Ray<'b> {
    cells: &'b [Stone],
    start: Cell,
    dir: (isize, isize),
    /// Index of `start` in `cells`, and the index step along `dir`.
    index: usize,
    stride: isize,
    /// Distance of the last cell on the board.
    room: usize,
}

impl<'b> Ray<'b> {
    /// `start` is on the board and `dir` is a unit step.
    fn new(board: &'b (impl BoardView + ?Sized), start: Cell, dir: (isize, isize)) -> Self {
        let size = board.size();
        let room = |at: usize, step: isize| match step {
            0 => usize::MAX,
            1 => size - 1 - at,
            _ => at,
        };
        Self {
            cells: board.cells(),
            start,
            dir,
            index: start.0 * size + start.1,
            stride: dir.0 * size.cast_signed() + dir.1,
            room: room(start.0, dir.0).min(room(start.1, dir.1)),
        }
    }

    /// The stone `distance` steps from the start, or `None` off the board.
    fn at(&self, distance: usize) -> Option<Stone> {
        if distance > self.room {
            return None;
        }
        let offset = self.stride * distance.cast_signed();
        self.cells
            .get(self.index.wrapping_add_signed(offset))
            .copied()
    }

    /// How many cells right after `distance` hold `stone` without a break,
    /// counting to `cap` at most.
    fn run_after(&self, distance: usize, stone: Stone, cap: usize) -> usize {
        let mut run = 0;
        while run < cap && self.at(distance + run + 1) == Some(stone) {
            run += 1;
        }
        run
    }

    /// The cell `distance` steps from the start, which is on the board.
    fn cell(&self, distance: usize) -> Cell {
        let along = |at: usize, step: isize| at.wrapping_add_signed(step * distance.cast_signed());
        (
            along(self.start.0, self.dir.0),
            along(self.start.1, self.dir.1),
        )
    }
}

/// The cells (0-3) that stop every live four `stone` at `(row, col)` could
/// become on this line; empty when the move makes no three.
///
/// A three is a move after which one more stone makes a live four
/// (`_XXXX_`): a window of four cells through the move holds three of
/// `stone` and one empty cell, and the cells on both sides of the window are
/// empty. That covers `_XXX_`, `_XX_X_` and `_X_XX_`, not `O_XXX_O`. The
/// cells common to every such window (its empty cell and flanks) are
/// returned, or all of them when no cell is common, in line order from
/// offset -4 to +4, at most three. A cell off the board, or a `dir` that is
/// not a unit step, gives none.
#[must_use]
pub fn three_defences(
    board: &(impl BoardView + ?Sized),
    (row, col): Cell,
    (dr, dc): (isize, isize),
    stone: Stone,
) -> Cells<3> {
    let Some((row, col)) = signed_cell(board, (row, col)).filter(|_| is_step((dr, dc))) else {
        return Cells::new();
    };
    let at = |off: isize| stone_at(board, row + off * dr, col + off * dc);
    // Bit i: offset i - 4 from (row, col).
    let mut inter: u16 = u16::MAX;
    let mut union: u16 = 0;
    for k in -3..=0 {
        let mut ours = 0;
        let mut empty_off = None;
        let mut ok = true;
        for off in k..k + 4 {
            if off == 0 {
                ours += 1;
                continue;
            }
            match at(off) {
                Some(s) if s == stone => ours += 1,
                Some(Stone::Empty) if empty_off.is_none() => empty_off = Some(off),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        let Some(empty_off) = empty_off else { continue };
        if !ok || ours != 3 {
            continue;
        }
        if at(k - 1) != Some(Stone::Empty) || at(k + 4) != Some(Stone::Empty) {
            continue;
        }
        // Offsets are -4..=4, so the shift is 0..=8.
        let bit = |off: isize| 1u16 << (off + 4).unsigned_abs();
        let mask = bit(empty_off) | bit(k - 1) | bit(k + 4);
        inter &= mask;
        union |= mask;
    }
    if union == 0 {
        return Cells::new();
    }
    let bits = if inter == 0 { union } else { inter };
    (0..9)
        .filter(|i| bits >> i & 1 == 1)
        .filter_map(|i| on_board(board, row + (i - 4) * dr, col + (i - 4) * dc))
        .take(3)
        .collect()
}

/// [`three_defences`] for a straight three only: the move completes an
/// unbroken run of exactly three (Python's `_straight_three_defences`).
#[must_use]
pub fn straight_three_defences(
    board: &(impl BoardView + ?Sized),
    cell: Cell,
    dir: (isize, isize),
    stone: Stone,
) -> Cells<3> {
    let Some((row, col)) = signed_cell(board, cell).filter(|_| is_step(dir)) else {
        return Cells::new();
    };
    let (dr, dc) = dir;
    let mut run = 1;
    for sign in [1, -1] {
        let (mut r, mut c) = (row + sign * dr, col + sign * dc);
        while stone_at(board, r, c) == Some(stone) {
            run += 1;
            r += sign * dr;
            c += sign * dc;
        }
    }
    if run == 3 {
        three_defences(board, cell, dir, stone)
    } else {
        Cells::new()
    }
}

#[cfg(test)]
mod tests {
    use gomoku_core::{Board, Move};

    use super::*;

    /// A 15x15 board with `row` 7 set from a pattern: `X` Black, `O` White,
    /// `_` empty, starting at column `start`.
    fn row7(start: u8, pattern: &str) -> Board {
        let mut board = Board::new(15).unwrap();
        for (i, ch) in pattern.chars().enumerate() {
            let col = start + u8::try_from(i).unwrap();
            let stone = match ch {
                'X' => Stone::Black,
                'O' => Stone::White,
                _ => continue,
            };
            board = board.place_stone(Move::new(7, col), stone).unwrap();
        }
        board
    }

    const H: (isize, isize) = (0, 1);

    /// [`five_cells_through`] with the cells as a `Vec`, for comparisons.
    fn five(
        board: &Board,
        cell: Cell,
        dir: (isize, isize),
        stone: Stone,
        split: bool,
    ) -> (usize, Vec<Cell>) {
        let (run, cells) = five_cells_through(board, cell, dir, stone, split);
        (run, cells.to_vec())
    }

    #[test]
    fn straight_four_completes_at_both_open_ends() {
        // _XXX[.]_ : placing at col 6 makes XXXX in cols 3-6.
        let b = row7(3, "XXX");
        assert_eq!(
            five(&b, (7, 6), H, Stone::Black, true),
            (4, vec![(7, 7), (7, 2)])
        );
    }

    #[test]
    fn split_fours_are_found_only_with_split() {
        // XX[.]_X: XX in cols 3-4, place col 5, gap col 6, X col 7.
        let b = row7(3, "XX__X");
        assert_eq!(five(&b, (7, 5), H, Stone::Black, true), (3, vec![(7, 6)]));
        assert_eq!(five(&b, (7, 5), H, Stone::Black, false), (3, vec![]));
        // X[.]_XX: X in col 3, place col 4, gap col 5, XX in cols 6-7.
        let b = row7(3, "X__XX");
        assert_eq!(five(&b, (7, 4), H, Stone::Black, true), (2, vec![(7, 5)]));
        assert_eq!(five(&b, (7, 4), H, Stone::Black, false), (2, vec![]));
        // XX[.]_XX: run 3, gap then XX (an overline once filled).
        let b = row7(3, "XX__XX");
        assert_eq!(five(&b, (7, 5), H, Stone::Black, true), (3, vec![(7, 6)]));
        assert_eq!(five(&b, (7, 5), H, Stone::Black, false), (3, vec![]));
    }

    #[test]
    fn off_board_cells_give_empty_results() {
        let b = row7(3, "XXX");
        for cell in [(15, 0), (0, 15), (usize::MAX, 0), (0, usize::MAX)] {
            assert_eq!(five(&b, cell, H, Stone::Black, true), (1, vec![]));
            assert_eq!(three_defences(&b, cell, H, Stone::Black), []);
            assert_eq!(straight_three_defences(&b, cell, H, Stone::Black), []);
        }
    }

    #[test]
    fn directions_other_than_unit_steps_give_empty_results() {
        let b = row7(3, "XXX");
        for dir in [(0, 0), (2, 0), (0, -2), (isize::MAX, 0), (isize::MIN, 1)] {
            assert_eq!(five(&b, (7, 4), dir, Stone::Black, true), (1, vec![]));
            assert_eq!(three_defences(&b, (7, 6), dir, Stone::Black), []);
            assert_eq!(straight_three_defences(&b, (7, 4), dir, Stone::Black), []);
        }
        // The reversed horizontal step is still a line step.
        assert_eq!(
            five(&b, (7, 6), (0, -1), Stone::Black, true),
            (4, vec![(7, 2), (7, 7)])
        );
    }

    #[test]
    fn five_or_overline_has_no_cells_and_blocked_ends_none() {
        let b = row7(3, "XXXX_XX");
        assert_eq!(five(&b, (7, 7), H, Stone::Black, true), (7, vec![]));
        let b = row7(2, "OXXX_O");
        assert_eq!(five(&b, (7, 6), H, Stone::Black, true), (4, vec![]));
    }

    #[test]
    fn edge_limits_completion() {
        // XXX at cols 0-2, place col 3: only col 4 can complete.
        let b = row7(0, "XXX");
        assert_eq!(five(&b, (7, 3), H, Stone::Black, true), (4, vec![(7, 4)]));
    }

    #[test]
    fn live_three_defences_are_both_ends_and_more() {
        // __XX[.]__ : straight three in cols 4-6 with room on both sides.
        let b = row7(4, "XX");
        let d = three_defences(&b, (7, 6), H, Stone::Black);
        assert_eq!(d, [(7, 3), (7, 7)]);
        assert_eq!(straight_three_defences(&b, (7, 6), H, Stone::Black), d);
    }

    #[test]
    fn blocked_three_is_no_three() {
        // O_XX[.]_O : no live four can follow.
        let b = row7(2, "O_XX__O");
        assert_eq!(three_defences(&b, (7, 6), H, Stone::Black), []);
    }

    #[test]
    fn split_three_defences_are_gap_and_ends() {
        // _XX_[.]_ : cols 3-4 XX, gap 5, place 6 -> _XX_X_.
        let b = row7(3, "XX");
        assert_eq!(
            three_defences(&b, (7, 6), H, Stone::Black),
            [(7, 2), (7, 5), (7, 7)]
        );
        // Not straight: run through col 6 is 1.
        assert_eq!(straight_three_defences(&b, (7, 6), H, Stone::Black), []);
    }

    #[test]
    fn cells_keep_at_most_n_in_order() {
        let mut cells = Cells::<2>::new();
        assert!(cells.is_empty());
        cells.push((1, 2));
        cells.push((3, 4));
        assert_eq!(cells, [(1, 2), (3, 4)]);
        assert_eq!(cells.into_iter().collect::<Vec<_>>(), [(1, 2), (3, 4)]);
        assert_eq!((&cells).into_iter().count(), 2);
        assert_eq!(format!("{cells:?}"), "[(1, 2), (3, 4)]");
        let taken: Cells<2> = [(0, 0), (0, 1), (0, 2)].into_iter().collect();
        assert_eq!(taken, [(0, 0), (0, 1)]);
        assert_eq!(Cells::<3>::default(), Cells::<3>::new());
        assert_ne!(Cells::<2>::from_iter([(5, 5)]), taken);
    }
}

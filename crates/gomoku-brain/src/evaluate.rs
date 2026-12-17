//! The `pattern` evaluation.
//!
//! Port of `_evaluate_board_python` in `gomoku_brain/evaluate.py` with the
//! weights of `gomoku_brain/pattern_weights.py`. Python accumulates the
//! same integer terms in a float; integers give identical comparisons.

use gomoku_core::{BoardView, DIRECTIONS, Move, Stone};

use crate::line_patterns::{five_cells_through, three_defences};

/// Score of a run of five or more neighbours, never tuned.
const FIVE: i64 = 100_000;

/// Bound of a static evaluation, below the searches' win score.
pub const EVAL_CLAMP: i64 = 99_000;

/// Weights of the pattern evaluation; [`Default`] gives Python's built-in ones.
///
/// `live_*` runs have both ends open, `dead_*` one end. A run is counted
/// by the neighbours of a stone in one direction, so a lone stone scores 0.
///
/// Python requires every weight in `0..100_000`; here any value is
/// accepted and the evaluation uses saturating arithmetic, so extreme
/// weights clamp instead of overflowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternWeights {
    /// Four neighbours, both ends open.
    pub live_four: i64,
    /// Four neighbours, one end open.
    pub dead_four: i64,
    /// Three neighbours, both ends open.
    pub live_three: i64,
    /// Three neighbours, one end open.
    pub dead_three: i64,
    /// Two neighbours, both ends open.
    pub live_two: i64,
    /// Two neighbours, one end open.
    pub dead_two: i64,
    /// One neighbour, both ends open.
    pub live_one: i64,
    /// One neighbour, one end open.
    pub dead_one: i64,
    /// Smallest run score that counts as a threat line for forks.
    pub fork_threshold: i64,
    /// Per extra threat line converging on an empty cell.
    pub fork_bonus: i64,
    /// Per open three (exactly three in a row, both ends empty).
    pub open_three_bonus: i64,
}

impl Default for PatternWeights {
    fn default() -> Self {
        Self {
            live_four: 10_000,
            dead_four: 1_000,
            live_three: 1_000,
            dead_three: 100,
            live_two: 100,
            dead_two: 10,
            live_one: 10,
            dead_one: 1,
            fork_threshold: 100,
            fork_bonus: 3_000,
            open_three_bonus: 1_500,
        }
    }
}

impl PatternWeights {
    /// The weights of the `pattern_open3` evaluator: open-three bonus 3 000.
    #[must_use]
    pub fn open_three() -> Self {
        Self {
            open_three_bonus: 3_000,
            ..Self::default()
        }
    }

    /// Score of `count` neighbours with `open_ends` empty ends (Python's
    /// `_PATTERN_SCORES` / JIT table: five or more neighbours score
    /// [`FIVE`] only for exactly five; no open end scores 0 below five).
    fn pattern(&self, count: usize, open_ends: usize) -> i64 {
        match (count, open_ends) {
            (5, _) => FIVE,
            (4, 2) => self.live_four,
            (4, 1) => self.dead_four,
            (3, 2) => self.live_three,
            (3, 1) => self.dead_three,
            (2, 2) => self.live_two,
            (2, 1) => self.dead_two,
            (1, 2) => self.live_one,
            (1, 1) => self.dead_one,
            _ => 0,
        }
    }
}

/// Evaluation of `board` from `stone`'s point of view; higher is better.
///
/// Sum of the run scores of `stone`'s stones minus the opponent's, plus
/// the fork and open-three bonuses of each side, clamped to
/// `±`[`EVAL_CLAMP`]. As in Python, the opponent of anything but Black is
/// Black.
///
/// # Examples
///
/// ```
/// use gomoku_core::{Board, Stone};
/// use gomoku_brain::evaluate::{evaluate, PatternWeights};
///
/// let board = Board::new(15).unwrap();
/// assert_eq!(evaluate(&board, Stone::Black, &PatternWeights::default()), 0);
/// ```
#[must_use]
pub fn evaluate(board: &(impl BoardView + ?Sized), stone: Stone, weights: &PatternWeights) -> i64 {
    let grid = Grid::new(board);
    let me = stone.code();
    let opponent = if stone == Stone::Black {
        Stone::White.code()
    } else {
        Stone::Black.code()
    };
    let mut score: i64 = 0;
    for &at in &grid.occupied {
        let cell = grid.cells[at];
        for step in grid.steps {
            if cell == me {
                score = score.saturating_add(grid.run_score(at, step, me, weights));
            } else {
                score = score.saturating_sub(grid.run_score(at, step, opponent, weights));
            }
        }
    }
    let mut seen = vec![false; grid.cells.len()];
    score = score.saturating_add(grid.fork_score(me, weights, &mut seen));
    seen.fill(false);
    score = score.saturating_sub(grid.fork_score(opponent, weights, &mut seen));
    score = score.saturating_add(grid.open_three_score(me, weights));
    score = score.saturating_sub(grid.open_three_score(opponent, weights));
    score.clamp(-EVAL_CLAMP, EVAL_CLAMP)
}

/// The empty cells where two or more threat lines of `stone` meet (Python's
/// `evaluate.find_fork_cells`, JIT `find_fork_cells_grid`, with the
/// built-in weights).
///
/// A line through a cell counts when the run of `stone` it extends scores
/// at least the fork threshold (a live two or better). With `split`, a line
/// also counts when `stone` there makes a three or a four, split ones
/// included (`XX_X`, `XXX_X`), which runs alone miss.
///
/// The cells tried are the empty cells within distance 2 of a stone,
/// walking the stones in row-major order and each one's neighbourhood row
/// by row; cells are returned in that walk order. Python walks a
/// `SearchState`'s stones in the order they were placed, so after moves
/// made on a state its order can differ (decision 2026-12-17, #28).
///
/// # Examples
///
/// ```
/// use gomoku_brain::evaluate::find_fork_cells;
/// use gomoku_core::{Board, Move, Stone};
///
/// // Two live twos meet at (7, 7): along row 7 and along column 7.
/// let board = [(7, 5), (7, 6), (5, 7), (6, 7)].into_iter().fold(
///     Board::new(15).unwrap(),
///     |b, (r, c)| b.place_stone(Move::new(r, c), Stone::Black).unwrap(),
/// );
/// assert!(find_fork_cells(&board, Stone::Black, false).contains(&Move::new(7, 7)));
/// assert!(find_fork_cells(&board, Stone::White, false).is_empty());
/// ```
#[must_use]
pub fn find_fork_cells(board: &(impl BoardView + ?Sized), stone: Stone, split: bool) -> Vec<Move> {
    let grid = Grid::new(board);
    let weights = PatternWeights::default();
    let code = stone.code();
    let mut seen = vec![false; grid.cells.len()];
    let mut forks = Vec::new();
    grid.fork_walk(&mut seen, |p| {
        let lines = if split {
            let at = grid.cell(p);
            grid.steps
                .iter()
                .zip(DIRECTIONS)
                .filter(|&(&step, dir)| {
                    grid.run_score(p, step, code, &weights) >= weights.fork_threshold
                        || !three_defences(board, at, dir, stone).is_empty()
                        || !five_cells_through(board, at, dir, stone, true).1.is_empty()
                })
                .count()
        } else {
            usize::try_from(grid.threat_lines(p, code, &weights)).unwrap_or(0)
        };
        if lines >= 2 {
            let (r, c) = grid.cell(p);
            forks.push(Move::new(to_u8(r), to_u8(c)));
        }
    });
    forks
}

/// Board coordinates fit in `u8` (boards are at most 25 cells wide).
fn to_u8(value: usize) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// Cell code of the ring around the board: stops every scan.
const BORDER: u8 = u8::MAX;

/// The board with a one-cell border ring, as stone codes, for line scans.
struct Grid {
    /// Row length including the border.
    width: usize,
    /// Board side.
    size: usize,
    cells: Vec<u8>,
    /// Indices of the stones, row-major.
    occupied: Vec<usize>,
    /// Index offsets of [`DIRECTIONS`] (forward; backward is the negation).
    steps: [isize; 4],
}

impl Grid {
    fn new(board: &(impl BoardView + ?Sized)) -> Self {
        let size = board.size();
        let stones = board.cells();
        let width = size + 2;
        let mut cells = vec![BORDER; width * width];
        let mut occupied = Vec::new();
        for r in 0..size {
            for c in 0..size {
                let code = stones[r * size + c].code();
                let at = (r + 1) * width + c + 1;
                cells[at] = code;
                if code != Stone::Empty.code() {
                    occupied.push(at);
                }
            }
        }
        let w = isize::try_from(width).unwrap_or(0);
        let steps = DIRECTIONS.map(|(dr, dc)| dr * w + dc);
        Self {
            width,
            size,
            cells,
            occupied,
            steps,
        }
    }

    fn offset(at: usize, step: isize) -> usize {
        at.wrapping_add_signed(step)
    }

    /// `(neighbours, open ends)` of `stone` through `at` along `step`, not
    /// counting the cell itself (Python `_score_direction`'s walk).
    fn run(&self, at: usize, step: isize, stone: u8) -> (usize, usize) {
        let mut count = 0;
        let mut open_ends = 0;
        for dir in [step, -step] {
            let mut p = Self::offset(at, dir);
            while self.cells[p] == stone {
                count += 1;
                p = Self::offset(p, dir);
            }
            if self.cells[p] == Stone::Empty.code() {
                open_ends += 1;
            }
        }
        (count, open_ends)
    }

    fn run_score(&self, at: usize, step: isize, stone: u8, weights: &PatternWeights) -> i64 {
        let (count, open_ends) = self.run(at, step, stone);
        weights.pattern(count, open_ends)
    }

    /// Calls `visit` on each empty cell within distance 2 of a stone, once,
    /// in the order of Python's fork walk: stones row-major, then their
    /// neighbourhood row by row. `seen` must be all `false` and as long as
    /// `cells`.
    fn fork_walk(&self, seen: &mut [bool], mut visit: impl FnMut(usize)) {
        for &at in &self.occupied {
            let (row, col) = (at / self.width - 1, at % self.width - 1);
            for r in row.saturating_sub(2)..=(row + 2).min(self.size - 1) {
                for c in col.saturating_sub(2)..=(col + 2).min(self.size - 1) {
                    let p = (r + 1) * self.width + c + 1;
                    if std::mem::replace(&mut seen[p], true) || self.cells[p] != Stone::Empty.code()
                    {
                        continue;
                    }
                    visit(p);
                }
            }
        }
    }

    /// Lines through `p` whose existing run of `stone` scores at least the
    /// fork threshold (Python `_threat_lines_at`).
    fn threat_lines(&self, p: usize, stone: u8, weights: &PatternWeights) -> i64 {
        self.steps
            .iter()
            .map(|&step| {
                i64::from(self.run_score(p, step, stone, weights) >= weights.fork_threshold)
            })
            .sum()
    }

    /// The board cell of grid index `p`.
    fn cell(&self, p: usize) -> (usize, usize) {
        (p / self.width - 1, p % self.width - 1)
    }

    /// Fork bonus of `stone`: empty cells within 2 of a stone where two
    /// or more existing runs score at least the fork threshold (Python
    /// `_fork_score` with `_threat_lines_at`).
    fn fork_score(&self, stone: u8, weights: &PatternWeights, seen: &mut [bool]) -> i64 {
        let mut bonus: i64 = 0;
        self.fork_walk(seen, |p| {
            let lines = self.threat_lines(p, stone, weights);
            if lines >= 2 {
                bonus = weights
                    .fork_bonus
                    .saturating_mul(lines - 1)
                    .saturating_add(bonus);
            }
        });
        bonus
    }

    /// Open-three bonus of `stone`: runs of exactly three with both ends
    /// empty, each counted once from its first stone (Python `_open_three_score`).
    fn open_three_score(&self, stone: u8, weights: &PatternWeights) -> i64 {
        let mut bonus: i64 = 0;
        for &at in &self.occupied {
            if self.cells[at] != stone {
                continue;
            }
            for step in self.steps {
                let before = self.cells[Self::offset(at, -step)];
                if before == stone {
                    continue;
                }
                let mut count = 0;
                let mut p = at;
                while self.cells[p] == stone {
                    count += 1;
                    p = Self::offset(p, step);
                }
                if count == 3
                    && self.cells[p] == Stone::Empty.code()
                    && before == Stone::Empty.code()
                {
                    bonus = bonus.saturating_add(weights.open_three_bonus);
                }
            }
        }
        bonus
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gomoku_core::{Board, Move};

    #[test]
    fn extreme_weights_saturate_instead_of_overflowing() {
        let mut board = Board::new(9).unwrap();
        for (i, (r, c)) in [(4, 3), (0, 0), (4, 4), (0, 8), (4, 5)]
            .into_iter()
            .enumerate()
        {
            let stone = if i % 2 == 0 {
                Stone::Black
            } else {
                Stone::White
            };
            board = board.place_stone(Move::new(r, c), stone).unwrap();
        }
        let extreme = PatternWeights {
            fork_bonus: i64::MAX,
            open_three_bonus: i64::MAX,
            live_two: i64::MAX,
            ..PatternWeights::default()
        };
        assert_eq!(evaluate(&board, Stone::Black, &extreme), EVAL_CLAMP);
        assert_eq!(evaluate(&board, Stone::White, &extreme), -EVAL_CLAMP);
    }

    fn black(cells: &[(u8, u8)]) -> Board {
        cells.iter().fold(Board::new(15).unwrap(), |b, &(r, c)| {
            b.place_stone(Move::new(r, c), Stone::Black).unwrap()
        })
    }

    #[test]
    fn split_fork_lines_see_split_threes() {
        // XX_(.) on row 7 and on column 7: no run reaches (7, 7), but a
        // stone there makes a split three on both lines.
        let board = black(&[(7, 4), (7, 5), (4, 7), (5, 7)]);
        assert!(!find_fork_cells(&board, Stone::Black, false).contains(&Move::new(7, 7)));
        assert!(find_fork_cells(&board, Stone::Black, true).contains(&Move::new(7, 7)));
    }

    #[test]
    fn split_fork_lines_see_split_fours() {
        // XXX_(.) on row 7 (a split four through the gap) and a live two
        // on column 8: only the split rule sees the row.
        let board = black(&[(7, 4), (7, 5), (7, 6), (5, 8), (6, 8)]);
        assert!(!find_fork_cells(&board, Stone::Black, false).contains(&Move::new(7, 8)));
        assert!(find_fork_cells(&board, Stone::Black, true).contains(&Move::new(7, 8)));
    }

    #[test]
    fn fork_cells_follow_the_walk_order_and_skip_stones() {
        let board = black(&[(7, 5), (7, 6), (5, 7), (6, 7)]);
        let forks = find_fork_cells(&board, Stone::Black, false);
        assert!(forks.iter().all(|&m| board.at(m) == Some(Stone::Empty)));
        let mut unique = forks.clone();
        unique.dedup();
        assert_eq!(unique, forks);
        assert_eq!(
            find_fork_cells(&Board::new(15).unwrap(), Stone::Black, true),
            Vec::new()
        );
    }
}

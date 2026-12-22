//! The fives, fours and threes of a position, kept up to date move by move.
//!
//! What a stone on an empty cell makes on one line depends only on the four
//! cells on each side of it: a five, a four with its completion cells and a
//! three with its defences reach no farther. Seen from one side, each of
//! those eight cells is empty, its own, or blocked (an opponent's stone or
//! the edge of the board), so a line through a cell has 3^8 = 6,561 cases.
//!
//! [`PatternMap`] keeps the case number of every cell, line and side. A move
//! changes the number of at most 32 cells, by a constant each; taking it
//! back subtracts the same constant. What a case means is read from a table
//! filled once by [`five_cells_through`], [`three_defences`] and
//! [`straight_three_defences`], which stay the only definition of the
//! patterns. Rust only (ADR 0007, #67, #73): Python scans the board at every
//! node of its searches, with the same results.

use std::sync::LazyLock;

use gomoku_core::{Board, BoardView, DIRECTIONS, Move, Stone};

use crate::line_patterns::{five_cells_through, straight_three_defences, three_defences};
use crate::threat_detect::{LineFour, collect_fours, collect_threes, scan_cells, to_move};

/// The neighbours of a cell on a line, by offset; the position is the digit
/// of the case number.
const OFFSETS: [isize; 8] = [-4, -3, -2, -1, 1, 2, 3, 4];

/// The weight of each digit, in the order of [`OFFSETS`].
const WEIGHTS: [u16; 8] = [1, 3, 9, 27, 81, 243, 729, 2_187];

/// The number of cases.
const CASES: u16 = 6_561;

/// Digits: 0 is an empty cell.
const OWN: u16 = 1;
const BLOCKED: u16 = 2;

/// What a stone on a cell makes on one line. Pairs are without and with
/// split patterns; cells are offsets from the stone.
#[derive(Debug, Clone, Copy)]
struct Case {
    five: bool,
    fours: [Four; 2],
    /// The defences of a three: bit `i` is offset `i - 4`.
    threes: [u16; 2],
}

#[derive(Debug, Clone, Copy)]
enum Four {
    None,
    /// One cell completes five.
    Blockable(isize),
    /// Five already, or two cells complete it.
    Open,
}

static TABLE: LazyLock<Vec<Case>> = LazyLock::new(|| (0..CASES).map(Case::new).collect());

impl Case {
    /// Reads the case off a 9x9 board with the line in the middle row, the
    /// stone in its centre and white stones for the blocked cells.
    fn new(number: u16) -> Self {
        const CENTRE: (usize, usize) = (4, 4);
        let mut board = Board::new(9).expect("9 is a valid size");
        for (offset, weight) in OFFSETS.into_iter().zip(WEIGHTS) {
            let stone = match number / weight % 3 {
                OWN => Stone::Black,
                BLOCKED => Stone::White,
                _ => continue,
            };
            let cell = to_move((CENTRE.0, CENTRE.1.wrapping_add_signed(offset)));
            board = board
                .place_stone(cell, stone)
                .expect("the cells of the line are distinct");
        }
        let offset = |col: usize| col.cast_signed() - CENTRE.1.cast_signed();
        let four = |split| {
            let (run, cells) = five_cells_through(&board, CENTRE, (0, 1), Stone::Black, split);
            match cells[..] {
                [] if run < 5 => Four::None,
                [(_, col)] => Four::Blockable(offset(col)),
                _ => Four::Open,
            }
        };
        let three = |defences: &[(usize, usize)]| {
            defences
                .iter()
                .fold(0, |bits, &(_, col)| bits | 1_u16 << col)
        };
        Self {
            five: five_cells_through(&board, CENTRE, (0, 1), Stone::Black, false).0 >= 5,
            fours: [four(false), four(true)],
            threes: [
                three(&straight_three_defences(
                    &board,
                    CENTRE,
                    (0, 1),
                    Stone::Black,
                )),
                three(&three_defences(&board, CENTRE, (0, 1), Stone::Black)),
            ],
        }
    }
}

/// The cell `offset` steps from `mv` along `dir`, if it is on a board of
/// `size`.
fn step(size: usize, mv: Move, offset: isize, dir: (isize, isize)) -> Option<(usize, usize)> {
    let row = usize::from(mv.row).checked_add_signed(offset * dir.0)?;
    let col = usize::from(mv.col).checked_add_signed(offset * dir.1)?;
    (row < size && col < size).then_some((row, col))
}

/// The line (index into [`DIRECTIONS`]) and digit under which `from` sees
/// `other`, if they are at most four cells apart on a line.
fn digit_between(from: Move, other: Move) -> Option<(usize, usize)> {
    let row = isize::from(other.row) - isize::from(from.row);
    let col = isize::from(other.col) - isize::from(from.col);
    DIRECTIONS.iter().enumerate().find_map(|(line, &(dr, dc))| {
        // The steps are 0 or +-1, and the row step is never negative.
        let offset = if dr == 0 { col * dc } else { row * dr };
        let digit = OFFSETS.iter().position(|&o| o == offset)?;
        (row == offset * dr && col == offset * dc).then_some((line, digit))
    })
}

fn side(stone: Stone) -> usize {
    usize::from(stone == Stone::White)
}

/// The case numbers of one position; see the [module](self) documentation.
///
/// The map does not hold the stones: the queries take the board it belongs
/// to, and the caller plays every move on both. The default is the map of
/// no board, a placeholder for one that is lent out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PatternMap {
    size: usize,
    /// By cell (row-major), side ([`side`]) and line ([`DIRECTIONS`]).
    numbers: Vec<[[u16; 4]; 2]>,
}

impl PatternMap {
    /// The map of `board`.
    pub(crate) fn new(board: &(impl BoardView + ?Sized)) -> Self {
        let size = board.size();
        let mut numbers = vec![[[0; 4]; 2]; size * size];
        for (index, cell) in numbers.iter_mut().enumerate() {
            let at = to_move((index / size, index % size));
            for (line, &dir) in DIRECTIONS.iter().enumerate() {
                for (offset, weight) in OFFSETS.into_iter().zip(WEIGHTS) {
                    if step(size, at, offset, dir).is_none() {
                        cell[0][line] += BLOCKED * weight;
                        cell[1][line] += BLOCKED * weight;
                    }
                }
            }
        }
        let mut map = Self { size, numbers };
        for (index, &stone) in board.cells().iter().enumerate() {
            if stone != Stone::Empty {
                map.play(to_move((index / size, index % size)), stone);
            }
        }
        map
    }

    /// Adds `stone` on the empty `mv`.
    pub(crate) fn play(&mut self, mv: Move, stone: Stone) {
        self.change(mv, stone, |number, change| number + change);
    }

    /// Takes back `stone` on `mv`.
    pub(crate) fn undo(&mut self, mv: Move, stone: Stone) {
        self.change(mv, stone, |number, change| number - change);
    }

    fn change(&mut self, mv: Move, stone: Stone, apply: impl Fn(u16, u16) -> u16) {
        let (own, other) = (side(stone), 1 - side(stone));
        for (line, &dir) in DIRECTIONS.iter().enumerate() {
            for (offset, weight) in OFFSETS.into_iter().zip(WEIGHTS) {
                // The cell that sees `mv` at `offset`.
                if let Some((row, col)) = step(self.size, mv, -offset, dir) {
                    let cell = &mut self.numbers[row * self.size + col];
                    cell[own][line] = apply(cell[own][line], OWN * weight);
                    cell[other][line] = apply(cell[other][line], BLOCKED * weight);
                }
            }
        }
    }

    /// The case numbers of `stone` on `mv`, by line.
    fn numbers(&self, mv: Move, stone: Stone) -> [u16; 4] {
        self.numbers[usize::from(mv.row) * self.size + usize::from(mv.col)][side(stone)]
    }

    /// [`find_winning_move`](crate::threat_detect::find_winning_move).
    pub(crate) fn winning_move(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
    ) -> Option<Move> {
        let table = &**TABLE;
        scan_cells(board).find(|&mv| {
            self.numbers(mv, stone)
                .iter()
                .any(|&number| table[usize::from(number)].five)
        })
    }

    /// [`find_four_threats`](crate::threat_detect::find_four_threats).
    pub(crate) fn four_threats(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Option<Move>)> {
        let table = &**TABLE;
        collect_fours(scan_cells(board), |mv, line| {
            let number = self.numbers(mv, stone)[line];
            match table[usize::from(number)].fours[usize::from(split)] {
                Four::None => LineFour::None,
                Four::Blockable(offset) => {
                    LineFour::Blockable(self.on_line(mv, offset, DIRECTIONS[line]))
                }
                Four::Open => LineFour::Open,
            }
        })
    }

    /// [`has_any_four_threat`](crate::threat_detect::has_any_four_threat).
    pub(crate) fn has_any_four_threat(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> bool {
        let table = &**TABLE;
        scan_cells(board).any(|mv| {
            self.numbers(mv, stone).iter().any(|&number| {
                !matches!(
                    table[usize::from(number)].fours[usize::from(split)],
                    Four::None
                )
            })
        })
    }

    /// [`find_three_threats`](crate::threat_detect::find_three_threats).
    pub(crate) fn three_threats(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Vec<Move>)> {
        let table = &**TABLE;
        collect_threes(scan_cells(board), |mv, line| {
            let number = self.numbers(mv, stone)[line];
            let defences = table[usize::from(number)].threes[usize::from(split)];
            (defences != 0).then(|| {
                (-4..=4)
                    .filter(move |offset| defences >> (offset + 4) & 1 == 1)
                    .map(move |offset| self.on_line(mv, offset, DIRECTIONS[line]))
            })
        })
    }

    /// [`unblockable_four_defences`](crate::pns::unblockable_four_defences)
    /// without playing the replies: a defender's stone changes one digit of
    /// the threats that see it.
    pub(crate) fn unblockable_four_defences(
        &self,
        board: &(impl BoardView + ?Sized),
        attacker: Stone,
        split: bool,
    ) -> Vec<Move> {
        let threats: Vec<(Move, [u16; 4])> = scan_cells(board)
            .map(|mv| (mv, self.numbers(mv, attacker)))
            .filter(|(_, numbers)| is_unblockable(*numbers, split))
            .collect();
        if threats.is_empty() {
            return Vec::new();
        }
        scan_cells(board)
            .filter(|&mv| {
                threats.iter().all(|&(threat, mut numbers)| {
                    if threat == mv {
                        return true;
                    }
                    // A threat that does not see the reply stays.
                    digit_between(threat, mv).is_some_and(|(line, digit)| {
                        numbers[line] += BLOCKED * WEIGHTS[digit];
                        !is_unblockable(numbers, split)
                    })
                })
            })
            .collect()
    }

    /// The cell a table entry names: it is empty, so it is on the board.
    fn on_line(&self, mv: Move, offset: isize, dir: (isize, isize)) -> Move {
        to_move(step(self.size, mv, offset, dir).expect("the edge is blocked in the case number"))
    }
}

/// Whether a stone with these case numbers makes an unblockable four: an
/// open one, or fours on two lines.
fn is_unblockable(numbers: [u16; 4], split: bool) -> bool {
    let table = &**TABLE;
    let mut fours = 0;
    for number in numbers {
        fours += match table[usize::from(number)].fours[usize::from(split)] {
            Four::None => 0,
            Four::Blockable(_) => 1,
            Four::Open => 2,
        };
    }
    fours >= 2
}

#[cfg(test)]
mod tests {
    use gomoku_core::SearchBoard;

    use super::*;
    use crate::pns::unblockable_four_defences;
    use crate::rng::SplitMix64;
    use crate::search_state::SearchState;
    use crate::threat_detect::{
        find_four_threats, find_three_threats, find_winning_move, has_any_four_threat,
    };

    /// Compares every query with the full scan of `state`; returns how many
    /// queries had an answer, by kind.
    fn check(map: &PatternMap, state: &mut SearchState, context: &str) -> [usize; 4] {
        assert_eq!(*map, PatternMap::new(state), "{context}");
        let mut found = [0; 4];
        for stone in [Stone::Black, Stone::White] {
            let win = find_winning_move(state, stone);
            assert_eq!(map.winning_move(state, stone), win, "{context} {stone:?}");
            found[0] += usize::from(win.is_some());
            for split in [false, true] {
                let context = format!("{context} {stone:?} split {split}: {:?}", state.cells());
                let fours = find_four_threats(state, stone, split);
                assert_eq!(map.four_threats(state, stone, split), fours, "{context}");
                assert_eq!(
                    map.has_any_four_threat(state, stone, split),
                    has_any_four_threat(state, stone, split),
                    "{context}"
                );
                let threes = find_three_threats(state, stone, split);
                assert_eq!(map.three_threats(state, stone, split), threes, "{context}");
                let defences = unblockable_four_defences(state, stone, split);
                assert_eq!(
                    map.unblockable_four_defences(state, stone, split),
                    defences,
                    "{context}"
                );
                found[1] += usize::from(!fours.is_empty());
                found[2] += usize::from(!threes.is_empty());
                found[3] += usize::from(!defences.is_empty());
            }
        }
        found
    }

    /// Random moves and take-backs on every board size: the map equals the
    /// full scans after each one, and the starting map once all are taken
    /// back.
    #[test]
    fn queries_equal_the_full_scans_after_random_moves_and_take_backs() {
        let mut rng = SplitMix64::new(67);
        let mut found = [0; 4];
        for size in 5..=25 {
            for game in 0..6 {
                // The moves stay in a square, so that patterns form on large
                // boards too; the square touches every edge in turn.
                let span = size.min(9);
                let corner = [0, size - span, (size - span) / 2][game % 3];
                let mut state =
                    SearchState::from_board(&Board::new(size).expect("valid size"), Stone::Black);
                let mut map = PatternMap::new(&state);
                let start = map.clone();
                for turn in 0..90 {
                    if rng.below(4) == 0 {
                        if let Some((mv, stone)) = state.unmake() {
                            map.undo(mv, stone);
                        }
                    } else {
                        let cell = (corner + rng.below(span), corner + rng.below(span));
                        let stone = [Stone::Black, Stone::White][rng.below(2)];
                        if state.make(to_move(cell), stone).is_ok() {
                            map.play(to_move(cell), stone);
                        }
                    }
                    let context = format!("size {size}, game {game}, turn {turn}");
                    let counts = check(&map, &mut state, &context);
                    for (sum, count) in found.iter_mut().zip(counts) {
                        *sum += count;
                    }
                }
                while let Some((mv, stone)) = state.unmake() {
                    map.undo(mv, stone);
                }
                assert_eq!(map, start);
            }
        }
        assert!(found.iter().all(|&n| n > 1_000), "{found:?}");
    }
}

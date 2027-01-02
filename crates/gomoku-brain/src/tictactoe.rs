//! The `tictactoe` brain (Rust only): three in a row on 3x3, at three levels.
//!
//! The game is small enough to be searched to its end for every move, so the
//! brain shares nothing with the searches for five in a row.

use gomoku_core::{Board, GameConfig, Move, Player, Stone};

use crate::decision_path::Decide;
use crate::error::BrainError;
use crate::rng::SplitMix64;

/// The side of the board, and the length of a winning line.
const SIDE: usize = 3;
/// Every cell, one bit each, row by row.
const FULL: u16 = 0b111_111_111;
const LINES: [u16; 8] = [
    0b000_000_111,
    0b000_111_000,
    0b111_000_000,
    0b001_001_001,
    0b010_010_010,
    0b100_100_100,
    0b100_010_001,
    0b001_010_100,
];

/// How well the `tictactoe` brain plays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TicTacToeStrength {
    /// A random empty cell.
    Easy,
    /// Wins if it can, else stops the opponent's win, else a random cell.
    Medium,
    /// Searches the whole game: it never loses.
    #[default]
    Hard,
}

impl TicTacToeStrength {
    /// The strength called `name` in the settings.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Easy, Self::Medium, Self::Hard]
            .into_iter()
            .find(|strength| strength.name() == name)
    }

    /// Its name in the settings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::Medium => "medium",
            Self::Hard => "hard",
        }
    }
}

/// Settings of the `tictactoe` brain.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TicTacToeSettings {
    /// How well it plays.
    pub strength: TicTacToeStrength,
}

/// Plays tic-tac-toe. Among equally good moves it chooses at random.
///
/// # Examples
///
/// ```
/// use gomoku_brain::{TicTacToeBrain, TicTacToeSettings};
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(3)?
///     .place_stone(Move::new(0, 0), Stone::Black)?
///     .place_stone(Move::new(1, 1), Stone::White)?
///     .place_stone(Move::new(0, 1), Stone::Black)?;
/// let mut brain = TicTacToeBrain::new(TicTacToeSettings::default());
/// assert_eq!(brain.choose(&board, Stone::White)?, Move::new(0, 2));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct TicTacToeBrain {
    strength: TicTacToeStrength,
    rng: SplitMix64,
}

impl TicTacToeBrain {
    /// A brain seeded from the operating system's randomness.
    #[must_use]
    pub fn new(settings: TicTacToeSettings) -> Self {
        Self {
            strength: settings.strength,
            rng: SplitMix64::from_entropy(),
        }
    }

    /// A brain whose choices are fixed by `seed`.
    #[must_use]
    pub fn with_seed(settings: TicTacToeSettings, seed: u64) -> Self {
        Self {
            strength: settings.strength,
            rng: SplitMix64::new(seed),
        }
    }

    /// Whether `config` is tic-tac-toe.
    #[must_use]
    pub fn plays(config: GameConfig) -> bool {
        config.board_size() == SIDE && config.win_length() == SIDE
    }

    /// The move for `stone` on `board`, whoever's turn the stones on it suggest.
    ///
    /// # Errors
    ///
    /// - [`BrainError::WrongBoard`] when the board is not 3x3.
    /// - [`BrainError::NoMove`] when it is full or `stone` is empty.
    pub fn choose(&mut self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        if board.size() != SIDE {
            return Err(BrainError::WrongBoard {
                brain: "tictactoe",
                size: board.size(),
            });
        }
        let opponent = stone.opponent().ok_or(BrainError::NoMove)?;
        let (own, other) = (cells_of(board, stone), cells_of(board, opponent));
        let free = FULL & !(own | other);
        if free == 0 {
            return Err(BrainError::NoMove);
        }
        let good = match self.strength {
            TicTacToeStrength::Easy => free,
            TicTacToeStrength::Medium => [winning_cells(own, free), winning_cells(other, free)]
                .into_iter()
                .find(|&cells| cells != 0)
                .unwrap_or(free),
            TicTacToeStrength::Hard => {
                let best = best_cells(own, other);
                // In a lost game every move may be as bad: still stop one of the lines.
                match best & winning_cells(other, free) {
                    0 => best,
                    blocks => blocks,
                }
            }
        };
        let cells: Vec<u8> = (0..9).filter(|cell| good & (1 << cell) != 0).collect();
        let cell = cells[self.rng.below(cells.len())];
        Ok(Move::new(cell / 3, cell % 3))
    }
}

/// The cells with `stone`, as bits.
fn cells_of(board: &Board, stone: Stone) -> u16 {
    (0..9)
        .filter(|cell| board.at(Move::new(cell / 3, cell % 3)) == Some(stone))
        .fold(0, |bits, cell| bits | 1 << cell)
}

fn has_line(stones: u16) -> bool {
    LINES.iter().any(|&line| stones & line == line)
}

/// The cells of `free` that complete a line of `stones`.
fn winning_cells(stones: u16, free: u16) -> u16 {
    each(free)
        .filter(|&cell| has_line(stones | cell))
        .fold(0, |cells, cell| cells | cell)
}

/// Each set bit of `cells` by itself.
fn each(cells: u16) -> impl Iterator<Item = u16> {
    (0..9)
        .map(|cell| 1 << cell)
        .filter(move |bit| cells & bit != 0)
}

/// The moves with the best result for the side with `own`.
fn best_cells(own: u16, other: u16) -> u16 {
    let (mut best, mut cells) = (i8::MIN, 0);
    for cell in each(FULL & !(own | other)) {
        let value = -value(other, own | cell);
        if value > best {
            (best, cells) = (value, 0);
        }
        if value == best {
            cells |= cell;
        }
    }
    cells
}

/// The result with best play for the side to move, which has `own`, after a
/// move of the side with `other`: 0 for a draw, above 0 for a win, below for
/// a loss. A game decided earlier, with more cells left, counts more, so that
/// the brain wins at once and puts off a loss.
fn value(own: u16, other: u16) -> i8 {
    let free = FULL & !(own | other);
    if has_line(other) {
        return each(free).fold(-1, |value, _| value - 1);
    }
    each(free)
        .map(|cell| -value(other, own | cell))
        .max()
        .unwrap_or(0)
}

impl Player for TicTacToeBrain {
    fn name(&self) -> &'static str {
        "tictactoe"
    }

    /// # Panics
    ///
    /// When the board is not 3x3 or full, or `stone` is empty:
    /// [`BrainSpec::plays`](crate::BrainSpec::plays) tells the games it is for.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("tictactoe called outside its contract: {err}"),
        }
    }
}

/// No decision paths: [`Decide::decide`] reports `None`.
impl Decide for TicTacToeBrain {}

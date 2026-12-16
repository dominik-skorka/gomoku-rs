//! Full-width searches: minimax and negamax.
//!
//! Ports of `gomoku_brain/minimax.py` and `gomoku_brain/negamax.py`. No
//! pruning. A move that makes five or more (win length 5, whatever the
//! game's setting, as in Python) scores `±(100_000 + depth)` at once;
//! leaves are scored by the evaluator; ties keep the first candidate.

use gomoku_core::{Board, Move, Player, Stone, check_winner};

use crate::error::BrainError;
use crate::strategies::{Evaluator, MoveGenerator};

/// Win score before the remaining depth is added.
const WIN: i64 = 100_000;

/// Python's searches check wins with `check_winner`'s default length.
const SEARCH_WIN_LENGTH: usize = 5;

/// Smallest and largest search depth Python accepts.
pub const DEPTH_RANGE: std::ops::RangeInclusive<u8> = 1..=10;

/// Settings shared by minimax and negamax (Python `MinimaxBrainSettings`,
/// `NegamaxBrainSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchSettings {
    depth: u8,
    /// Leaf evaluation, default `pattern`.
    pub evaluator: Evaluator,
    /// Candidate moves, default `radius`.
    pub move_generator: MoveGenerator,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            depth: 3,
            evaluator: Evaluator::default(),
            move_generator: MoveGenerator::default(),
        }
    }
}

impl SearchSettings {
    /// Settings with `depth` plies and the default strategies.
    ///
    /// # Errors
    ///
    /// [`BrainError::InvalidSetting`] when `depth` is outside 1-10.
    pub fn with_depth(depth: u8) -> Result<Self, BrainError> {
        Self::new(depth, Evaluator::default(), MoveGenerator::default())
    }

    /// Settings with every field given.
    ///
    /// # Errors
    ///
    /// [`BrainError::InvalidSetting`] when `depth` is outside 1-10.
    pub fn new(
        depth: u8,
        evaluator: Evaluator,
        move_generator: MoveGenerator,
    ) -> Result<Self, BrainError> {
        if !DEPTH_RANGE.contains(&depth) {
            return Err(BrainError::InvalidSetting {
                field: "depth".to_owned(),
                reason: format!(
                    "must be {}-{}, got {depth}",
                    DEPTH_RANGE.start(),
                    DEPTH_RANGE.end()
                ),
            });
        }
        Ok(Self {
            depth,
            evaluator,
            move_generator,
        })
    }

    /// Search depth in plies (1-10).
    #[must_use]
    pub fn depth(&self) -> u8 {
        self.depth
    }
}

/// The searched position after `mv`, and whether `mv` won.
fn play(board: &Board, mv: Move, stone: Stone) -> (Board, Option<Stone>) {
    // Candidates are empty cells and `stone` is a player, so this holds.
    let next = board
        .place_stone(mv, stone)
        .unwrap_or_else(|_| board.clone());
    let winner = check_winner(&next, mv, SEARCH_WIN_LENGTH).and_then(|r| r.winner);
    (next, winner)
}

fn check_side(board: &Board, stone: Stone) -> Result<Stone, BrainError> {
    let opponent = stone.opponent().ok_or(BrainError::NoMove)?;
    if board.is_full() {
        return Err(BrainError::NoMove);
    }
    Ok(opponent)
}

/// Classic minimax from the root side's point of view.
#[derive(Debug, Clone, Default)]
pub struct MinimaxBrain {
    settings: SearchSettings,
}

impl MinimaxBrain {
    /// A minimax brain with `settings`.
    #[must_use]
    pub fn new(settings: SearchSettings) -> Self {
        Self { settings }
    }

    /// The brain's settings.
    #[must_use]
    pub fn settings(&self) -> &SearchSettings {
        &self.settings
    }

    /// The move minimax chooses for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        check_side(board, stone)?;
        self.minimax(board, self.settings.depth, stone, stone)
            .1
            .ok_or(BrainError::NoMove)
    }

    fn minimax(
        &self,
        board: &Board,
        depth: u8,
        current: Stone,
        root: Stone,
    ) -> (i64, Option<Move>) {
        let candidates = self.settings.move_generator.candidates(board);
        if candidates.is_empty() {
            return (0, None);
        }
        let maximizing = current == root;
        let mut best_score = if maximizing { i64::MIN } else { i64::MAX };
        let mut best_move = None;
        let next_side = current.opponent().unwrap_or(Stone::Empty);
        for mv in candidates {
            let (next, winner) = play(board, mv, current);
            if let Some(winner) = winner {
                let score = WIN + i64::from(depth);
                return (if winner == root { score } else { -score }, Some(mv));
            }
            let score = if depth <= 1 {
                self.settings.evaluator.evaluate(&next, root)
            } else {
                self.minimax(&next, depth - 1, next_side, root).0
            };
            let better = if maximizing {
                score > best_score
            } else {
                score < best_score
            };
            if better {
                best_score = score;
                best_move = Some(mv);
            }
        }
        (best_score, best_move)
    }
}

impl Player for MinimaxBrain {
    fn name(&self) -> &'static str {
        "minimax"
    }

    /// # Panics
    ///
    /// When the board is full or `stone` is empty: [`Player::get_move`]
    /// is only called with a free cell and a side to move.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("minimax called outside its contract: {err}"),
        }
    }
}

/// Negamax: minimax with the score negated at each ply.
#[derive(Debug, Clone, Default)]
pub struct NegamaxBrain {
    settings: SearchSettings,
}

impl NegamaxBrain {
    /// A negamax brain with `settings`.
    #[must_use]
    pub fn new(settings: SearchSettings) -> Self {
        Self { settings }
    }

    /// The brain's settings.
    #[must_use]
    pub fn settings(&self) -> &SearchSettings {
        &self.settings
    }

    /// The move negamax chooses for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        check_side(board, stone)?;
        self.negamax(board, self.settings.depth, stone)
            .1
            .ok_or(BrainError::NoMove)
    }

    fn negamax(&self, board: &Board, depth: u8, stone: Stone) -> (i64, Option<Move>) {
        let candidates = self.settings.move_generator.candidates(board);
        if candidates.is_empty() {
            return (0, None);
        }
        let mut best_score = i64::MIN;
        let mut best_move = None;
        let opponent = stone.opponent().unwrap_or(Stone::Empty);
        for mv in candidates {
            let (next, winner) = play(board, mv, stone);
            if let Some(winner) = winner {
                let score = WIN + i64::from(depth);
                return (if winner == stone { score } else { -score }, Some(mv));
            }
            let score = if depth <= 1 {
                self.settings.evaluator.evaluate(&next, stone)
            } else {
                -self.negamax(&next, depth - 1, opponent).0
            };
            if score > best_score {
                best_score = score;
                best_move = Some(mv);
            }
        }
        (best_score, best_move)
    }
}

impl Player for NegamaxBrain {
    fn name(&self) -> &'static str {
        "negamax"
    }

    /// # Panics
    ///
    /// When the board is full or `stone` is empty: [`Player::get_move`]
    /// is only called with a free cell and a side to move.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("negamax called outside its contract: {err}"),
        }
    }
}

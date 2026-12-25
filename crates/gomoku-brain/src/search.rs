//! What the search brains share: settings, depth limits, the move step and
//! the result of one search.
//!
//! The brains themselves are in [`crate::minimax`], [`crate::negamax`] and
//! [`crate::alphabeta_basic`], one file per brain as in Python. They depend
//! only on the
//! [`Evaluator`](crate::Evaluator) and [`MoveGenerator`](crate::MoveGenerator)
//! traits, as generic parameters (ADR 0005); [`SearchSettings`] selects the
//! phase 1 strategies by Python's names, and [`TimedSearchSettings`] adds the
//! time limit that `alphabeta_basic` does not have.

use gomoku_core::{Board, Move, Stone, check_winner};

use crate::decision_path::DecisionPath;
use crate::error::BrainError;
use crate::strategies::{EvaluatorName, MoveGeneratorName};

/// Win score before the remaining depth is added.
pub(crate) const WIN: i64 = 100_000;

/// Python's searches check wins with `check_winner`'s default length.
pub(crate) const SEARCH_WIN_LENGTH: usize = 5;

/// Smallest and largest search depth Python accepts.
pub const DEPTH_RANGE: std::ops::RangeInclusive<i64> = 1..=10;

/// Settings shared by minimax, negamax and `alphabeta_basic`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchSettings {
    pub(crate) depth: u8,
    /// Leaf evaluation, default `pattern`.
    pub evaluator: EvaluatorName,
    /// Candidate moves, default `radius`.
    pub move_generator: MoveGeneratorName,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            depth: 3,
            evaluator: EvaluatorName::default(),
            move_generator: MoveGeneratorName::default(),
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
        Self::new(
            depth,
            EvaluatorName::default(),
            MoveGeneratorName::default(),
        )
    }

    /// Settings with every field given.
    ///
    /// # Errors
    ///
    /// [`BrainError::InvalidSetting`] when `depth` is outside 1-10.
    pub fn new(
        depth: u8,
        evaluator: EvaluatorName,
        move_generator: MoveGeneratorName,
    ) -> Result<Self, BrainError> {
        check_depth(depth)?;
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

/// Settings of minimax and negamax (Python `MinimaxBrainSettings`,
/// `NegamaxBrainSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TimedSearchSettings {
    /// What `alphabeta_basic` has too.
    pub search: SearchSettings,
    /// Time limit of a move in seconds, default 0: no limit. With one the
    /// brain searches depth 1, 2, 3 and so on up to its depth and plays the
    /// move of the last depth it finished in time.
    pub time_limit_s: f64,
}

/// Without a time limit.
impl From<SearchSettings> for TimedSearchSettings {
    fn from(search: SearchSettings) -> Self {
        Self {
            search,
            time_limit_s: 0.0,
        }
    }
}

/// The result of one search: the chosen move, its score and the work done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOutcome {
    /// The chosen move.
    pub best_move: Move,
    /// Its score for the side to move: an evaluation, or `±(100_000 + d)`
    /// for a forced win or loss found with `d` plies of depth left.
    pub score: i64,
    /// Positions searched: one per candidate move played, the root excluded.
    pub nodes: u64,
    /// The stage that chose the move (`alphabeta` only; `None` for the
    /// other searches).
    pub path: Option<DecisionPath>,
}

pub(crate) fn check_depth(depth: u8) -> Result<(), BrainError> {
    if DEPTH_RANGE.contains(&depth.into()) {
        Ok(())
    } else {
        Err(BrainError::InvalidSetting {
            field: "depth".to_owned(),
            reason: format!(
                "must be {}-{}, got {depth}",
                DEPTH_RANGE.start(),
                DEPTH_RANGE.end()
            ),
        })
    }
}

/// The searched position after `mv`, and whether `mv` won.
pub(crate) fn play(board: &Board, mv: Move, stone: Stone) -> (Board, Option<Stone>) {
    let next = board
        .place_stone(mv, stone)
        .expect("candidates are empty cells and the searching side is a player");
    let winner = check_winner(&next, mv, SEARCH_WIN_LENGTH).and_then(|r| r.winner);
    (next, winner)
}

pub(crate) fn check_side(board: &Board, stone: Stone) -> Result<Stone, BrainError> {
    let opponent = stone.opponent().ok_or(BrainError::NoMove)?;
    if board.is_full() {
        return Err(BrainError::NoMove);
    }
    Ok(opponent)
}

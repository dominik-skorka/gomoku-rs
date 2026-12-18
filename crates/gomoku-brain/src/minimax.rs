//! The minimax brain.
//!
//! Port of `gomoku_brain/minimax.py`. No pruning. A move that makes five or
//! more (win length 5, whatever the game's setting, as in Python) scores
//! `±(100_000 + depth)` at once; leaves are scored by the evaluator; ties
//! keep the first candidate.

use gomoku_core::{Board, Move, Player, Stone};

use crate::decision_path::Decide;
use crate::error::BrainError;
use crate::search::{SearchSettings, WIN, check_depth, check_side, play};
use crate::strategies::{Evaluator, MoveGenerator, PatternEvaluator, RadiusGenerator};

/// Classic minimax from the root side's point of view.
///
/// `E` scores the leaves and `G` orders the candidates; the defaults are
/// Python's `pattern` and `radius`.
#[derive(Debug, Clone)]
pub struct MinimaxBrain<E = PatternEvaluator, G = RadiusGenerator> {
    depth: u8,
    evaluator: E,
    generator: G,
}

impl MinimaxBrain {
    /// A minimax brain with the strategies `settings` names.
    #[must_use]
    pub fn new(settings: SearchSettings) -> Self {
        Self {
            depth: settings.depth(),
            evaluator: settings.evaluator.evaluator(),
            generator: settings.move_generator.generator(),
        }
    }
}

impl Default for MinimaxBrain {
    fn default() -> Self {
        Self::new(SearchSettings::default())
    }
}

impl<E: Evaluator, G: MoveGenerator> MinimaxBrain<E, G> {
    /// A minimax brain with any evaluator and move generator.
    ///
    /// # Errors
    ///
    /// [`BrainError::InvalidSetting`] when `depth` is outside 1-10.
    pub fn with_strategies(depth: u8, evaluator: E, generator: G) -> Result<Self, BrainError> {
        check_depth(depth)?;
        Ok(Self {
            depth,
            evaluator,
            generator,
        })
    }

    /// Search depth in plies (1-10).
    #[must_use]
    pub fn depth(&self) -> u8 {
        self.depth
    }

    /// The leaf evaluator.
    #[must_use]
    pub fn evaluator(&self) -> &E {
        &self.evaluator
    }

    /// The move generator.
    #[must_use]
    pub fn generator(&self) -> &G {
        &self.generator
    }

    /// The move minimax chooses for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        check_side(board, stone)?;
        self.minimax(board, self.depth, stone, stone)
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
        let candidates = self.generator.candidates(board, current);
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
                self.evaluator.evaluate(&next, root)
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

impl<E: Evaluator, G: MoveGenerator> Player for MinimaxBrain<E, G> {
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

/// No decision paths: [`Decide::decide`] reports `None`.
impl<E: Evaluator, G: MoveGenerator> Decide for MinimaxBrain<E, G> {}

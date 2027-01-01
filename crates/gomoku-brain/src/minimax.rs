//! The minimax brain.
//!
//! Port of `gomoku_brain/minimax.py`. No pruning. A move that makes five or
//! more (win length 5, whatever the game's setting, as in Python) scores
//! `±(100_000 + depth)` at once; leaves are scored by the evaluator; ties
//! keep the first candidate. With a time limit the last depth finished counts.

use std::sync::atomic::AtomicBool;

use gomoku_core::{Board, Move, Player, Stone};

use crate::decision_path::{Choice, Decide, unless_cancelled};
use crate::error::BrainError;
use crate::search::{TimedSearchSettings, WIN, check_depth, check_side, play};
use crate::search_budget::{Clock, SearchBudget, SearchTimeout, deepen, monotonic_clock};
use crate::strategies::{Evaluator, MoveGenerator, PatternEvaluator, RadiusGenerator};

/// Classic minimax from the root side's point of view.
///
/// `E` scores the leaves and `G` orders the candidates; the defaults are
/// Python's `pattern` and `radius`.
#[derive(Debug, Clone)]
pub struct MinimaxBrain<E = PatternEvaluator, G = RadiusGenerator> {
    depth: u8,
    time_limit_s: f64,
    evaluator: E,
    generator: G,
}

impl MinimaxBrain {
    /// A minimax brain with the strategies `settings` names.
    #[must_use]
    pub fn new(settings: impl Into<TimedSearchSettings>) -> Self {
        let TimedSearchSettings {
            search,
            time_limit_s,
        } = settings.into();
        Self {
            depth: search.depth(),
            time_limit_s,
            evaluator: search.evaluator.evaluator(),
            generator: search.move_generator.generator(),
        }
    }
}

impl Default for MinimaxBrain {
    fn default() -> Self {
        Self::new(TimedSearchSettings::default())
    }
}

impl<E: Evaluator, G: MoveGenerator> MinimaxBrain<E, G> {
    /// A minimax brain with any evaluator and move generator, without a time
    /// limit.
    ///
    /// # Errors
    ///
    /// [`BrainError::InvalidSetting`] when `depth` is outside 1-10.
    pub fn with_strategies(depth: u8, evaluator: E, generator: G) -> Result<Self, BrainError> {
        check_depth(depth)?;
        Ok(Self {
            depth,
            time_limit_s: 0.0,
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
        self.choose_with_clock(board, stone, &monotonic_clock())
    }

    /// [`choose`](Self::choose) with `time_limit_s` kept on `clock`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose_with_clock(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
    ) -> Result<Move, BrainError> {
        self.run(board, stone, clock, None)
    }

    /// [`choose_with_clock`](Self::choose_with_clock);
    /// [`BrainError::Timeout`] when `cancel` ended it before it had a move.
    fn run(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Move, BrainError> {
        check_side(board, stone)?;
        let budget = SearchBudget::start(self.time_limit_s, clock).cancelled_by(cancel);
        deepen(self.depth, budget, |depth, budget| {
            self.minimax(board, depth, stone, stone, budget)
        })
        .map_err(|SearchTimeout| BrainError::Timeout)?
        .1
        .ok_or(BrainError::NoMove)
    }

    fn minimax(
        &self,
        board: &Board,
        depth: u8,
        current: Stone,
        root: Stone,
        budget: SearchBudget<'_>,
    ) -> Result<(i64, Option<Move>), SearchTimeout> {
        budget.checkpoint()?;
        let candidates = self.generator.candidates(board, current);
        if candidates.is_empty() {
            return Ok((0, None));
        }
        let maximizing = current == root;
        let mut best_score = if maximizing { i64::MIN } else { i64::MAX };
        let mut best_move = None;
        let next_side = current.opponent().unwrap_or(Stone::Empty);
        for mv in candidates {
            let (next, winner) = play(board, mv, current);
            if let Some(winner) = winner {
                let score = WIN + i64::from(depth);
                return Ok((if winner == root { score } else { -score }, Some(mv)));
            }
            let score = if depth <= 1 {
                self.evaluator.evaluate(&next, root)
            } else {
                self.minimax(&next, depth - 1, next_side, root, budget)?.0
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
        Ok((best_score, best_move))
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
impl<E: Evaluator, G: MoveGenerator> Decide for MinimaxBrain<E, G> {
    fn decide_unless_cancelled(
        &mut self,
        board: &Board,
        stone: Stone,
        cancel: &AtomicBool,
    ) -> Option<Choice> {
        let clock = monotonic_clock();
        let found = self
            .run(board, stone, &clock, Some(cancel))
            .map(|mv| Choice { mv, path: None });
        unless_cancelled("minimax", cancel, found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The score is not part of what `choose` returns, but it decides between
    /// two wins or losses: the one with more depth left counts more.
    #[test]
    fn a_win_scores_the_depth_that_is_left() {
        let mut board = Board::new(9).unwrap();
        for col in 2..6 {
            board = board.place_stone(Move::new(4, col), Stone::Black).unwrap();
        }
        let brain = MinimaxBrain::default();
        for depth in 1..=3 {
            let score = |root| {
                let (score, _) = brain
                    .minimax(&board, depth, Stone::Black, root, SearchBudget::UNLIMITED)
                    .unwrap();
                score
            };
            let win = 100_000 + i64::from(depth);
            assert_eq!(score(Stone::Black), win);
            assert_eq!(score(Stone::White), -win);
        }
    }
}

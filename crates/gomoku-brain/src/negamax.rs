//! The negamax brain.
//!
//! Port of `gomoku_brain/negamax.py`: minimax with the score negated at each
//! ply, with the same win scores, leaf evaluation, tie-break and time limit.

use std::sync::atomic::AtomicBool;

use gomoku_core::{Board, Move, Player, Stone};

use crate::decision_path::{Choice, Decide, unless_cancelled};
use crate::error::BrainError;
use crate::search::{SearchOutcome, TimedSearchSettings, WIN, check_depth, check_side, play};
use crate::search_budget::{Clock, SearchBudget, SearchTimeout, deepen, monotonic_clock};
use crate::strategies::{Evaluator, MoveGenerator, PatternEvaluator, RadiusGenerator};

/// Negamax: minimax with the score negated at each ply.
///
/// `E` scores the leaves and `G` orders the candidates; the defaults are
/// Python's `pattern` and `radius`.
#[derive(Debug, Clone)]
pub struct NegamaxBrain<E = PatternEvaluator, G = RadiusGenerator> {
    depth: u8,
    time_limit_s: f64,
    evaluator: E,
    generator: G,
}

impl NegamaxBrain {
    /// A negamax brain with the strategies `settings` names.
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

impl Default for NegamaxBrain {
    fn default() -> Self {
        Self::new(TimedSearchSettings::default())
    }
}

impl<E: Evaluator, G: MoveGenerator> NegamaxBrain<E, G> {
    /// A negamax brain with any evaluator and move generator, without a time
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

    /// The move negamax chooses for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        self.search(board, stone).map(|outcome| outcome.best_move)
    }

    /// The move negamax chooses, with its score and the node count.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn search(&self, board: &Board, stone: Stone) -> Result<SearchOutcome, BrainError> {
        self.search_with_clock(board, stone, &monotonic_clock())
    }

    /// [`search`](Self::search) with `time_limit_s` kept on `clock`. The
    /// node count is that of every depth, the unfinished one included.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn search_with_clock(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
    ) -> Result<SearchOutcome, BrainError> {
        self.run(board, stone, clock, None)
    }

    /// [`search_with_clock`](Self::search_with_clock);
    /// [`BrainError::Timeout`] when `cancel` ended it before it had a move.
    fn run(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
        cancel: Option<&AtomicBool>,
    ) -> Result<SearchOutcome, BrainError> {
        check_side(board, stone)?;
        let mut nodes = 0;
        let budget = SearchBudget::start(self.time_limit_s, clock).cancelled_by(cancel);
        let (score, best_move) = deepen(self.depth, budget, |depth, budget| {
            self.negamax(board, depth, stone, &mut nodes, budget)
        })
        .map_err(|SearchTimeout| BrainError::Timeout)?;
        let best_move = best_move.ok_or(BrainError::NoMove)?;
        Ok(SearchOutcome {
            best_move,
            score,
            nodes,
            path: None,
        })
    }

    fn negamax(
        &self,
        board: &Board,
        depth: u8,
        stone: Stone,
        nodes: &mut u64,
        budget: SearchBudget<'_>,
    ) -> Result<(i64, Option<Move>), SearchTimeout> {
        budget.checkpoint()?;
        let candidates = self.generator.candidates(board, stone);
        if candidates.is_empty() {
            return Ok((0, None));
        }
        let mut best_score = i64::MIN;
        let mut best_move = None;
        let opponent = stone.opponent().unwrap_or(Stone::Empty);
        for mv in candidates {
            *nodes += 1;
            let (next, winner) = play(board, mv, stone);
            if let Some(winner) = winner {
                let score = WIN + i64::from(depth);
                return Ok((if winner == stone { score } else { -score }, Some(mv)));
            }
            let score = if depth <= 1 {
                self.evaluator.evaluate(&next, stone)
            } else {
                -self.negamax(&next, depth - 1, opponent, nodes, budget)?.0
            };
            if score > best_score {
                best_score = score;
                best_move = Some(mv);
            }
        }
        Ok((best_score, best_move))
    }
}

impl<E: Evaluator, G: MoveGenerator> Player for NegamaxBrain<E, G> {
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

/// No decision paths: [`Decide::decide`] reports `None`.
impl<E: Evaluator, G: MoveGenerator> Decide for NegamaxBrain<E, G> {
    fn decide_unless_cancelled(
        &mut self,
        board: &Board,
        stone: Stone,
        cancel: &AtomicBool,
    ) -> Option<Choice> {
        let clock = monotonic_clock();
        let found = self
            .run(board, stone, &clock, Some(cancel))
            .map(|outcome| Choice {
                mv: outcome.best_move,
                path: None,
            });
        unless_cancelled("negamax", cancel, found)
    }
}

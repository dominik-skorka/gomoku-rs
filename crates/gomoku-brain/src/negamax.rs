//! The negamax brain.
//!
//! Port of `gomoku_brain/negamax.py`: minimax with the score negated at each
//! ply, with the same win scores, leaf evaluation and tie-break.

use gomoku_core::{Board, Move, Player, Stone};

use crate::decision_path::Decide;
use crate::error::BrainError;
use crate::search::{SearchOutcome, SearchSettings, WIN, check_depth, check_side, play};
use crate::strategies::{Evaluator, MoveGenerator, PatternEvaluator, RadiusGenerator};

/// Negamax: minimax with the score negated at each ply.
///
/// `E` scores the leaves and `G` orders the candidates; the defaults are
/// Python's `pattern` and `radius`.
#[derive(Debug, Clone)]
pub struct NegamaxBrain<E = PatternEvaluator, G = RadiusGenerator> {
    depth: u8,
    evaluator: E,
    generator: G,
}

impl NegamaxBrain {
    /// A negamax brain with the strategies `settings` names.
    #[must_use]
    pub fn new(settings: SearchSettings) -> Self {
        Self {
            depth: settings.depth(),
            evaluator: settings.evaluator.evaluator(),
            generator: settings.move_generator.generator(),
        }
    }
}

impl Default for NegamaxBrain {
    fn default() -> Self {
        Self::new(SearchSettings::default())
    }
}

impl<E: Evaluator, G: MoveGenerator> NegamaxBrain<E, G> {
    /// A negamax brain with any evaluator and move generator.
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
        check_side(board, stone)?;
        let mut nodes = 0;
        let (score, best_move) = self.negamax(board, self.depth, stone, &mut nodes);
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
    ) -> (i64, Option<Move>) {
        let candidates = self.generator.candidates(board, stone);
        if candidates.is_empty() {
            return (0, None);
        }
        let mut best_score = i64::MIN;
        let mut best_move = None;
        let opponent = stone.opponent().unwrap_or(Stone::Empty);
        for mv in candidates {
            *nodes += 1;
            let (next, winner) = play(board, mv, stone);
            if let Some(winner) = winner {
                let score = WIN + i64::from(depth);
                return (if winner == stone { score } else { -score }, Some(mv));
            }
            let score = if depth <= 1 {
                self.evaluator.evaluate(&next, stone)
            } else {
                -self.negamax(&next, depth - 1, opponent, nodes).0
            };
            if score > best_score {
                best_score = score;
                best_move = Some(mv);
            }
        }
        (best_score, best_move)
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
impl<E: Evaluator, G: MoveGenerator> Decide for NegamaxBrain<E, G> {}

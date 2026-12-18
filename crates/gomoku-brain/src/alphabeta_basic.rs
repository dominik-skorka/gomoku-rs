//! The basic alpha-beta brain (`alphabeta_basic`, Rust only).
//!
//! Negamax with an alpha-beta window and nothing else: no iterative
//! deepening, transposition table or move ordering. It has no Python
//! counterpart; Python's `alphabeta` is a later, separate port. With the
//! same settings it chooses the same move with the same score as
//! [`NegamaxBrain`](crate::NegamaxBrain), and so the same move as Python's
//! negamax, while searching fewer positions.
//!
//! # Why the move is the same
//!
//! The search is fail-soft: a call with the window `(alpha, beta)` returns
//! the exact negamax score when it lies inside the window, at most `alpha`
//! when the exact score is at most `alpha`, and at least `beta` when the
//! exact score is at least `beta`. The root searches with the full window,
//! so its score is exact. It raises `alpha` to the best score so far and
//! keeps a move only when its score is strictly higher. A later move whose
//! exact score only ties the best returns at most `alpha`, so ties go to the
//! first candidate, as in negamax.
//!
//! This relies on the [`Evaluator`] contract: leaf scores stay strictly
//! inside the win scores (`|score| <= 99_000`). Negamax stops a node at its
//! first winning move, while alpha-beta may skip that move after a higher
//! leaf score; with an evaluator that breaks the contract the two can
//! choose different moves.

use gomoku_core::{Board, Move, Player, Stone};

use crate::decision_path::Decide;
use crate::error::BrainError;
use crate::search::{SearchOutcome, SearchSettings, WIN, check_depth, check_side, play};
use crate::strategies::{Evaluator, MoveGenerator, PatternEvaluator, RadiusGenerator};

/// Negamax with alpha-beta pruning, in the plainest form.
///
/// `E` scores the leaves and `G` orders the candidates; the defaults are
/// Python's `pattern` and `radius`.
///
/// # Examples
///
/// ```
/// use gomoku_brain::{AlphaBetaBasicBrain, NegamaxBrain, SearchSettings};
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(9)?.place_stone(Move::new(4, 4), Stone::Black)?;
/// let settings = SearchSettings::with_depth(2)?;
/// let pruned = AlphaBetaBasicBrain::new(settings).search(&board, Stone::White)?;
/// let full = NegamaxBrain::new(settings).search(&board, Stone::White)?;
/// assert_eq!((pruned.best_move, pruned.score), (full.best_move, full.score));
/// assert!(pruned.nodes < full.nodes);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct AlphaBetaBasicBrain<E = PatternEvaluator, G = RadiusGenerator> {
    depth: u8,
    evaluator: E,
    generator: G,
}

impl AlphaBetaBasicBrain {
    /// An alpha-beta brain with the strategies `settings` names.
    #[must_use]
    pub fn new(settings: SearchSettings) -> Self {
        Self {
            depth: settings.depth(),
            evaluator: settings.evaluator.evaluator(),
            generator: settings.move_generator.generator(),
        }
    }
}

impl Default for AlphaBetaBasicBrain {
    fn default() -> Self {
        Self::new(SearchSettings::default())
    }
}

impl<E: Evaluator, G: MoveGenerator> AlphaBetaBasicBrain<E, G> {
    /// An alpha-beta brain with any evaluator and move generator.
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

    /// The move alpha-beta chooses for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        self.search(board, stone).map(|outcome| outcome.best_move)
    }

    /// The move alpha-beta chooses, with its score and the node count.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn search(&self, board: &Board, stone: Stone) -> Result<SearchOutcome, BrainError> {
        check_side(board, stone)?;
        let mut nodes = 0;
        // -i64::MAX, not i64::MIN: every bound must survive negation.
        let (score, best_move) =
            self.alphabeta(board, self.depth, stone, -i64::MAX, i64::MAX, &mut nodes);
        let best_move = best_move.ok_or(BrainError::NoMove)?;
        Ok(SearchOutcome {
            best_move,
            score,
            nodes,
            path: None,
        })
    }

    /// Fail-soft negamax score of `board` for `stone`, searched with the
    /// window `(alpha, beta)`, and the move that reached it.
    fn alphabeta(
        &self,
        board: &Board,
        depth: u8,
        stone: Stone,
        mut alpha: i64,
        beta: i64,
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
                // As negamax: a winning move ends the search of this node.
                let score = WIN + i64::from(depth);
                return (if winner == stone { score } else { -score }, Some(mv));
            }
            let score = if depth <= 1 {
                self.evaluator.evaluate(&next, stone)
            } else {
                -self
                    .alphabeta(&next, depth - 1, opponent, -beta, -alpha, nodes)
                    .0
            };
            if score > best_score {
                best_score = score;
                best_move = Some(mv);
            }
            if score > alpha {
                alpha = score;
            }
            if alpha >= beta {
                // The opponent already has a better choice above: this
                // node cannot change the result, skip its other moves.
                break;
            }
        }
        (best_score, best_move)
    }
}

impl<E: Evaluator, G: MoveGenerator> Player for AlphaBetaBasicBrain<E, G> {
    fn name(&self) -> &'static str {
        "alphabeta_basic"
    }

    /// # Panics
    ///
    /// When the board is full or `stone` is empty: [`Player::get_move`]
    /// is only called with a free cell and a side to move.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("alphabeta_basic called outside its contract: {err}"),
        }
    }
}

/// No decision paths: [`Decide::decide`] reports `None`.
impl<E: Evaluator, G: MoveGenerator> Decide for AlphaBetaBasicBrain<E, G> {}

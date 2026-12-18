//! The `random` brain: a uniformly random candidate move.
//!
//! Port of `gomoku_brain/random.py`. Python's choice is unseeded; here a
//! seed makes a game repeatable. Not part of move-for-move parity.

use gomoku_core::{Board, Move, Player, Stone};

use crate::candidates::{self, DEFAULT_RADIUS};
use crate::decision_path::Decide;
use crate::error::BrainError;
use crate::rng::SplitMix64;

/// Chooses a random empty cell near the stones (the centre on an empty board).
#[derive(Debug, Clone)]
pub struct RandomBrain {
    rng: SplitMix64,
}

impl Default for RandomBrain {
    fn default() -> Self {
        Self::new()
    }
}

impl RandomBrain {
    /// A brain seeded from the operating system's randomness.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rng: SplitMix64::from_entropy(),
        }
    }

    /// A brain whose choices are fixed by `seed`.
    #[must_use]
    pub fn with_seed(seed: u64) -> Self {
        Self {
            rng: SplitMix64::new(seed),
        }
    }

    /// A random radius-2 candidate for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty.
    pub fn choose(&mut self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        if stone == Stone::Empty || board.is_full() {
            return Err(BrainError::NoMove);
        }
        let candidates = candidates::radius(board, DEFAULT_RADIUS);
        Ok(candidates[self.rng.below(candidates.len())])
    }
}

impl Player for RandomBrain {
    fn name(&self) -> &'static str {
        "random"
    }

    /// # Panics
    ///
    /// When the board is full or `stone` is empty: [`Player::get_move`]
    /// is only called with a free cell and a side to move.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("random called outside its contract: {err}"),
        }
    }
}

/// No decision paths: [`Decide::decide`] reports `None`.
impl Decide for RandomBrain {}

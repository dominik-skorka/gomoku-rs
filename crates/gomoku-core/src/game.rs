//! The game loop.
//!
//! Port of `gomoku/game.py` and the `Player` / `GameObserver` interfaces
//! of `gomoku/interfaces.py`.

use crate::board::Board;
use crate::error::MoveError;
use crate::models::{GameConfig, GameResult, Move, Stone};
use crate::rules::game_status;

/// Error returned by a [`GameObserver`], for example a failed file write.
pub type ObserverError = Box<dyn std::error::Error + Send + Sync>;

/// Anything that chooses moves for one side of a game: a brain or a human.
pub trait Player {
    /// Short name, as shown to people and written to recordings.
    fn name(&self) -> &str;

    /// A move for `stone` on `board`, which is not full.
    ///
    /// The game validates the move; an illegal one ends the game with
    /// [`GameError::InvalidMove`].
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move;
}

/// Told about each move and the end of a game, in order.
pub trait GameObserver {
    /// `stone` played `mv`, which is already on the board.
    ///
    /// # Errors
    ///
    /// Any failure of the observer; it stops the game.
    fn on_move(&mut self, stone: Stone, mv: Move) -> Result<(), ObserverError>;

    /// The game ended; called once, after the last [`Self::on_move`].
    ///
    /// # Errors
    ///
    /// Any failure of the observer.
    fn on_game_end(&mut self, result: &GameResult) -> Result<(), ObserverError>;
}

/// Why a game could not continue.
#[derive(Debug, thiserror::Error)]
pub enum GameError {
    /// A player returned an illegal move.
    #[error("Invalid move {mv}: {reason}")]
    InvalidMove {
        /// The rejected move.
        mv: Move,
        /// Why it was rejected.
        reason: MoveError,
    },
    /// An observer failed.
    #[error("observer failed: {0}")]
    Observer(ObserverError),
    /// [`Game::play_turn`] was called after the game ended.
    #[error("the game is already over")]
    GameOver,
}

/// A game between two players; Black moves first.
pub struct Game<'a> {
    config: GameConfig,
    board: Board,
    black: &'a mut dyn Player,
    white: &'a mut dyn Player,
    observers: Vec<&'a mut dyn GameObserver>,
    current: Stone,
    history: Vec<(Stone, Move)>,
    result: Option<GameResult>,
}

impl<'a> Game<'a> {
    /// A new game on an empty board.
    ///
    /// # Panics
    ///
    /// Never: a [`GameConfig`] always has a supported board size.
    #[must_use]
    pub fn new(
        config: GameConfig,
        black: &'a mut dyn Player,
        white: &'a mut dyn Player,
        observers: Vec<&'a mut dyn GameObserver>,
    ) -> Self {
        let board = Board::new(config.board_size())
            .expect("a validated GameConfig has a supported board size");
        Self {
            config,
            board,
            black,
            white,
            observers,
            current: Stone::Black,
            history: Vec::new(),
            result: None,
        }
    }

    /// The current position.
    #[must_use]
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// The side to move.
    #[must_use]
    pub fn current_stone(&self) -> Stone {
        self.current
    }

    /// The moves played so far, in order.
    #[must_use]
    pub fn history(&self) -> &[(Stone, Move)] {
        &self.history
    }

    /// The result, once the game is over.
    #[must_use]
    pub fn result(&self) -> Option<&GameResult> {
        self.result.as_ref()
    }

    /// Play one move: ask the side to move, validate and place the stone,
    /// notify observers, then check for a win or a draw.
    ///
    /// Returns the result when this move ended the game.
    ///
    /// # Errors
    ///
    /// [`GameError::InvalidMove`] for an illegal move (the board is left
    /// unchanged), [`GameError::Observer`] when an observer fails, and
    /// [`GameError::GameOver`] after the game has ended.
    ///
    /// # Panics
    ///
    /// Never: the side to move is always Black or White.
    pub fn play_turn(&mut self) -> Result<Option<GameResult>, GameError> {
        if self.result.is_some() {
            return Err(GameError::GameOver);
        }
        let stone = self.current;
        let player: &mut dyn Player = if stone == Stone::Black {
            &mut *self.black
        } else {
            &mut *self.white
        };
        let mv = player.get_move(&self.board, stone);
        self.board = self
            .board
            .place_stone(mv, stone)
            .map_err(|reason| GameError::InvalidMove { mv, reason })?;
        self.history.push((stone, mv));
        for observer in &mut self.observers {
            observer.on_move(stone, mv).map_err(GameError::Observer)?;
        }

        if let Some(result) = game_status(&self.board, mv, self.config.win_length()) {
            self.result = Some(result.clone());
            for observer in &mut self.observers {
                observer.on_game_end(&result).map_err(GameError::Observer)?;
            }
            return Ok(Some(result));
        }
        self.current = stone
            .opponent()
            .expect("the side to move is Black or White");
        Ok(None)
    }

    /// Play until the game ends.
    ///
    /// # Errors
    ///
    /// As [`Self::play_turn`].
    pub fn play(&mut self) -> Result<GameResult, GameError> {
        loop {
            if let Some(result) = self.play_turn()? {
                return Ok(result);
            }
        }
    }
}

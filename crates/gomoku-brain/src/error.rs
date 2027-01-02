//! Errors of brain construction and move choice.

/// A brain could not be built or could not choose a move.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrainError {
    /// The name is neither a brain type nor a `[brains.<alias>]` table.
    #[error("unknown brain {name:?}; available: {available}")]
    UnknownBrain {
        /// The requested name.
        name: String,
        /// Resolvable names, comma-separated and sorted.
        available: String,
    },
    /// An alias names a type that does not exist.
    #[error("unknown brain type {brain_type:?} in alias {alias:?}; available types: {available}")]
    UnknownType {
        /// The alias.
        alias: String,
        /// Its `type` value.
        brain_type: String,
        /// Known types, comma-separated and sorted.
        available: String,
    },
    /// A Python brain type that the Rust port does not have yet.
    #[error("brain type {0:?} is not available in the Rust port yet")]
    NotYetAvailable(String),
    /// An alias that is not a table with a `type` key.
    #[error("brain alias {0:?} must be a table with a 'type' key")]
    InvalidAlias(String),
    /// A brain setting that is unknown or has an invalid value.
    #[error("{field}: {reason}")]
    InvalidSetting {
        /// Dotted path of the setting, e.g. `brains.minimax.depth`.
        field: String,
        /// What is wrong.
        reason: String,
    },
    /// An evaluator name that is not registered.
    #[error("unknown evaluator {name:?}; registered: {registered}")]
    UnknownEvaluator {
        /// The requested name.
        name: String,
        /// Registered names, comma-separated.
        registered: String,
    },
    /// A move generator name that is not registered.
    #[error("unknown move generator {name:?}; registered: {registered}")]
    UnknownMoveGenerator {
        /// The requested name.
        name: String,
        /// Registered names, comma-separated.
        registered: String,
    },
    /// A board of another game than the brain's.
    #[error("{brain} does not play on a {size}x{size} board")]
    WrongBoard {
        /// The brain's type.
        brain: &'static str,
        /// The size of the board.
        size: usize,
    },
    /// The board has no empty cell, or the side to move is `Stone::Empty`.
    #[error("no move to choose: the board is full or the side to move is empty")]
    NoMove,
    /// The caller's budget ran out before the search found a move (Python
    /// re-raises its `SearchTimeout` to the owner of the budget).
    #[error("the search ran out of time before finding a move")]
    Timeout,
}

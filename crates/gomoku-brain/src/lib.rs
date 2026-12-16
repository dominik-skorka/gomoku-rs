//! Brains of the Gomoku engine: search, evaluation and move generation.
//!
//! Rust port of the `gomoku-brain` package of the Python reference
//! implementation (<https://github.com/dominik-skorka/gomoku>), phase 1:
//!
//! - [`Evaluator`], [`MoveGenerator`]: the strategy traits of the searches
//!   (Python's protocols), implemented by [`PatternEvaluator`] (`pattern`,
//!   `pattern_open3`) and [`RadiusGenerator`] (`radius`),
//! - [`candidates::radius`]: the `radius` move generation,
//! - [`evaluate::evaluate`]: the `pattern` evaluation and its weights,
//! - [`MinimaxBrain`], [`NegamaxBrain`]: full-width searches, generic over
//!   the strategy traits,
//! - [`RandomBrain`]: a seeded random candidate,
//! - [`resolve_brain`]: brains by name or `[brains.<alias>]` table.
//!
//! With the same settings, minimax and negamax choose the same moves as
//! Python (see `docs/PARITY.md`).

pub mod candidates;
mod error;
pub mod evaluate;
mod minimax;
mod negamax;
mod random;
mod registry;
pub mod rng;
mod search;
mod strategies;

pub use error::BrainError;
pub use minimax::MinimaxBrain;
pub use negamax::NegamaxBrain;
pub use random::RandomBrain;
pub use registry::{AVAILABLE_TYPES, BrainSpec, PLANNED_TYPES, resolve_brain, resolve_spec};
pub use search::SearchSettings;
pub use strategies::{
    Evaluator, EvaluatorName, MoveGenerator, MoveGeneratorName, PatternEvaluator, RadiusGenerator,
};

/// Returns the version of this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(gomoku_brain::version(), env!("CARGO_PKG_VERSION"));
/// ```
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

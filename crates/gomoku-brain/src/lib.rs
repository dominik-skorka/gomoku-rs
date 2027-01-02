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
//! - [`AlphaBetaBasicBrain`] (`alphabeta_basic`, Rust only): negamax with
//!   plain alpha-beta pruning, same moves as [`NegamaxBrain`],
//! - [`AlphaBetaBrain`] (`alphabeta`): the search core of Python's
//!   alpha-beta brain (book, iterative deepening, TT, null move, LMR,
//!   futility, extensions, quiescence) with [`AlphaBetaSettings`],
//! - [`SearchOutcome`]: move, score, node count and decision path of one
//!   search,
//! - [`DecisionPath`], [`Decide`]: which stage chose a move (Python's
//!   `decision_path`), reported by `alphabeta` and `threat`,
//! - [`SearchState`], [`zobrist`]: the make/unmake search board with its
//!   Zobrist hash, and the transposition table (for `alphabeta`, ADR 0006),
//! - [`alphabeta_ordering`], [`line_patterns`], [`priors`], [`opening`]: the
//!   move ordering helpers of `alphabeta` (wins, threats, priors, board
//!   symmetries, opening book), equal to Python's JIT kernels,
//! - [`alphabeta_quiescence`]: the quiescence search of `alphabeta`,
//! - [`threat_detect`], [`threat_space`], [`evaluate::find_fork_cells`]: the
//!   threat scans (wins, fours, threes, fork cells) of the forced-win
//!   searches and the threat space they search in,
//! - [`threat_search`]: VCF and VCT, the forced-win searches by fours and
//!   threats, with their caches and the VCF breaker classification,
//! - [`pns`]: proof-number search in threat space,
//! - [`probe`], [`defence`], [`alphabeta_ordering::scored_moves`]: the
//!   defence loop that probes candidate replies for the opponent's forced
//!   win, and the choice among the breakers of the opponent's VCF,
//! - [`RandomBrain`]: a seeded random candidate,
//! - [`TicTacToeBrain`] (`tictactoe`, Rust only): three in a row on 3x3, with
//!   [`TicTacToeSettings`],
//! - [`resolve_brain`]: brains by name or `[brains.<alias>]` table,
//! - [`BrainSpec::settings_json`], [`settings_schema`]: a brain's settings as
//!   JSON and their JSON Schema, for recordings and the REST API.
//!
//! With the same settings, minimax and negamax choose the same moves as
//! Python, and `alphabeta_basic` the same moves as negamax (see
//! `docs/PARITY.md`).

mod alphabeta;
mod alphabeta_basic;
pub mod alphabeta_ordering;
pub mod alphabeta_quiescence;
pub mod alphabeta_root;
mod alphabeta_settings;
pub mod candidates;
pub mod decision_path;
pub mod defence;
mod error;
pub mod evaluate;
pub mod line_patterns;
mod minimax;
mod negamax;
pub mod opening;
mod pattern_map;
pub mod pns;
pub mod priors;
pub mod probe;
mod random;
mod registry;
pub mod rng;
mod search;
pub mod search_budget;
mod search_state;
mod settings;
mod settings_table;
mod strategies;
mod threat;
pub mod threat_detect;
pub mod threat_search;
pub mod threat_space;
mod tictactoe;
pub mod zobrist;

pub use alphabeta::{AlphaBetaBrain, DefencePolicy, MIDGAME_RADIUS, emergency_move};
pub use alphabeta_basic::AlphaBetaBasicBrain;
pub use alphabeta_settings::{AlphaBetaSettings, BreakerProbes, EarlyGame, Lmr, NullMove};
pub use decision_path::{Choice, Decide, DecisionPath};
pub use error::BrainError;
pub use minimax::MinimaxBrain;
pub use negamax::NegamaxBrain;
pub use random::RandomBrain;
pub use registry::{
    AVAILABLE_TYPES, BrainSpec, NOT_PORTED, PLANNED_TYPES, resolve_brain, resolve_spec,
};
pub use search::{SearchOutcome, SearchSettings, TimedSearchSettings};
pub use search_state::SearchState;
pub use settings::{server_only_settings, setting_names, settings_schema};
pub use strategies::{
    Evaluator, EvaluatorName, MoveGenerator, MoveGeneratorName, PatternEvaluator, RadiusGenerator,
};
pub use threat::{
    ThreatAttack, ThreatBrain, ThreatDefence, ThreatForks, ThreatSearchKind, ThreatSettings,
    ThreatSpaces,
};
pub use tictactoe::{TicTacToeBrain, TicTacToeSettings, TicTacToeStrength};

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

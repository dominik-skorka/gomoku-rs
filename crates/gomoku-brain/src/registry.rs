//! Brains by name: built-in types and `[brains.<alias>]` tables.
//!
//! Port of `gomoku_brain.resolve_brain`. A name is first looked up as an
//! alias (a table with a `type` key and settings), then as a brain type
//! with default settings. Settings are checked like pydantic: an unknown
//! key is an error, integers accept the lax forms of `gomoku.toml`
//! (`gomoku_core::settings::lax_usize`). Python types not ported yet are
//! known, so that their aliases give a clear error and never stop the
//! file from loading.

use gomoku_core::GameConfig;
use serde_json::{Map, Value as Json};
use toml::Table;

use crate::alphabeta::AlphaBetaBrain;
use crate::alphabeta_basic::AlphaBetaBasicBrain;
use crate::alphabeta_settings::AlphaBetaSettings;
use crate::decision_path::Decide;
use crate::error::BrainError;
use crate::minimax::MinimaxBrain;
use crate::negamax::NegamaxBrain;
use crate::random::RandomBrain;
use crate::search::{SEARCH_WIN_LENGTH, SearchSettings, TimedSearchSettings};
use crate::settings::NoSettings;
use crate::settings_table::{read, to_json};
use crate::threat::{ThreatBrain, ThreatSettings};
use crate::tictactoe::{TicTacToeBrain, TicTacToeSettings};

/// Brain types this crate provides.
pub const AVAILABLE_TYPES: [&str; 7] = [
    "alphabeta",
    "alphabeta_basic",
    "minimax",
    "negamax",
    "random",
    "threat",
    "tictactoe",
];

/// Python brain types planned for later phases.
pub const PLANNED_TYPES: [&str; 1] = ["mcts"];

/// Reason given for a setting of a Python feature not ported yet.
pub const NOT_PORTED: &str = "not available in the Rust port yet";

/// A resolved brain: its type and validated settings, not built yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BrainSpec {
    /// `alphabeta` with its settings.
    AlphaBeta(AlphaBetaSettings),
    /// `alphabeta_basic` (Rust only) with its settings.
    AlphaBetaBasic(SearchSettings),
    /// `minimax` with its settings.
    Minimax(TimedSearchSettings),
    /// `negamax` with its settings.
    Negamax(TimedSearchSettings),
    /// `random` (no settings).
    Random,
    /// `threat` with its settings.
    Threat(ThreatSettings),
    /// `tictactoe` (Rust only) with its settings.
    TicTacToe(TicTacToeSettings),
}

impl BrainSpec {
    /// The brain type's name.
    #[must_use]
    pub fn brain_type(&self) -> &'static str {
        match self {
            Self::AlphaBeta(_) => "alphabeta",
            Self::AlphaBetaBasic(_) => "alphabeta_basic",
            Self::Minimax(_) => "minimax",
            Self::Negamax(_) => "negamax",
            Self::Random => "random",
            Self::Threat(_) => "threat",
            Self::TicTacToe(_) => "tictactoe",
        }
    }

    /// Whether the brain plays the game `config`. Every brain but
    /// `tictactoe` looks for five in a row, whatever the game's rules say, so
    /// it plays no other game and none on a board below 5x5.
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::BrainSpec;
    /// use gomoku_core::GameConfig;
    ///
    /// let tictactoe = BrainSpec::TicTacToe(Default::default());
    /// assert!(tictactoe.plays(GameConfig::new(3, 3)?));
    /// assert!(!tictactoe.plays(GameConfig::default()));
    /// assert!(BrainSpec::Random.plays(GameConfig::default()));
    /// assert!(!BrainSpec::Random.plays(GameConfig::new(3, 3)?));
    /// # Ok::<(), gomoku_core::ConfigError>(())
    /// ```
    #[must_use]
    pub fn plays(&self, config: GameConfig) -> bool {
        match self {
            Self::AlphaBeta(_)
            | Self::AlphaBetaBasic(_)
            | Self::Minimax(_)
            | Self::Negamax(_)
            | Self::Random
            | Self::Threat(_) => config.win_length() == SEARCH_WIN_LENGTH,
            Self::TicTacToe(_) => TicTacToeBrain::plays(config),
        }
    }

    /// Every setting in Python's field order, as Python's `model_dump()`
    /// writes it: nested tables included, `null` for a `threat` brain
    /// without a `fallback` table, `{}` for `random`.
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::{BrainSpec, TimedSearchSettings};
    ///
    /// let settings = BrainSpec::Minimax(TimedSearchSettings::default()).settings_json();
    /// assert_eq!(settings["depth"], 3);
    /// ```
    #[must_use]
    pub fn settings_json(&self) -> Map<String, Json> {
        match self {
            Self::AlphaBeta(settings) => to_json(settings),
            Self::AlphaBetaBasic(settings) => to_json(settings),
            Self::Minimax(settings) | Self::Negamax(settings) => to_json(settings),
            Self::Random => to_json(&NoSettings),
            Self::Threat(settings) => to_json(settings),
            Self::TicTacToe(settings) => to_json(settings),
        }
    }

    /// The brain. `seed` fixes the choices of `random` and `tictactoe`; the
    /// searches are deterministic and ignore it.
    #[must_use]
    pub fn build(&self, seed: Option<u64>) -> Box<dyn Decide> {
        match *self {
            Self::AlphaBeta(settings) => Box::new(AlphaBetaBrain::new(settings)),
            Self::AlphaBetaBasic(settings) => Box::new(AlphaBetaBasicBrain::new(settings)),
            Self::Minimax(settings) => Box::new(MinimaxBrain::new(settings)),
            Self::Negamax(settings) => Box::new(NegamaxBrain::new(settings)),
            Self::Random => Box::new(seed.map_or_else(RandomBrain::new, RandomBrain::with_seed)),
            Self::Threat(settings) => Box::new(ThreatBrain::new(settings)),
            Self::TicTacToe(settings) => Box::new(match seed {
                Some(seed) => TicTacToeBrain::with_seed(settings, seed),
                None => TicTacToeBrain::new(settings),
            }),
        }
    }
}

/// The brain called `name`, built: [`resolve_spec`] then [`BrainSpec::build`].
///
/// # Errors
///
/// As [`resolve_spec`].
///
/// # Examples
///
/// ```
/// use gomoku_brain::resolve_brain;
///
/// let brains: toml::Table = toml::from_str("[deep]\ntype = \"negamax\"\ndepth = 4\n").unwrap();
/// assert_eq!(resolve_brain("deep", &brains, None).unwrap().name(), "negamax");
/// assert_eq!(resolve_brain("minimax", &brains, None).unwrap().name(), "minimax");
/// assert_eq!(resolve_brain("alphabeta", &brains, None).unwrap().name(), "alphabeta");
/// assert!(resolve_brain("mcts", &brains, None).is_err());
/// ```
pub fn resolve_brain(
    name: &str,
    brains: &Table,
    seed: Option<u64>,
) -> Result<Box<dyn Decide>, BrainError> {
    Ok(resolve_spec(name, brains)?.build(seed))
}

/// The brain called `name`: an alias in `brains` (the `[brains]` table of
/// `gomoku.toml`) or a brain type with default settings.
///
/// # Errors
///
/// - [`BrainError::UnknownBrain`]: neither an alias nor a type.
/// - [`BrainError::InvalidAlias`]: the alias is not a table with a string `type`.
/// - [`BrainError::UnknownType`]: the alias names an unknown type.
/// - [`BrainError::NotYetAvailable`]: a type of a later phase.
/// - [`BrainError::InvalidSetting`], [`BrainError::UnknownEvaluator`],
///   [`BrainError::UnknownMoveGenerator`]: invalid alias settings, or for
///   `alphabeta` (also as the `threat` fallback) a non-default setting of
///   a feature not ported yet (reason [`NOT_PORTED`]).
///
pub fn resolve_spec(name: &str, brains: &Table) -> Result<BrainSpec, BrainError> {
    let (brain_type, settings): (&str, Table) = match brains.get(name) {
        Some(raw) => {
            let table = raw
                .as_table()
                .ok_or_else(|| BrainError::InvalidAlias(name.to_owned()))?;
            let brain_type = table
                .get("type")
                .ok_or_else(|| BrainError::InvalidAlias(name.to_owned()))?;
            let Some(brain_type) = brain_type.as_str() else {
                return Err(unknown_type(name, &brain_type.to_string()));
            };
            let mut settings = table.clone();
            settings.remove("type");
            (brain_type, settings)
        }
        None if is_type(name) => (name, Table::new()),
        None => {
            let mut names: Vec<&str> = all_types().collect();
            names.extend(brains.keys().map(String::as_str));
            names.sort_unstable();
            names.dedup();
            return Err(BrainError::UnknownBrain {
                name: name.to_owned(),
                available: names.join(", "),
            });
        }
    };
    let prefix = format!("brains.{name}");
    match brain_type {
        "alphabeta" => read(&prefix, &settings).map(BrainSpec::AlphaBeta),
        "alphabeta_basic" => read(&prefix, &settings).map(BrainSpec::AlphaBetaBasic),
        "minimax" => read(&prefix, &settings).map(BrainSpec::Minimax),
        "negamax" => read(&prefix, &settings).map(BrainSpec::Negamax),
        "random" => read(&prefix, &settings).map(|NoSettings| BrainSpec::Random),
        "threat" => read(&prefix, &settings).map(BrainSpec::Threat),
        "tictactoe" => read(&prefix, &settings).map(BrainSpec::TicTacToe),
        planned if PLANNED_TYPES.contains(&planned) => {
            Err(BrainError::NotYetAvailable(planned.to_owned()))
        }
        other => Err(unknown_type(name, other)),
    }
}

fn all_types() -> impl Iterator<Item = &'static str> {
    AVAILABLE_TYPES.into_iter().chain(PLANNED_TYPES)
}

fn is_type(name: &str) -> bool {
    all_types().any(|t| t == name)
}

fn unknown_type(alias: &str, brain_type: &str) -> BrainError {
    let mut types: Vec<&str> = all_types().collect();
    types.sort_unstable();
    BrainError::UnknownType {
        alias: alias.to_owned(),
        brain_type: brain_type.to_owned(),
        available: types.join(", "),
    }
}

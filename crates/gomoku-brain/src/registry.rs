//! Brains by name: built-in types and `[brains.<alias>]` tables.
//!
//! Port of `gomoku_brain.resolve_brain`. A name is first looked up as an
//! alias (a table with a `type` key and settings), then as a brain type
//! with default settings. Settings are checked like pydantic: an unknown
//! key is an error, integers accept the lax forms of `gomoku.toml`
//! (`gomoku_core::settings::lax_usize`). Python types not ported yet are
//! known, so that their aliases give a clear error and never stop the
//! file from loading.

use gomoku_core::Player;
use gomoku_core::settings::lax_usize;
use toml::{Table, Value};

use crate::alphabeta_basic::AlphaBetaBasicBrain;
use crate::error::BrainError;
use crate::minimax::MinimaxBrain;
use crate::negamax::NegamaxBrain;
use crate::random::RandomBrain;
use crate::search::{DEPTH_RANGE, SearchSettings};
use crate::strategies::{EvaluatorName, MoveGeneratorName};

/// Brain types this crate provides.
pub const AVAILABLE_TYPES: [&str; 4] = ["alphabeta_basic", "minimax", "negamax", "random"];

/// Python brain types planned for later phases.
pub const PLANNED_TYPES: [&str; 3] = ["alphabeta", "mcts", "threat"];

/// A resolved brain: its type and validated settings, not built yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrainSpec {
    /// `alphabeta_basic` (Rust only) with its settings.
    AlphaBetaBasic(SearchSettings),
    /// `minimax` with its settings.
    Minimax(SearchSettings),
    /// `negamax` with its settings.
    Negamax(SearchSettings),
    /// `random` (no settings).
    Random,
}

impl BrainSpec {
    /// The brain type's name.
    #[must_use]
    pub fn brain_type(&self) -> &'static str {
        match self {
            Self::AlphaBetaBasic(_) => "alphabeta_basic",
            Self::Minimax(_) => "minimax",
            Self::Negamax(_) => "negamax",
            Self::Random => "random",
        }
    }

    /// The brain. `seed` fixes the choices of a `random` brain; the
    /// searches are deterministic and ignore it.
    #[must_use]
    pub fn build(&self, seed: Option<u64>) -> Box<dyn Player> {
        match *self {
            Self::AlphaBetaBasic(settings) => Box::new(AlphaBetaBasicBrain::new(settings)),
            Self::Minimax(settings) => Box::new(MinimaxBrain::new(settings)),
            Self::Negamax(settings) => Box::new(NegamaxBrain::new(settings)),
            Self::Random => Box::new(seed.map_or_else(RandomBrain::new, RandomBrain::with_seed)),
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
/// assert!(resolve_brain("alphabeta", &brains, None).is_err());
/// ```
pub fn resolve_brain(
    name: &str,
    brains: &Table,
    seed: Option<u64>,
) -> Result<Box<dyn Player>, BrainError> {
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
///   [`BrainError::UnknownMoveGenerator`]: invalid alias settings.
///
pub fn resolve_spec(name: &str, brains: &Table) -> Result<BrainSpec, BrainError> {
    let (brain_type, params): (&str, Vec<(&String, &Value)>) = match brains.get(name) {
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
            let params = table.iter().filter(|(k, _)| k.as_str() != "type").collect();
            (brain_type, params)
        }
        None if is_type(name) => (name, Vec::new()),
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
        "alphabeta_basic" => Ok(BrainSpec::AlphaBetaBasic(search_settings(
            &prefix, &params,
        )?)),
        "minimax" => Ok(BrainSpec::Minimax(search_settings(&prefix, &params)?)),
        "negamax" => Ok(BrainSpec::Negamax(search_settings(&prefix, &params)?)),
        "random" => no_settings(&prefix, &params).map(|()| BrainSpec::Random),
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

fn invalid(prefix: &str, key: &str, reason: impl Into<String>) -> BrainError {
    BrainError::InvalidSetting {
        field: format!("{prefix}.{key}"),
        reason: reason.into(),
    }
}

fn no_settings(prefix: &str, params: &[(&String, &Value)]) -> Result<(), BrainError> {
    match params.first() {
        Some((key, _)) => Err(invalid(prefix, key, "unknown setting")),
        None => Ok(()),
    }
}

fn search_settings(
    prefix: &str,
    params: &[(&String, &Value)],
) -> Result<SearchSettings, BrainError> {
    let defaults = SearchSettings::default();
    let mut depth = defaults.depth();
    let mut evaluator = defaults.evaluator;
    let mut move_generator = defaults.move_generator;
    for &(key, value) in params {
        match key.as_str() {
            "depth" => {
                // pydantic's lax int also takes a boolean (`true` is 1).
                let raw = match value {
                    Value::Boolean(b) => Some(usize::from(*b)),
                    other => lax_usize(other),
                }
                .ok_or_else(|| invalid(prefix, key, "expected an integer"))?;
                depth = u8::try_from(raw)
                    .ok()
                    .filter(|d| DEPTH_RANGE.contains(d))
                    .ok_or_else(|| {
                        invalid(
                            prefix,
                            key,
                            format!("must be {}-{}", DEPTH_RANGE.start(), DEPTH_RANGE.end()),
                        )
                    })?;
            }
            "evaluator" => {
                let name = value
                    .as_str()
                    .ok_or_else(|| invalid(prefix, key, "expected a string"))?;
                evaluator = name.parse::<EvaluatorName>()?;
            }
            "move_generator" => {
                let name = value
                    .as_str()
                    .ok_or_else(|| invalid(prefix, key, "expected a string"))?;
                move_generator = name.parse::<MoveGeneratorName>()?;
            }
            _ => return Err(invalid(prefix, key, "unknown setting")),
        }
    }
    SearchSettings::new(depth, evaluator, move_generator)
}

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
use gomoku_core::settings::{lax_bool, lax_f64, lax_usize};
use toml::{Table, Value};

use crate::alphabeta::{AlphaBetaBrain, AlphaBetaSettings, DefencePolicy};
use crate::alphabeta_basic::AlphaBetaBasicBrain;
use crate::error::BrainError;
use crate::minimax::MinimaxBrain;
use crate::negamax::NegamaxBrain;
use crate::random::RandomBrain;
use crate::search::{DEPTH_RANGE, SearchSettings};
use crate::strategies::{EvaluatorName, MoveGeneratorName};

/// Brain types this crate provides.
pub const AVAILABLE_TYPES: [&str; 5] = [
    "alphabeta",
    "alphabeta_basic",
    "minimax",
    "negamax",
    "random",
];

/// Python brain types planned for later phases.
pub const PLANNED_TYPES: [&str; 2] = ["mcts", "threat"];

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
            Self::AlphaBeta(_) => "alphabeta",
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
            Self::AlphaBeta(settings) => Box::new(AlphaBetaBrain::new(settings)),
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
/// assert_eq!(resolve_brain("alphabeta", &brains, None).unwrap().name(), "alphabeta");
/// assert!(resolve_brain("mcts", &brains, None).is_err());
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
///   [`BrainError::UnknownMoveGenerator`]: invalid alias settings, or for
///   `alphabeta` a non-default setting of a feature not ported yet
///   (reason [`NOT_PORTED`]).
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
        "alphabeta" => Ok(BrainSpec::AlphaBeta(alphabeta_settings(&prefix, &params)?)),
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
            "depth" => depth = int_in(prefix, key, value, DEPTH_RANGE)?,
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

/// An integer setting in `range`, read like pydantic's lax int (which also
/// takes a boolean: `true` is 1).
fn int_in<T>(
    prefix: &str,
    key: &str,
    value: &Value,
    range: std::ops::RangeInclusive<T>,
) -> Result<T, BrainError>
where
    T: TryFrom<usize> + PartialOrd + std::fmt::Display,
{
    let raw = match value {
        Value::Boolean(b) => Some(usize::from(*b)),
        other => lax_usize(other),
    }
    .ok_or_else(|| invalid(prefix, key, "expected an integer"))?;
    T::try_from(raw)
        .ok()
        .filter(|n| range.contains(n))
        .ok_or_else(|| {
            invalid(
                prefix,
                key,
                format!("must be {}-{}", range.start(), range.end()),
            )
        })
}

/// A float setting in `range`, read like pydantic's lax float.
fn float_in(
    prefix: &str,
    key: &str,
    value: &Value,
    range: std::ops::RangeInclusive<f64>,
) -> Result<f64, BrainError> {
    let raw = lax_f64(value).ok_or_else(|| invalid(prefix, key, "expected a number"))?;
    if range.contains(&raw) {
        Ok(raw)
    } else {
        Err(invalid(
            prefix,
            key,
            format!("must be {}-{}", range.start(), range.end()),
        ))
    }
}

fn boolean(prefix: &str, key: &str, value: &Value) -> Result<bool, BrainError> {
    lax_bool(value).ok_or_else(|| invalid(prefix, key, "expected a boolean"))
}

fn string<'v>(prefix: &str, key: &str, value: &'v Value) -> Result<&'v str, BrainError> {
    value
        .as_str()
        .ok_or_else(|| invalid(prefix, key, "expected a string"))
}

/// Python's `AlphaBetaBrainSettings`: every field validated with its range,
/// then, in Python's field order, a non-default value of a feature not
/// ported yet is rejected with [`NOT_PORTED`].
fn alphabeta_settings(
    prefix: &str,
    params: &[(&String, &Value)],
) -> Result<AlphaBetaSettings, BrainError> {
    let mut s = AlphaBetaSettings::default();
    let mut opening_book_set = false;
    for &(key, value) in params {
        let k = key.as_str();
        match k {
            "defence_policy" => {
                let name = string(prefix, k, value)?;
                s.defence_policy = DefencePolicy::from_name(name).ok_or_else(|| {
                    invalid(
                        prefix,
                        k,
                        "expected 'baseline', 'adaptive', 'constrained' or 'fixed'",
                    )
                })?;
            }
            "depth" => s.depth = int_in(prefix, k, value, DEPTH_RANGE)?,
            "top_candidates" => s.top_candidates = int_in(prefix, k, value, 1..=50)?,
            "vcf_depth" => s.vcf_depth = int_in(prefix, k, value, 0..=40)?,
            "qs_vcf_depth" => s.qs_vcf_depth = int_in(prefix, k, value, 0..=40)?,
            "threat_ordering" => s.threat_ordering = boolean(prefix, k, value)?,
            "threat_extensions" => s.threat_extensions = int_in(prefix, k, value, 0..=8)?,
            "null_move_pruning" => s.null_move_pruning = boolean(prefix, k, value)?,
            "null_move_reduction" => s.null_move_reduction = int_in(prefix, k, value, 1..=4)?,
            "lmr" => s.lmr = boolean(prefix, k, value)?,
            "lmr_threshold" => s.lmr_threshold = int_in(prefix, k, value, 2..=10)?,
            "lmr_min_depth" => s.lmr_min_depth = int_in(prefix, k, value, 2..=10)?,
            "early_game_radius" => s.early_game_radius = int_in(prefix, k, value, 1..=2)?,
            "early_game_threshold" => s.early_game_threshold = int_in(prefix, k, value, 2..=15)?,
            "early_game_max_candidates" => {
                s.early_game_max_candidates = int_in(prefix, k, value, 5..=20)?;
            }
            "early_game_lmr_threshold" => {
                s.early_game_lmr_threshold = int_in(prefix, k, value, 1..=10)?;
            }
            "early_game_futility_margin" => {
                s.early_game_futility_margin = int_in(prefix, k, value, 200..=1500)?;
            }
            "max_candidates" => s.max_candidates = int_in(prefix, k, value, 5..=60)?,
            "futility_margin" => s.futility_margin = int_in(prefix, k, value, 200..=5000)?,
            "eval_ordering_depth" => s.eval_ordering_depth = int_in(prefix, k, value, 1..=11)?,
            "time_limit_s" => s.time_limit_s = float_in(prefix, k, value, 0.0..=600.0)?,
            "opening_book" => opening_book_set = !string(prefix, k, value)?.is_empty(),
            "selective_pns_nodes" => {
                s.selective_pns_nodes = int_in(prefix, k, value, 0..=1_000_000)?;
            }
            "vcf_breaker_pns_nodes" => {
                s.vcf_breaker_pns_nodes = int_in(prefix, k, value, 0..=1_000_000)?;
            }
            "vcf_breaker_time_s" => {
                s.vcf_breaker_time_s = float_in(prefix, k, value, 0.1..=60.0)?;
            }
            "probe_threads" => s.probe_threads = int_in(prefix, k, value, 1..=64)?,
            "evaluator" => s.evaluator = string(prefix, k, value)?.parse::<EvaluatorName>()?,
            "move_generator" => {
                s.move_generator = string(prefix, k, value)?.parse::<MoveGeneratorName>()?;
            }
            _ => return Err(invalid(prefix, k, "unknown setting")),
        }
    }
    let not_ported = [
        ("vcf_depth", s.vcf_depth != 0),
        ("qs_vcf_depth", s.qs_vcf_depth != 0),
        ("time_limit_s", s.time_limit_s != 0.0),
        ("opening_book", opening_book_set),
        ("selective_pns_nodes", s.selective_pns_nodes != 0),
    ];
    match not_ported.iter().find(|(_, set)| *set) {
        Some((field, _)) => Err(invalid(prefix, field, NOT_PORTED)),
        None => Ok(s),
    }
}

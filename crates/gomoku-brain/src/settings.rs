//! The settings of every brain type, listed once each.
//!
//! The lists follow Python's `gomoku/settings.py`: field order, limits and
//! descriptions, which the frontend shows to the player. Defaults come from
//! the `Default` of the settings structs. `settings_table` turns a list into
//! the parser of `gomoku.toml`, the settings as JSON and the JSON Schema.

use serde_json::Value as Json;

use crate::alphabeta::DefencePolicy;
use crate::alphabeta_settings::AlphaBetaSettings;
use crate::error::BrainError;
use crate::search::{DEPTH_RANGE, SearchSettings, TimedSearchSettings};
use crate::settings_table::{Field, NameSchema, Named, Settings, names, schema, server_only};
use crate::strategies::{EvaluatorName, MoveGeneratorName};
use crate::threat::{
    ThreatAttack, ThreatDefence, ThreatForks, ThreatSearchKind, ThreatSettings, ThreatSpaces,
};
use crate::tictactoe::{TicTacToeSettings, TicTacToeStrength};

/// Python's text without its last sentence, which is about Python's threads.
const PROBE_THREADS: &str = "Threads that check candidate moves in parallel for the \
    opponent's forced win (breaker probes).  The move picked is the one a single thread would \
    pick from the same results, but more threads probe more candidates within the time cap.";
const EVALUATOR: &str =
    "Static evaluation, by name (gomoku.strategies): 'pattern' is the built-in pattern scan.";
const MOVE_GENERATOR: &str =
    "Candidate moves searched, by name (gomoku.strategies): 'radius' is empty cells near stones.";

const TIME_LIMIT: &str = "Seconds for one move.  The brain then searches depth 1, 2, 3 and so on up to ``depth`` and plays the move of the last depth it finished.  Zero searches ``depth`` at once, however long it takes.";

/// Settings of a brain that has none (`random`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoSettings;

impl Settings for NoSettings {
    const TITLE: &'static str = "RandomBrainSettings";
    const DESCRIPTION: &'static str = "Settings for the random brain (no tunables).";
    const FIELDS: &'static [Field<Self>] = &[];
}

/// The settings of `alphabeta_basic`, which Python does not have.
impl Settings for SearchSettings {
    const TITLE: &'static str = "AlphaBetaBasicBrainSettings";
    const DESCRIPTION: &'static str = "Settings for the alphabeta_basic brain.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::int("depth", DEPTH_RANGE, |s| &mut s.depth),
        Field::<Self>::name("evaluator", |s| &mut s.evaluator).describe(EVALUATOR),
        Field::<Self>::name("move_generator", |s| &mut s.move_generator).describe(MOVE_GENERATOR),
    ];
}

/// The settings of `tictactoe`, which Python does not have.
impl Settings for TicTacToeSettings {
    const TITLE: &'static str = "TicTacToeBrainSettings";
    const DESCRIPTION: &'static str = "Settings for the tictactoe brain.";
    const FIELDS: &'static [Field<Self>] = &[Field::<Self>::name("strength", |s| &mut s.strength)
        .describe(
            "How well it plays: 'easy' at random, 'medium' wins or blocks if it can, \
             'hard' never loses.",
        )];
}

/// The settings of two brains: [`settings_schema`] adds the brain's name
/// to the title and the description.
impl Settings for TimedSearchSettings {
    const TITLE: &'static str = "BrainSettings";
    const DESCRIPTION: &'static str = "Settings for the brain.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::int("depth", DEPTH_RANGE, |s| &mut s.search.depth),
        Field::<Self>::name("evaluator", |s| &mut s.search.evaluator).describe(EVALUATOR),
        Field::<Self>::name("move_generator", |s| &mut s.search.move_generator)
            .describe(MOVE_GENERATOR),
        Field::<Self>::float("time_limit_s", 0.0..=600.0, |s| &mut s.time_limit_s)
            .describe(TIME_LIMIT),
    ];
}

impl Settings for AlphaBetaSettings {
    const TITLE: &'static str = "AlphaBetaBrainSettings";
    const DESCRIPTION: &'static str = "Settings for the alpha-beta brain.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::name("defence_policy", |s| &mut s.defence_policy).server_only(),
        Field::<Self>::int("depth", DEPTH_RANGE, |s| &mut s.depth),
        Field::<Self>::int("top_candidates", 1..=50, |s| &mut s.top_candidates)
            .describe("Candidates the diagnostics ranking records per decision (issue #192).")
            .server_only(),
        Field::<Self>::int("vcf_depth", 0..=40, |s| &mut s.vcf_depth),
        Field::<Self>::int("qs_vcf_depth", 0..=40, |s| &mut s.qs_vcf_depth),
        Field::<Self>::bool("threat_ordering", |s| &mut s.threat_ordering),
        Field::<Self>::int("threat_extensions", 0..=8, |s| &mut s.threat_extensions),
        Field::<Self>::bool("null_move_pruning", |s| &mut s.null_move.enabled),
        Field::<Self>::int("null_move_reduction", 1..=4, |s| &mut s.null_move.reduction),
        Field::<Self>::bool("lmr", |s| &mut s.lmr.enabled),
        Field::<Self>::int("lmr_threshold", 2..=10, |s| &mut s.lmr.threshold),
        Field::<Self>::int("lmr_min_depth", 2..=10, |s| &mut s.lmr.min_depth),
        Field::<Self>::int("early_game_radius", 1..=2, |s| &mut s.early_game.radius),
        Field::<Self>::int("early_game_threshold", 2..=15, |s| {
            &mut s.early_game.max_stones
        }),
        Field::<Self>::int("early_game_max_candidates", 5..=20, |s| {
            &mut s.early_game.max_candidates
        }),
        Field::<Self>::int("early_game_lmr_threshold", 1..=10, |s| {
            &mut s.early_game.lmr_threshold
        }),
        Field::<Self>::int("early_game_futility_margin", 200..=1500, |s| {
            &mut s.early_game.futility_margin
        }),
        Field::<Self>::int("max_candidates", 5..=60, |s| &mut s.max_candidates)
            .describe("Branching cap after the early game."),
        Field::<Self>::int("futility_margin", 200..=5000, |s| &mut s.futility_margin)
            .describe("Futility margin after the early game."),
        Field::<Self>::int("eval_ordering_depth", 1..=11, |s| {
            &mut s.eval_ordering_depth
        })
        .describe(
            "Nodes at least this deep order moves by full evaluation; shallower ones by \
             pattern priors.",
        ),
        Field::<Self>::float("time_limit_s", 0.0..=600.0, |s| &mut s.time_limit_s),
        // The file opening book comes with #34.
        Field::<Self>::not_ported_path("opening_book")
            .describe("Path to an opening book JSON file (server configuration only).")
            .server_only(),
        Field::<Self>::int("selective_pns_nodes", 0..=1_000_000, |s| {
            &mut s.selective_pns_nodes
        })
        .describe(
            "PNS budget for competing live threes after VCF checks. Requires vcf_depth > \
             0. Zero disables.",
        ),
        Field::<Self>::int("vcf_breaker_pns_nodes", 0..=1_000_000, |s| {
            &mut s.breaker_probes.pns_nodes
        })
        .describe(
            "When the opponent has a VCF, PNS budget per breaker for checking it leaves \
             no other forced win (breakers tried best evaluation first).  0 picks by \
             evaluation only.",
        ),
        Field::<Self>::float("vcf_breaker_time_s", 0.1..=60.0, |s| {
            &mut s.breaker_probes.time_s
        })
        .describe("Time cap for all the breaker probes of one move."),
        Field::<Self>::int("probe_threads", 1..=64, |s| &mut s.breaker_probes.threads)
            .describe(PROBE_THREADS),
        Field::<Self>::name("evaluator", |s| &mut s.evaluator).describe(EVALUATOR),
        Field::<Self>::name("move_generator", |s| &mut s.move_generator).describe(MOVE_GENERATOR),
    ];
}

impl Settings for ThreatAttack {
    const TITLE: &'static str = "ThreatAttackSettings";
    const DESCRIPTION: &'static str = "\
        Threats an attacker may force with in VCF / PNS / VCT.\n\n\
        Fewer only make the search less complete (fewer wins found, never false\n\
        ones); more find more wins but widen the search.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::bool("fours", |s| &mut s.fours)
            .describe("Fours. Off: no VCF, PNS / VCT attack with threes only."),
        Field::<Self>::bool("split_fours", |s| &mut s.split_fours)
            .describe("Split fours (XXX_X, XX_XX) count as fours."),
        Field::<Self>::bool("threes", |s| &mut s.threes)
            .describe("Threes. Off: PNS / VCT attack with fours only."),
        Field::<Self>::bool("split_threes", |s| &mut s.split_threes)
            .describe("Split threes (_XX_X_) count as threes; widens the search a lot."),
    ];
}

impl Settings for ThreatDefence {
    const TITLE: &'static str = "ThreatDefenceSettings";
    const DESCRIPTION: &'static str = "\
        Replies the defender gets inside the searches.\n\n\
        Turning one off makes proofs unsound: the search can prove wins that\n\
        kind of reply refutes, and the brain plays them.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::bool("block_fours", |s| &mut s.block_fours)
            .describe("Block the attacker's four. Off: every four 'wins'."),
        Field::<Self>::bool("block_threes", |s| &mut s.block_threes)
            .describe("Block the attacker's three (ends; gap and ends)."),
        Field::<Self>::bool("counter_fours", |s| &mut s.counter_fours)
            .describe("The defender's own fours as replies."),
        Field::<Self>::bool("split_counter_fours", |s| &mut s.split_counter_fours)
            .describe("Split fours count as counter-fours."),
        Field::<Self>::bool("counter_threes", |s| &mut s.counter_threes)
            .describe("The defender's own threes as replies (PNS)."),
        Field::<Self>::bool("split_counter_threes", |s| &mut s.split_counter_threes)
            .describe("Split threes count as counter-threes."),
        Field::<Self>::bool("unblockable_four_defences", |s| {
            &mut s.unblockable_four_defences
        })
        .describe("Cells that defuse an attacker's threat of an unblockable four (PNS)."),
    ];
}

impl Settings for ThreatForks {
    const TITLE: &'static str = "ThreatForkSettings";
    const DESCRIPTION: &'static str =
        "How the threat brain finds the opponent's fork cells to block.";
    const FIELDS: &'static [Field<Self>] = &[Field::<Self>::bool("split", |s| &mut s.split)
        .describe("Count split threes and fours (XX_X, XXX_X) as fork lines.")];
}

impl Settings for ThreatSpaces {
    const TITLE: &'static str = "ThreatSearchSettings";
    const DESCRIPTION: &'static str =
        "[brains.<alias>.threats]: the threat spaces of the threat brain's searches.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::table("own", |s| &mut s.own),
        Field::<Self>::table("opponent", |s| &mut s.opponent),
        Field::<Self>::table("defence", |s| &mut s.defence),
        Field::<Self>::table("forks", |s| &mut s.forks),
    ];
}

impl Settings for ThreatSettings {
    const TITLE: &'static str = "ThreatBrainSettings";
    const DESCRIPTION: &'static str = "Settings for the threat brain.";
    const FIELDS: &'static [Field<Self>] = &[
        Field::<Self>::name("defence_policy", |s| &mut s.defence_policy).server_only(),
        Field::<Self>::int("depth", DEPTH_RANGE, |s| &mut s.depth),
        Field::<Self>::int("vcf_depth", 1..=40, |s| &mut s.vcf_depth),
        Field::<Self>::int("vct_depth", 1..=30, |s| &mut s.vct_depth),
        Field::<Self>::name("threat_search", |s| &mut s.threat_search),
        Field::<Self>::int("pns_nodes", 1_000..=10_000_000, |s| &mut s.pns_nodes),
        Field::<Self>::float("time_limit_s", 0.0..=600.0, |s| &mut s.time_limit_s).describe(
            "Seconds for the whole Threat decision, including fallback. Zero disables \
             the CLI limit.",
        ),
        Field::<Self>::float("pns_time_s", 0.1..=60.0, |s| &mut s.pns_time_s),
        Field::<Self>::float("defence_search_time_s", 0.0..=60.0, |s| {
            &mut s.defence_search_time_s
        })
        .server_only(),
        Field::<Self>::int("probe_threads", 1..=64, |s| &mut s.probe_threads)
            .describe(PROBE_THREADS),
        Field::<Self>::table("threats", |s| &mut s.threats).describe(
            "Which threats the forced-win searches play and answer \
             ([brains.<alias>.threats.*] tables): own / opponent attack threats, the \
             defender's replies, fork cells.",
        ),
        Field::<Self>::table("fallback", |s| &mut s.fallback).describe(
            "Tuning for the alpha-beta fallback used when no forced win is found \
             ([brains.<alias>.fallback] table). None means a default-configured fallback \
             at the top-level depth; when set, its own depth field (default 4) overrides \
             the top-level depth.",
        ),
    ];
}

impl Named for DefencePolicy {
    fn get(&self) -> &'static str {
        self.name()
    }

    fn set(
        &mut self,
        name: &str,
        invalid: &dyn Fn(&'static str) -> BrainError,
    ) -> Result<(), BrainError> {
        *self = Self::from_name(name)
            .ok_or_else(|| invalid("expected 'baseline', 'adaptive', 'constrained' or 'fixed'"))?;
        Ok(())
    }

    fn schema(&self) -> NameSchema {
        NameSchema::Pattern("^(baseline|adaptive|constrained|fixed)$")
    }
}

impl Named for ThreatSearchKind {
    fn get(&self) -> &'static str {
        self.name()
    }

    fn set(
        &mut self,
        name: &str,
        invalid: &dyn Fn(&'static str) -> BrainError,
    ) -> Result<(), BrainError> {
        *self = Self::from_name(name).ok_or_else(|| invalid("expected 'pns' or 'vct'"))?;
        Ok(())
    }

    fn schema(&self) -> NameSchema {
        NameSchema::Pattern("^(pns|vct)$")
    }
}

impl Named for TicTacToeStrength {
    fn get(&self) -> &'static str {
        self.name()
    }

    fn set(
        &mut self,
        name: &str,
        invalid: &dyn Fn(&'static str) -> BrainError,
    ) -> Result<(), BrainError> {
        *self =
            Self::from_name(name).ok_or_else(|| invalid("expected 'easy', 'medium' or 'hard'"))?;
        Ok(())
    }

    fn schema(&self) -> NameSchema {
        NameSchema::Pattern("^(easy|medium|hard)$")
    }
}

impl Named for EvaluatorName {
    fn get(&self) -> &'static str {
        self.name()
    }

    fn set(
        &mut self,
        name: &str,
        _invalid: &dyn Fn(&'static str) -> BrainError,
    ) -> Result<(), BrainError> {
        *self = name.parse()?;
        Ok(())
    }

    fn schema(&self) -> NameSchema {
        NameSchema::Registry("EvaluatorName")
    }
}

impl Named for MoveGeneratorName {
    fn get(&self) -> &'static str {
        self.name()
    }

    fn set(
        &mut self,
        name: &str,
        _invalid: &dyn Fn(&'static str) -> BrainError,
    ) -> Result<(), BrainError> {
        *self = name.parse()?;
        Ok(())
    }

    fn schema(&self) -> NameSchema {
        NameSchema::Registry("MoveGeneratorName")
    }
}

/// The JSON Schema of a brain type's settings as Python's REST API gives it:
/// limits, defaults and descriptions, without the settings of
/// [`server_only_settings`]. `None` for an unknown type.
///
/// # Examples
///
/// ```
/// let schema = gomoku_brain::settings_schema("negamax").unwrap();
/// assert_eq!(schema["properties"]["depth"]["maximum"], 10);
/// ```
#[must_use]
pub fn settings_schema(brain_type: &str) -> Option<Json> {
    fn of<S: Settings>() -> Json {
        schema::<S>(S::TITLE, S::DESCRIPTION)
    }
    let timed = |class: &str| {
        schema::<TimedSearchSettings>(
            &format!("{class}BrainSettings"),
            &format!("Settings for the {brain_type} brain."),
        )
    };
    Some(match brain_type {
        "alphabeta" => of::<AlphaBetaSettings>(),
        "alphabeta_basic" => of::<SearchSettings>(),
        "minimax" => timed("Minimax"),
        "negamax" => timed("Negamax"),
        "random" => of::<NoSettings>(),
        "threat" => of::<ThreatSettings>(),
        "tictactoe" => of::<TicTacToeSettings>(),
        _ => return None,
    })
}

/// The names of the settings in the nested table at `path` of a brain type's
/// settings (`[]`: the settings themselves), in Python's field order. `None`
/// for an unknown type and where `path` is not a table.
///
/// # Examples
///
/// ```
/// use gomoku_brain::setting_names;
///
/// let forks = setting_names("threat", &["threats", "forks"]);
/// assert_eq!(forks, Some(vec!["split"]));
/// assert_eq!(setting_names("threat", &["depth"]), None);
/// ```
#[must_use]
pub fn setting_names(brain_type: &str, path: &[&str]) -> Option<Vec<&'static str>> {
    match brain_type {
        "alphabeta" => names::<AlphaBetaSettings>(path),
        "alphabeta_basic" => names::<SearchSettings>(path),
        "minimax" | "negamax" => names::<TimedSearchSettings>(path),
        "random" => names::<NoSettings>(path),
        "threat" => names::<ThreatSettings>(path),
        "tictactoe" => names::<TicTacToeSettings>(path),
        _ => None,
    }
}

/// The paths of a brain type's settings that only the server's `gomoku.toml`
/// may choose: the REST API neither shows them nor lets a request change
/// them (Python's `SERVER_ONLY` mark). Empty for an unknown type.
///
/// # Examples
///
/// ```
/// let paths = gomoku_brain::server_only_settings("threat");
/// assert!(paths.contains(&vec!["fallback", "opening_book"]));
/// ```
#[must_use]
pub fn server_only_settings(brain_type: &str) -> Vec<Vec<&'static str>> {
    match brain_type {
        "alphabeta" => server_only::<AlphaBetaSettings>(),
        "threat" => server_only::<ThreatSettings>(),
        _ => Vec::new(),
    }
}

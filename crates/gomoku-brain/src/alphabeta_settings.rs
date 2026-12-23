//! The settings of the `alphabeta` brain.
//!
//! Settings that only make sense together are grouped into types of their
//! own. Outside the crate (`gomoku.toml`, the command line, recordings, the
//! REST API) every setting keeps Python's flat name; [`crate::settings`]
//! maps the names to the fields.

use crate::alphabeta::DefencePolicy;
use crate::strategies::{EvaluatorName, MoveGeneratorName};

/// Settings of the `alphabeta` brain: Python's `AlphaBetaBrainSettings`,
/// with Python's defaults.
///
/// The search uses every field but `top_candidates` (diagnostics). Python's
/// `opening_book` path is not stored: only its default `""` is accepted
/// (#34).
///
/// Settings that belong together are grouped ([`NullMove`], [`Lmr`],
/// [`EarlyGame`], [`BreakerProbes`]). The fields of a group name their key
/// in `gomoku.toml`, overrides and the REST API, where all settings are
/// flat.
///
/// The fields are public; [`crate::resolve_spec`] checks Python's ranges.
/// Out-of-range values set in code do not panic;
/// [`AlphaBetaBrain::search`](crate::AlphaBetaBrain::search) rejects a depth
/// outside 1-10.
///
/// # Examples
///
/// ```
/// use gomoku_brain::{AlphaBetaSettings, Lmr};
///
/// let settings = AlphaBetaSettings {
///     depth: 6,
///     lmr: Lmr { enabled: true, ..Lmr::default() },
///     ..AlphaBetaSettings::default()
/// };
/// assert_eq!(settings.lmr.threshold, 3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlphaBetaSettings {
    /// How the root VCF pre-check chooses among several breakers of the
    /// opponent's VCF (default `baseline`).
    pub defence_policy: DefencePolicy,
    /// Deepest iteration in plies (1-10, default 4).
    pub depth: u8,
    /// Candidates a diagnostics ranking records (1-50, default 10;
    /// diagnostics are not ported yet).
    pub top_candidates: u8,
    /// Root VCF search depth (0-40, default 0 = off); also turns on the
    /// selective PNS.
    pub vcf_depth: u8,
    /// VCF depth inside quiescence (0-40, default 0 = off).
    pub qs_vcf_depth: u8,
    /// Order deep nodes' threats (fours, blocks, forks) before other moves
    /// (default true).
    pub threat_ordering: bool,
    /// Extra plies allowed along one line for four-threat moves (0-8,
    /// default 0).
    pub threat_extensions: u8,
    /// Null-move pruning.
    pub null_move: NullMove,
    /// Late move reductions.
    pub lmr: Lmr,
    /// The limits that replace the general ones in the early game.
    pub early_game: EarlyGame,
    /// Branching cap after the early game (5-60, default 20).
    pub max_candidates: usize,
    /// Futility margin after the early game (200-5000, default 1500).
    pub futility_margin: i64,
    /// Nodes at least this deep order moves by evaluation, shallower ones
    /// by pattern priors (1-11, default 3).
    pub eval_ordering_depth: u8,
    /// Seconds per move (0-600, default 0 = no limit, #20).
    pub time_limit_s: f64,
    /// PNS budget for competing live threes (0-1,000,000, default 0 = off;
    /// needs `vcf_depth > 0`).
    pub selective_pns_nodes: u32,
    /// The check of the breakers of the opponent's VCF.
    pub breaker_probes: BreakerProbes,
    /// Static evaluation (default `pattern`).
    pub evaluator: EvaluatorName,
    /// Candidate moves (default `radius`), made at the early and the
    /// midgame radius.
    pub move_generator: MoveGeneratorName,
}

impl Default for AlphaBetaSettings {
    fn default() -> Self {
        Self {
            defence_policy: DefencePolicy::Baseline,
            depth: 4,
            top_candidates: 10,
            vcf_depth: 0,
            qs_vcf_depth: 0,
            threat_ordering: true,
            threat_extensions: 0,
            null_move: NullMove::default(),
            lmr: Lmr::default(),
            early_game: EarlyGame::default(),
            max_candidates: 20,
            futility_margin: 1500,
            eval_ordering_depth: 3,
            time_limit_s: 0.0,
            selective_pns_nodes: 0,
            breaker_probes: BreakerProbes::default(),
            evaluator: EvaluatorName::default(),
            move_generator: MoveGeneratorName::default(),
        }
    }
}

/// Null-move pruning: a node that still fails high after passing the turn
/// is cut.
///
/// `enabled` is a flag instead of an `Option` around the group, because
/// Python accepts and reports the other values also when it is off. The
/// same holds for [`Lmr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NullMove {
    /// `null_move_pruning` (default false).
    pub enabled: bool,
    /// `null_move_reduction`: depth reduction of the search after the pass
    /// (1-4, default 2).
    pub reduction: u8,
}

impl Default for NullMove {
    fn default() -> Self {
        Self {
            enabled: false,
            reduction: 2,
        }
    }
}

/// Late move reductions: moves late in the order are searched one ply
/// shallower first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lmr {
    /// `lmr` (default false).
    pub enabled: bool,
    /// `lmr_threshold`: move index from which moves are reduced after the
    /// early game (2-10, default 3).
    pub threshold: usize,
    /// `lmr_min_depth`: smallest depth that reduces moves after the early
    /// game (2-10, default 3; 2 in the early game).
    pub min_depth: u8,
}

impl Default for Lmr {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold: 3,
            min_depth: 3,
        }
    }
}

/// What the search does differently while the board holds few stones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EarlyGame {
    /// `early_game_radius`: candidate radius (1-2, default 1).
    pub radius: usize,
    /// `early_game_threshold`: stone count up to which the game is early
    /// (2-15, default 6).
    pub max_stones: usize,
    /// `early_game_max_candidates`: branching cap (5-20, default 10).
    pub max_candidates: usize,
    /// `early_game_lmr_threshold`: [`Lmr::threshold`] in the early game
    /// (1-10, default 2).
    pub lmr_threshold: usize,
    /// `early_game_futility_margin`: futility margin (200-1500, default
    /// 800).
    pub futility_margin: i64,
}

impl Default for EarlyGame {
    fn default() -> Self {
        Self {
            radius: 1,
            max_stones: 6,
            max_candidates: 10,
            lmr_threshold: 2,
            futility_margin: 800,
        }
    }
}

/// How the breakers of the opponent's VCF are checked for leaving another
/// forced win.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakerProbes {
    /// `vcf_breaker_pns_nodes`: PNS budget per probe (0-1,000,000, default
    /// 0 = no probes).
    pub pns_nodes: u32,
    /// `vcf_breaker_time_s`: time cap of the probes or comparison in
    /// seconds (0.1-60, default 2.0).
    pub time_s: f64,
    /// `probe_threads`: threads of the probes (1-64, default 1).
    pub threads: u8,
}

impl Default for BreakerProbes {
    fn default() -> Self {
        Self {
            pns_nodes: 0,
            time_s: 2.0,
            threads: 1,
        }
    }
}

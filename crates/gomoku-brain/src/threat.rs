//! The `threat` brain: forced wins by threats, then alpha-beta.
//!
//! Port of `gomoku_brain/threat.py` at Python `9581dce` (#32, #66). A decision
//! runs Python's steps in Python's order and stops at the first that
//! decides:
//!
//! 1. an immediate win, else a block of the opponent's;
//! 2. our VCF (Victory by Continuous Fours);
//! 3. our proof-number search (PNS) or VCT (Victory by Continuous Threats);
//! 4. the opponent's VCF: break it ([`ThreatSearch::classify_vcf_breakers`],
//!    then [`compare_breakers`] or probes of the breakers);
//! 5. the opponent's PNS or VCT, when it has the material for one: probe the
//!    candidate replies, then a constrained alpha-beta search
//!    ([`AlphaBetaBrain::search_defence`]) or the attack square;
//! 6. the opponent's fork cells;
//!
//! and otherwise asks the [`AlphaBetaBrain`] fallback on the remaining
//! time ([`AlphaBetaBrain::search_on_budget`]), with [`emergency_move`] as
//! the last resort.
//!
//! With `time_limit_s` the tactical steps stop 10% of the limit early, so
//! the fallback keeps time. If they are cut off, a short check of the
//! opponent's VCF on that time comes before the fallback (#66). Each step's
//! searches keep Python's budgets and clock reads, so on a counting clock
//! Rust stops on the same read as Python (the parity fixtures check it).
//! With `probe_threads` above 1 the replies to the opponent's forced win are
//! probed in parallel on the real clock (#68), without Python's reserve of
//! up to 30 ms for garbage collection pauses.
//! With `defence_search_time_s` above 0 the replies of steps 4 and 5 are not
//! probed in the order of their static evaluation alone: the fallback
//! searches them first, and its choice is probed first (#113, Rust only).
//! Not ported: diagnostics and Logfire.

use std::collections::HashSet;
use std::mem;
use std::sync::atomic::AtomicBool;

use gomoku_core::{Board, Move, Player, SearchBoard, Stone};

use crate::alphabeta::{AlphaBetaBrain, DefencePolicy, emergency_move};
use crate::alphabeta_ordering::{ScoringTimeout, scored_moves};
use crate::alphabeta_settings::AlphaBetaSettings;
use crate::candidates::radius;
use crate::decision_path::{Choice, Decide, DecisionPath, PathSlot, unless_cancelled};
use crate::defence::{DefenceLimits, compare_breakers};
use crate::error::BrainError;
use crate::evaluate::find_fork_cells;
use crate::pns::{PnsLimits, PnsStatus, attack_cells, pns_threat_status};
use crate::probe::{Verdict, probe_in_order, probe_in_parallel};
use crate::search::{check_depth, check_side};
use crate::search_budget::{Clock, SearchBudget, SearchTimeout, monotonic_clock};
use crate::search_state::SearchState;
use crate::threat_detect::{
    Immediate, count_distinct_three_cells, find_four_threats, find_three_threats,
    has_any_four_threat, probe_immediate,
};
use crate::threat_search::{BreakerTimeout, ThreatCache, ThreatSearch};
use crate::threat_space::ThreatSpace;

/// Share of `time_limit_s` kept for the fallback (Python's `_FALLBACK_RESERVE`).
const FALLBACK_RESERVE: f64 = 0.1;

/// Most seconds of the reserve spent on the opponent's VCF after a tactical
/// timeout; at most half of the time left (Python's `choose_move`).
const RESERVED_DEFENCE_MAX_S: f64 = 0.1;

/// Share of `pns_time_s` for each PNS probe of a reply
/// (`_OPP_PNS_TIME_FRACTION`); the node share is half too (`pns_nodes / 2`).
const OPPONENT_PNS_TIME_FRACTION: f64 = 0.5;

/// Radius of the candidate replies (`_CANDIDATE_RADIUS`).
const CANDIDATE_RADIUS: usize = 2;

/// Node limit of the short screening probes of the attack squares.
const SCREEN_NODES: usize = 2_000;

/// Node cap of the PNS that checks a fork alternative.
const FORK_PNS_NODES: usize = 60_000;

/// Share of the fork budget for the constrained search of alternatives.
const FORK_SEARCH_SHARE: f64 = 0.6;

/// Most of the tactical time left that the search of the replies may take
/// (`defence_search_time_s`); the probes after it keep the rest.
const DEFENCE_SEARCH_SHARE: f64 = 1.0 / 3.0;

/// Most of the tactical time left after that search that the probe of the
/// reply it prefers may take under a time limit; the other replies get the
/// rest.
const PREFERRED_PROBE_SHARE: f64 = 0.5;

/// Share of `time_limit_s` that bounds our own PNS under combined pressure.
const OWN_PNS_PRESSURE_SHARE: f64 = 0.4;

/// Which search follows our VCF (Python's `threat_search`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThreatSearchKind {
    /// Proof-number search (`"pns"`, the default).
    #[default]
    Pns,
    /// Depth-limited VCT (`"vct"`).
    Vct,
}

impl ThreatSearchKind {
    /// The name in `gomoku.toml`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pns => "pns",
            Self::Vct => "vct",
        }
    }

    /// The kind called `name`, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Pns, Self::Vct]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// Threats an attacker may force with (Python's `ThreatAttackSettings`,
/// `[brains.<alias>.threats.own]` and `.opponent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per pydantic field of the settings table"
)]
pub struct ThreatAttack {
    /// Fours (default on). Off: no VCF; PNS and VCT attack with threes only.
    pub fours: bool,
    /// Split fours (`XXX_X`, `XX_XX`) count as fours (default on).
    pub split_fours: bool,
    /// Threes (default on). Off: PNS and VCT attack with fours only.
    pub threes: bool,
    /// Split threes (`_XX_X_`) count as threes (default off).
    pub split_threes: bool,
}

impl Default for ThreatAttack {
    fn default() -> Self {
        Self {
            fours: true,
            split_fours: true,
            threes: true,
            split_threes: false,
        }
    }
}

/// The defender's replies inside the searches (Python's
/// `ThreatDefenceSettings`, `[brains.<alias>.threats.defence]`). Turning
/// one off makes proofs unsound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per pydantic field of the settings table"
)]
pub struct ThreatDefence {
    /// Block the attacker's four (default on).
    pub block_fours: bool,
    /// Block the attacker's three (default on).
    pub block_threes: bool,
    /// The defender's own fours as replies (default on).
    pub counter_fours: bool,
    /// Split fours count as counter-fours (default on).
    pub split_counter_fours: bool,
    /// The defender's own threes as replies, in PNS (default on).
    pub counter_threes: bool,
    /// Split threes count as counter-threes (default off).
    pub split_counter_threes: bool,
    /// Cells that defuse a threat of an unblockable four, in PNS (default on).
    pub unblockable_four_defences: bool,
}

impl Default for ThreatDefence {
    fn default() -> Self {
        Self {
            block_fours: true,
            block_threes: true,
            counter_fours: true,
            split_counter_fours: true,
            counter_threes: true,
            split_counter_threes: false,
            unblockable_four_defences: true,
        }
    }
}

/// How fork cells are found (Python's `ThreatForkSettings`,
/// `[brains.<alias>.threats.forks]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ThreatForks {
    /// Count split threes and fours as fork lines (default off).
    pub split: bool,
}

/// The threat spaces of the searches (Python's `ThreatSearchSettings`,
/// `[brains.<alias>.threats]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ThreatSpaces {
    /// Our attack threats.
    pub own: ThreatAttack,
    /// The opponent's attack threats (steps 4-6 and the reply probes).
    pub opponent: ThreatAttack,
    /// The defender's replies, in both searches.
    pub defence: ThreatDefence,
    /// The fork-cell rule.
    pub forks: ThreatForks,
}

impl ThreatSpaces {
    /// The space of our searches: our attack threats with the defence.
    #[must_use]
    pub fn own_space(&self) -> ThreatSpace {
        self.space(self.own)
    }

    /// The space of the opponent's searches.
    #[must_use]
    pub fn opponent_space(&self) -> ThreatSpace {
        self.space(self.opponent)
    }

    fn space(&self, attack: ThreatAttack) -> ThreatSpace {
        let d = self.defence;
        ThreatSpace {
            fours: attack.fours,
            split_fours: attack.split_fours,
            threes: attack.threes,
            split_threes: attack.split_threes,
            block_fours: d.block_fours,
            block_threes: d.block_threes,
            counter_fours: d.counter_fours,
            split_counter_fours: d.split_counter_fours,
            counter_threes: d.counter_threes,
            split_counter_threes: d.split_counter_threes,
            unblockable_four_defences: d.unblockable_four_defences,
        }
    }
}

/// Settings of the `threat` brain (Python's `ThreatBrainSettings`).
///
/// [`resolve_spec`](crate::resolve_spec) validates a `gomoku.toml` table
/// with Python's ranges; values set in code are not checked, except that an
/// invalid fallback depth makes [`ThreatBrain::choose`] fail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreatSettings {
    /// Policy that ranks the breakers of the opponent's VCF (default
    /// `baseline`; the others only with PNS and more than one breaker).
    pub defence_policy: DefencePolicy,
    /// Fallback depth when there is no `fallback` table (1-10, default 4).
    pub depth: u8,
    /// VCF depth in plies (1-40, default 20).
    pub vcf_depth: u32,
    /// VCT depth in plies (1-30, default 12).
    pub vct_depth: u32,
    /// The search after our VCF (default PNS).
    pub threat_search: ThreatSearchKind,
    /// PNS node limit (1,000-10,000,000, default 10,000).
    pub pns_nodes: usize,
    /// Seconds for the whole decision, fallback included (0-600; 0, the
    /// default, means no limit).
    pub time_limit_s: f64,
    /// Seconds for each PNS stage and for the reply probes (0.1-60,
    /// default 5).
    pub pns_time_s: f64,
    /// Seconds for the fallback's search of our replies to the opponent's
    /// forced win (0-60; 0, the default, means no search). The reply it
    /// prefers is probed first; a reply shown to lose is still not played.
    /// Under a time limit the search gets at most a third of the time left
    /// for the tactical steps, and that probe half of the rest. Against a
    /// win by fours it runs only with the `baseline` `defence_policy`: the
    /// others choose the reply themselves. Rust only (#113).
    pub defence_search_time_s: f64,
    /// Threads that probe our replies to the opponent's forced win (1-64,
    /// default 1). More threads give the same move, sooner, unless a time
    /// limit, `pns_time_s` included, cuts the probes off.
    pub probe_threads: u8,
    /// The threat spaces.
    pub threats: ThreatSpaces,
    /// The fallback's settings (`[brains.<alias>.fallback]`); `None` means
    /// the default settings at `depth`.
    pub fallback: Option<AlphaBetaSettings>,
}

impl Default for ThreatSettings {
    fn default() -> Self {
        Self {
            defence_policy: DefencePolicy::Baseline,
            depth: 4,
            vcf_depth: 20,
            vct_depth: 12,
            threat_search: ThreatSearchKind::Pns,
            pns_nodes: 10_000,
            time_limit_s: 0.0,
            pns_time_s: 5.0,
            defence_search_time_s: 0.0,
            probe_threads: 1,
            threats: ThreatSpaces::default(),
            fallback: None,
        }
    }
}

impl ThreatSettings {
    /// The settings of the alpha-beta fallback: the `fallback` table, else
    /// the defaults at `depth`.
    ///
    /// Python builds the fallback from only the keys set in its table, so
    /// that a table without `depth` keeps the top-level `depth`. Python's
    /// `resolve_brain` (every `gomoku.toml` alias and the CLI) passes the
    /// table's full `model_dump()`, in which `depth` is always set; this
    /// method follows that path: a table without `depth` plays at 4.
    #[must_use]
    pub fn fallback_settings(&self) -> AlphaBetaSettings {
        self.fallback.unwrap_or(AlphaBetaSettings {
            depth: self.depth,
            ..AlphaBetaSettings::default()
        })
    }
}

/// The `threat` brain (Python's `ThreatBrain`); see the module docs.
///
/// # Examples
///
/// ```
/// use gomoku_brain::{ThreatBrain, ThreatSettings};
/// use gomoku_core::{Board, Move, Stone};
///
/// // Black has an open three on row 7: an open four wins.
/// let mut board = Board::new(15)?;
/// for col in 5..8 {
///     board = board.place_stone(Move::new(7, col), Stone::Black)?;
/// }
/// board = board.place_stone(Move::new(0, 0), Stone::White)?;
/// board = board.place_stone(Move::new(0, 2), Stone::White)?;
/// let brain = ThreatBrain::new(ThreatSettings::default());
/// let mv = brain.choose(&board, Stone::Black)?;
/// assert!(mv == Move::new(7, 4) || mv == Move::new(7, 8));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct ThreatBrain {
    settings: ThreatSettings,
    own_space: ThreatSpace,
    opponent_space: ThreatSpace,
    fallback: AlphaBetaBrain,
}

impl ThreatBrain {
    /// A brain with `settings`.
    #[must_use]
    pub fn new(settings: ThreatSettings) -> Self {
        Self {
            settings,
            own_space: settings.threats.own_space(),
            opponent_space: settings.threats.opponent_space(),
            fallback: AlphaBetaBrain::new(settings.fallback_settings()),
        }
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &ThreatSettings {
        &self.settings
    }

    /// The move chosen for `stone` on `board`, with `time_limit_s` kept on
    /// a monotonic clock.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty;
    /// [`BrainError::InvalidSetting`] (field `fallback.depth`, or `depth`
    /// without a `fallback` table) when the fallback depth is outside 1-10,
    /// before any search.
    ///
    /// # Panics
    ///
    /// When the fallback's move generator breaks its contract (see
    /// [`AlphaBetaBrain::search`]).
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        self.decide_move(board, stone).map(|choice| choice.mv)
    }

    /// [`choose`](Self::choose) with the stage that chose the move
    /// (Python's `decision_path`).
    ///
    /// # Errors
    ///
    /// As [`choose`](Self::choose).
    ///
    /// # Panics
    ///
    /// As [`choose`](Self::choose).
    pub fn decide_move(&self, board: &Board, stone: Stone) -> Result<Choice, BrainError> {
        let clock = monotonic_clock();
        self.decide_with_clock(board, stone, &clock)
    }

    /// [`choose`](Self::choose) with the time kept on `clock` (seconds,
    /// never decreasing), which Python reads at the same places. The PNS
    /// stages (`pns_time_s`) read it also when `time_limit_s` is 0, so a
    /// counting clock makes every decision reproducible.
    ///
    /// # Errors
    ///
    /// As [`choose`](Self::choose).
    ///
    /// # Panics
    ///
    /// As [`choose`](Self::choose).
    pub fn choose_with_clock(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
    ) -> Result<Move, BrainError> {
        self.decide_with_clock(board, stone, clock)
            .map(|choice| choice.mv)
    }

    /// [`choose_with_clock`](Self::choose_with_clock) with the stage that
    /// chose the move. The path is written where Python writes it, into
    /// one slot per move that the fallback `alphabeta` shares: a tactical
    /// stage's path; `vcf_aware_search` only if the fallback inside the
    /// defence wrote none, and always for a breaker found after a tactical
    /// timeout; `threat_timeout` and `threat_fallback_timeout` for the
    /// emergency moves; the fallback's own path (`alphabeta` if it wrote
    /// none), replaced by `threat_reserved_fallback` when a tactical stage
    /// ran out of time.
    ///
    /// # Errors
    ///
    /// As [`choose`](Self::choose).
    ///
    /// # Panics
    ///
    /// As [`choose`](Self::choose).
    pub fn decide_with_clock(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
    ) -> Result<Choice, BrainError> {
        self.decide_until(board, stone, clock, None)
    }

    /// [`decide_with_clock`](Self::decide_with_clock), ended early by
    /// `cancel`, then with any result.
    fn decide_until(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Choice, BrainError> {
        let opponent = check_side(board, stone)?;
        // Python's models reject such settings when they are built; checking
        // here keeps every path (also the defence searches) failing alike.
        check_depth(self.settings.fallback_settings().depth).map_err(|err| match err {
            BrainError::InvalidSetting { reason, .. } => BrainError::InvalidSetting {
                field: if self.settings.fallback.is_some() {
                    "fallback.depth"
                } else {
                    "depth"
                }
                .to_owned(),
                reason,
            },
            other => other,
        })?;
        let limit = self.settings.time_limit_s;
        let parent = SearchBudget::start(limit, clock).cancelled_by(cancel);
        let tactics = if limit == 0.0 {
            parent
        } else {
            parent.shortened(limit * FALLBACK_RESERVE)
        };
        let mut decision = Decision {
            brain: self,
            board,
            stone,
            opponent,
            state: SearchState::from_board(board, stone),
            opponent_state: SearchState::from_board(board, opponent),
            vcf_cache: ThreatCache::new(),
            tactics,
            parent,
            path: PathSlot::default(),
        };
        let outcome = decision.run();
        debug_assert!(
            decision.state.zobrist() == SearchState::from_board(board, stone).zobrist()
                && decision.opponent_state.zobrist()
                    == SearchState::from_board(board, opponent).zobrist()
                && decision.state.ply() == 0
                && decision.opponent_state.ply() == 0,
            "the tactics must restore both search states"
        );
        let mut path = decision.path;
        let chose = |mv, path: PathSlot| Choice {
            mv,
            path: path.get(),
        };
        match outcome {
            Ok(Some(mv)) => return Ok(chose(mv, path)),
            Ok(None) | Err(Interrupt::Timeout) => {}
            Err(Interrupt::Failed(err)) => return Err(err),
        }
        let interrupted = tactics.expired();
        let emergency = |path: &mut PathSlot, stage| {
            let mv = emergency_move(board, stone).ok_or(BrainError::NoMove)?;
            path.set(stage);
            Ok(chose(mv, *path))
        };
        if parent.expired() {
            return emergency(&mut path, DecisionPath::ThreatTimeout);
        }
        if interrupted && self.settings.vcf_depth > 0 {
            // Our own search can use up the tactical time before the
            // opponent's VCF is checked.
            let guard = parent.child(RESERVED_DEFENCE_MAX_S.min(parent.remaining() / 2.0));
            if let Some(mv) = self.reserved_defence(board, stone, opponent, guard) {
                path.set(DecisionPath::VcfAwareSearch);
                return Ok(chose(mv, path));
            }
        }
        match self.fallback_move(board, stone, parent, &mut path) {
            Ok(mv) => {
                path.set_if_empty(DecisionPath::Alphabeta);
                if interrupted {
                    path.set(DecisionPath::ThreatReservedFallback);
                }
                Ok(chose(mv, path))
            }
            Err(Interrupt::Timeout) => emergency(&mut path, DecisionPath::ThreatFallbackTimeout),
            Err(Interrupt::Failed(err)) => Err(err),
        }
    }

    /// A breaker of the opponent's VCF, found on the time kept for the
    /// fallback (Python's `_reserved_defence`): the first durable one, else
    /// the first; when `budget` runs out during the classification, the
    /// breaker confirmed so far. `None` without a VCF, without a breaker or
    /// when the VCF search itself runs out of time.
    ///
    /// The caches start empty, as in Python: results of the interrupted
    /// steps would change where the clock is read.
    fn reserved_defence(
        &self,
        board: &Board,
        stone: Stone,
        opponent: Stone,
        budget: SearchBudget<'_>,
    ) -> Option<Move> {
        let depth = self.settings.vcf_depth;
        let space = &self.opponent_space;
        budget.checkpoint().ok()?;
        let mut search = ThreatSearch::new(budget);
        let mut state = SearchState::from_board(board, opponent);
        search.vcf(&mut state, opponent, depth, space).ok()??;
        budget.checkpoint().ok()?;
        let mut state = SearchState::from_board(board, stone);
        let candidates = radius(&state, CANDIDATE_RADIUS);
        match search.classify_vcf_breakers(&mut state, &candidates, stone, depth, space) {
            Ok(breakers) => breakers.durable.first().or(breakers.all.first()).copied(),
            Err(BreakerTimeout { confirmed }) => confirmed,
        }
    }

    /// The fallback's move on `budget` (Python's `_fallback_move`); the
    /// fallback writes its decision path into `path`.
    fn fallback_move(
        &self,
        board: &Board,
        stone: Stone,
        budget: SearchBudget<'_>,
        path: &mut PathSlot,
    ) -> Result<Move, Interrupt> {
        budget.checkpoint()?;
        match self
            .fallback
            .search_on_budget_into(board, stone, budget, path)
        {
            Ok(outcome) => Ok(outcome.best_move),
            Err(BrainError::Timeout) => Err(Interrupt::Timeout),
            Err(err) => Err(Interrupt::Failed(err)),
        }
    }
}

impl Player for ThreatBrain {
    fn name(&self) -> &'static str {
        "threat"
    }

    /// # Panics
    ///
    /// When the board is full, `stone` is empty or the fallback depth is
    /// invalid: [`Player::get_move`] is only called with a free cell and a
    /// side to move, on a brain built with valid settings.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("threat called outside its contract: {err}"),
        }
    }
}

impl Decide for ThreatBrain {
    /// The move of [`decide_move`](ThreatBrain::decide_move).
    ///
    /// # Panics
    ///
    /// As [`Player::get_move`].
    fn decide(&mut self, board: &Board, stone: Stone) -> Choice {
        match self.decide_move(board, stone) {
            Ok(choice) => choice,
            Err(err) => panic!("threat called outside its contract: {err}"),
        }
    }

    fn decide_unless_cancelled(
        &mut self,
        board: &Board,
        stone: Stone,
        cancel: &AtomicBool,
    ) -> Option<Choice> {
        let clock = monotonic_clock();
        let found = self.decide_until(board, stone, &clock, Some(cancel));
        unless_cancelled("threat", cancel, found)
    }
}

/// Why a step did not decide.
#[derive(Debug)]
enum Interrupt {
    /// The budget ran out (Python's `SearchTimeout`).
    Timeout,
    /// The fallback could not search (invalid settings).
    Failed(BrainError),
}

impl From<SearchTimeout> for Interrupt {
    fn from(_: SearchTimeout) -> Self {
        Self::Timeout
    }
}

/// One decision (Python's `_search_move` and its helpers): the positions
/// of both sides, the VCF results shared by every search of the decision,
/// and the budgets.
struct Decision<'a, 'c> {
    brain: &'a ThreatBrain,
    board: &'a Board,
    stone: Stone,
    opponent: Stone,
    /// The position with us to move.
    state: SearchState,
    /// The position with the opponent to move (the cache keys include the
    /// side to move).
    opponent_state: SearchState,
    vcf_cache: ThreatCache,
    /// The budget of the tactical steps.
    tactics: SearchBudget<'c>,
    /// The budget of the whole move.
    parent: SearchBudget<'c>,
    /// The move's decision path (Python's `diag.decision_path`).
    path: PathSlot,
}

/// What a reply probe needs besides its search (Python's closure `probe`).
#[derive(Clone, Copy)]
struct ProbeShape {
    opponent: Stone,
    space: ThreatSpace,
    vcf_depth: u32,
    vct_depth: u32,
    kind: ThreatSearchKind,
    pns_time_s: f64,
}

impl ProbeShape {
    /// Does the opponent keep a forced win after our reply `after`? The
    /// budget is `search`'s.
    fn probe(
        self,
        search: &mut ThreatSearch<'_>,
        after: &mut SearchState,
        nodes: usize,
    ) -> Result<Verdict, SearchTimeout> {
        if search
            .vcf(after, self.opponent, self.vcf_depth, &self.space)?
            .is_some()
        {
            return Ok(Verdict::Lost);
        }
        let worker = search.budget();
        worker.checkpoint()?;
        match self.kind {
            ThreatSearchKind::Pns => {
                let remaining = worker.remaining();
                let limits = PnsLimits {
                    max_nodes: nodes,
                    max_time_s: (self.pns_time_s * OPPONENT_PNS_TIME_FRACTION).min(remaining),
                    vcf_depth: self.vcf_depth,
                    check_root_counterattacks: true,
                };
                let status = pns_threat_status(after, self.opponent, &limits, &self.space, worker);
                Ok(Verdict::from_pns(status))
            }
            ThreatSearchKind::Vct => {
                let found = search.vct(after, self.opponent, self.vct_depth, &self.space)?;
                Ok(if found.is_some() {
                    Verdict::Lost
                } else {
                    Verdict::NoWinInScope
                })
            }
        }
    }
}

impl<'c> Decision<'_, 'c> {
    fn settings(&self) -> &ThreatSettings {
        &self.brain.settings
    }

    /// A search on `budget` with the decision's VCF results and fresh VCT
    /// results; give it back with [`Self::restore`].
    fn search(&mut self, budget: SearchBudget<'c>) -> ThreatSearch<'c> {
        let mut search = ThreatSearch::new(budget);
        search.vcf_cache = mem::take(&mut self.vcf_cache);
        search
    }

    fn restore(&mut self, search: ThreatSearch<'_>) {
        self.vcf_cache = search.vcf_cache;
    }

    /// Steps 1-6 (Python's `_search_move`); `None` leaves the move to the
    /// fallback.
    fn run(&mut self) -> Result<Option<Move>, Interrupt> {
        let (stone, opponent) = (self.stone, self.opponent);
        let s = *self.settings();
        let (own, theirs) = (self.brain.own_space, self.brain.opponent_space);

        if let Some(immediate) = probe_immediate(&self.state, stone) {
            self.path.set(match immediate {
                Immediate::Win(_) => DecisionPath::ImmediateWin,
                Immediate::Block(_) => DecisionPath::BlockImmediateWin,
            });
            return Ok(Some(immediate.mv()));
        }
        self.tactics.checkpoint()?;

        let mut search = self.search(self.tactics);
        let found = search.vcf(&mut self.state, stone, s.vcf_depth, &own);
        self.restore(search);
        if let Some(mv) = found? {
            return Ok(Some(self.decided(mv, DecisionPath::VcfWin)));
        }

        match s.threat_search {
            ThreatSearchKind::Pns => {
                let limits = PnsLimits {
                    max_nodes: s.pns_nodes,
                    max_time_s: self.own_pns_time(),
                    ..PnsLimits::default()
                };
                let status = pns_threat_status(&mut self.state, stone, &limits, &own, self.tactics);
                if let PnsStatus::Proved(mv) = status {
                    return Ok(Some(self.decided(mv, DecisionPath::PnsWin)));
                }
            }
            ThreatSearchKind::Vct => {
                let mut search = self.search(self.tactics);
                let found = search.vct(&mut self.state, stone, s.vct_depth, &own);
                self.restore(search);
                if let Some(mv) = found? {
                    return Ok(Some(self.decided(mv, DecisionPath::VctWin)));
                }
            }
        }

        self.tactics.checkpoint()?;
        let mut search = self.search(self.tactics);
        let found = search.vcf(&mut self.opponent_state, opponent, s.vcf_depth, &theirs);
        self.restore(search);
        if let Some(attack) = found? {
            let mv = self.vcf_aware(attack)?;
            // A path the fallback wrote inside the defence stays.
            self.path.set_if_empty(DecisionPath::VcfAwareSearch);
            return Ok(Some(mv));
        }

        if let Some(mv) = self.check_opponent_vct()? {
            return Ok(Some(self.decided(mv, DecisionPath::VctAwareSearch)));
        }

        self.tactics.checkpoint()?;
        let forks = find_fork_cells(&self.state, opponent, s.threats.forks.split);
        let Some(block) = self.block_fork(&forks) else {
            return Ok(None);
        };
        if s.defence_policy == DefencePolicy::Constrained && !self.tactics.expired() {
            // An unfinished alternative cannot displace the completed block.
            let budget = self.tactics.child(s.pns_time_s);
            let mv = self.rank_fork(&forks, block, budget);
            return Ok(Some(self.decided(mv, DecisionPath::BlockFork)));
        }
        Ok(Some(self.decided(block, DecisionPath::BlockFork)))
    }

    /// `mv`, chosen by the stage `path` (Python's `diag.decision_path = path`).
    fn decided(&mut self, mv: Move, path: DecisionPath) -> Move {
        self.path.set(path);
        mv
    }

    /// The time of our own PNS (Python's `_own_pns_time`): under a time
    /// limit, when the opponent has a four and two threes and we have at
    /// most one forcing pair, at most 40% of the limit.
    fn own_pns_time(&self) -> f64 {
        let s = self.settings();
        let limit = s.pns_time_s;
        let space = self.brain.opponent_space;
        if s.time_limit_s == 0.0 || !(space.fours && space.threes) {
            return limit;
        }
        if !has_any_four_threat(&self.state, self.opponent, space.split_fours) {
            return limit;
        }
        if count_distinct_three_cells(&self.state, self.opponent, 2, space.split_threes) < 2 {
            return limit;
        }
        let own = self.brain.own_space;
        if own.fours {
            // Either end of the same line can give the same pair in reverse.
            let mut pairs: HashSet<[Move; 2]> = HashSet::new();
            for (attack, block) in find_four_threats(&self.state, self.stone, own.split_fours) {
                let Some(block) = block else {
                    return limit;
                };
                pairs.insert(if attack <= block {
                    [attack, block]
                } else {
                    [block, attack]
                });
                if pairs.len() > 1 {
                    return limit;
                }
            }
        }
        limit.min(s.time_limit_s * OWN_PNS_PRESSURE_SHARE)
    }

    /// Step 5 (Python's `_check_opponent_vct`): if the opponent has the
    /// material (a four, or two threes) and its PNS or VCT wins, answer it.
    fn check_opponent_vct(&mut self) -> Result<Option<Move>, Interrupt> {
        let s = *self.settings();
        let space = self.brain.opponent_space;
        let opponent = self.opponent;
        let has_four = space.fours && has_any_four_threat(&self.state, opponent, space.split_fours);
        let threes = if space.threes {
            count_distinct_three_cells(&self.state, opponent, 2, space.split_threes)
        } else {
            0
        };
        if !has_four && threes < 2 {
            return Ok(None);
        }
        let threat = match s.threat_search {
            ThreatSearchKind::Pns => {
                let limits = PnsLimits {
                    max_nodes: s.pns_nodes,
                    max_time_s: s.pns_time_s,
                    ..PnsLimits::default()
                };
                let status = pns_threat_status(
                    &mut self.opponent_state,
                    opponent,
                    &limits,
                    &space,
                    self.tactics,
                );
                // Only a proof triggers the defence.
                let PnsStatus::Proved(mv) = status else {
                    return Ok(None);
                };
                mv
            }
            ThreatSearchKind::Vct => {
                let mut search = self.search(self.tactics);
                let found = search.vct(&mut self.opponent_state, opponent, s.vct_depth, &space);
                self.restore(search);
                let Some(mv) = found? else {
                    return Ok(None);
                };
                mv
            }
        };
        self.vct_aware(threat).map(Some)
    }

    /// The reply to an opponent's PNS or VCT win starting at `attack`
    /// (Python's `_vct_aware_search`).
    fn vct_aware(&mut self, attack: Move) -> Result<Move, Interrupt> {
        let stone = self.stone;
        let candidates = radius(&self.state, CANDIDATE_RADIUS);
        let mut scored = match scored_moves(&mut self.state, &candidates, stone, self.tactics) {
            Ok(scored) => scored,
            Err(ScoringTimeout { .. }) if self.board.is_valid_move(attack) => return Ok(attack),
            Err(ScoringTimeout { .. }) => return Err(Interrupt::Timeout),
        };
        if let Some(mv) = self.search_replies(&mut scored) {
            return Ok(mv);
        }
        let mut eligible = Vec::new();
        let (safe, mut unproven) = self.probe_breakers(&scored, true, Some(&mut eligible));
        if let Some(mv) = safe {
            return Ok(mv);
        }
        if !eligible.is_empty() && unproven.is_none() && !eligible.contains(&attack) {
            // Even the attack square was refuted. Keep an untested alternative.
            unproven = eligible.first().copied();
        }
        if let Some(provisional) = unproven {
            if !eligible.is_empty() && !self.parent.expired() {
                // The provisional reply first: search_defence returns it if
                // no iteration completes in the remaining time.
                let fallback = &self.brain.fallback;
                let moves: Vec<Move> = std::iter::once(provisional)
                    .chain(eligible.iter().copied().filter(|&m| m != provisional))
                    .take(fallback.settings().max_candidates)
                    .collect();
                return Ok(fallback
                    .search_defence(self.board, stone, &moves, self.parent)
                    .unwrap_or(provisional));
            }
            return Ok(provisional);
        }
        if self.board.is_valid_move(attack) {
            return Ok(attack);
        }
        self.brain
            .fallback_move(self.board, stone, self.tactics, &mut self.path)
    }

    /// The fallback's search of the `scored` replies for
    /// `defence_search_time_s`. Without a time limit the reply it prefers
    /// moves to the front, to be probed first. Under one it is probed here,
    /// on at most half of the tactical time left, so that a slow probe of it
    /// leaves time for the others in their own order: a safe one is returned
    /// to be played, one that loses is left out.
    ///
    /// Nothing changes when the setting is 0, there is no choice, no iteration
    /// completes in time, or the search prefers the reply that is first
    /// anyway: a probe of it that is cut off here would start again later and
    /// take the time of the others.
    fn search_replies(&mut self, scored: &mut Vec<(i64, Move)>) -> Option<Move> {
        let s = *self.settings();
        if s.defence_search_time_s <= 0.0 || scored.len() < 2 {
            return None;
        }
        let fallback = &self.brain.fallback;
        let moves: Vec<Move> = scored
            .iter()
            .map(|&(_, mv)| mv)
            .take(fallback.settings().max_candidates)
            .collect();
        let most = self.tactics.remaining() * DEFENCE_SEARCH_SHARE;
        let budget = self.tactics.child(s.defence_search_time_s.min(most));
        let preferred = fallback.search_defence(self.board, self.stone, &moves, budget)?;
        let at = scored.iter().position(|&(_, mv)| mv == preferred)?;
        if s.time_limit_s == 0.0 || at == 0 {
            scored[..=at].rotate_right(1);
            return None;
        }
        let half = self.tactics.remaining() * PREFERRED_PROBE_SHARE;
        let stage = self.tactics.child(half.min(s.pns_time_s));
        let shape = self.probe_shape();
        let mut search = self.search(stage);
        let mut verdict = Ok(Verdict::Unproven);
        if self.state.make(preferred, self.stone).is_ok() {
            verdict = shape.probe(&mut search, &mut self.state, s.pns_nodes / 2);
            self.state.unmake();
        }
        self.restore(search);
        match verdict {
            Ok(Verdict::NoWinInScope) => return Some(preferred),
            Ok(Verdict::Lost) => {
                scored.remove(at);
            }
            Ok(Verdict::Unproven) | Err(SearchTimeout) => {}
        }
        None
    }

    /// The probe of a reply with this brain's settings.
    fn probe_shape(&self) -> ProbeShape {
        let s = self.settings();
        ProbeShape {
            opponent: self.opponent,
            space: self.brain.opponent_space,
            vcf_depth: s.vcf_depth,
            vct_depth: s.vct_depth,
            kind: s.threat_search,
            pns_time_s: s.pns_time_s,
        }
    }

    /// Probe the scored replies, in their order, for the opponent's forced win
    /// (Python's `_probe_breakers`): the first reply after which it has
    /// none in its threat space, and the best whose probe ran out of time.
    ///
    /// With `screen` (and a time limit, PNS and more than 2,000 probe
    /// nodes), short probes of the opponent's attack squares come first.
    /// `eligible` receives, after a timeout under a time limit, the replies
    /// not shown to lose.
    fn probe_breakers(
        &mut self,
        scored: &[(i64, Move)],
        screen: bool,
        eligible: Option<&mut Vec<Move>>,
    ) -> (Option<Move>, Option<Move>) {
        let s = *self.settings();
        let stone = self.stone;
        let stage = self.tactics.child(s.pns_time_s);
        if stage.expired() {
            return (None, None);
        }
        let nodes = s.pns_nodes / 2;
        let shape = self.probe_shape();
        // VCT results shared by the probes: replies transpose heavily.
        let mut vct_cache = ThreatCache::new();
        let mut moves: Vec<Move> = scored.iter().map(|&(_, mv)| mv).collect();

        let mut pending: Vec<Move> = Vec::new();
        if screen
            && s.time_limit_s != 0.0
            && s.threat_search == ThreatSearchKind::Pns
            && nodes > SCREEN_NODES
        {
            let quick = stage.child(stage.remaining() / 2.0);
            let cells = attack_cells(&self.state, self.opponent, &shape.space);
            let mut search = self.search(quick);
            search.vct_cache = mem::take(&mut vct_cache);
            let mut lost: Vec<Move> = Vec::new();
            let mut found = None;
            for &mv in &moves {
                if quick.expired() {
                    break;
                }
                if !cells.contains(&mv) || self.state.make(mv, stone).is_err() {
                    continue;
                }
                let verdict = shape.probe(&mut search, &mut self.state, SCREEN_NODES);
                self.state.unmake();
                match verdict {
                    Err(SearchTimeout) => break,
                    Ok(Verdict::NoWinInScope) => {
                        found = Some(mv);
                        break;
                    }
                    Ok(Verdict::Lost) => lost.push(mv),
                    Ok(Verdict::Unproven) => pending.push(mv),
                }
            }
            vct_cache = mem::take(&mut search.vct_cache);
            self.restore(search);
            if found.is_some() {
                return (found, None);
            }
            moves.retain(|mv| !lost.contains(mv));
        }

        let threads = usize::from(s.probe_threads);
        let result = if threads > 1 && moves.len() > 1 {
            // Each thread goes on from the VCF results so far. Which results
            // a probe finds stored changes its time, not its verdict.
            let known = &self.vcf_cache;
            probe_in_parallel(&self.state, stone, &moves, stage, threads, || {
                let mut caches = (known.clone(), ThreatCache::new());
                move |after: &mut SearchState, budget: SearchBudget<'_>| {
                    let mut search = ThreatSearch::new(budget);
                    (search.vcf_cache, search.vct_cache) = mem::take(&mut caches);
                    let verdict = shape.probe(&mut search, after, nodes);
                    caches = (search.vcf_cache, search.vct_cache);
                    verdict
                }
            })
        } else {
            let mut search = self.search(stage);
            search.vct_cache = vct_cache;
            let result = probe_in_order(&mut self.state, stone, &moves, stage, |after| {
                shape.probe(&mut search, after, nodes)
            });
            self.restore(search);
            result
        };
        if let Some(mv) = result.no_win_in_scope {
            return (Some(mv), result.unproven);
        }
        if let Some(eligible) = eligible
            && result.timed_out
            && s.time_limit_s != 0.0
        {
            // Screen losses were removed above; leave out deep losses too.
            eligible.extend(moves.iter().filter(|mv| !result.lost.contains(mv)));
        }
        // An interrupted probe can leave gaps: keep a short UNKNOWN unless
        // its own deep probe showed a loss.
        if result.unproven.is_none()
            && let Some(&mv) = moves
                .iter()
                .find(|mv| pending.contains(mv) && !result.lost.contains(mv))
        {
            return (None, Some(mv));
        }
        (None, result.unproven)
    }

    /// The fork cell to block (Python's `_block_fork`): the only one, or
    /// the best scored for us.
    fn block_fork(&mut self, forks: &[Move]) -> Option<Move> {
        match forks {
            [] => None,
            [only] => Some(*only),
            [first, ..] => match scored_moves(&mut self.state, forks, self.stone, self.tactics) {
                Ok(scored) => scored.first().map(|&(_, mv)| mv),
                Err(ScoringTimeout { best }) => Some(best.unwrap_or(*first)),
            },
        }
    }

    /// With the `constrained` policy, a counter-attack instead of the fork
    /// block, if a constrained search prefers one and the opponent's PNS
    /// then disproves its win (Python's `_rank_fork`).
    fn rank_fork(&mut self, forks: &[Move], block: Move, budget: SearchBudget<'_>) -> Move {
        let s = *self.settings();
        let stone = self.stone;
        let fours = find_four_threats(&self.state, stone, true);
        let threes = find_three_threats(&self.state, stone, true);
        let mut options: Vec<Move> = Vec::new();
        let all = std::iter::once(block)
            .chain(forks.iter().copied())
            .chain(fours.iter().map(|&(mv, _)| mv))
            .chain(threes.iter().map(|(mv, _)| *mv));
        for mv in all {
            if !options.contains(&mv) {
                options.push(mv);
            }
        }
        let share = budget.child(FORK_SEARCH_SHARE * budget.remaining());
        let candidate = self
            .brain
            .fallback
            .search_defence(self.board, stone, &options, share)
            .unwrap_or(block);
        if candidate == block || budget.expired() {
            return block;
        }
        let Ok(after) = self.board.place_stone(candidate, stone) else {
            return block;
        };
        let mut after = SearchState::from_board(&after, self.opponent);
        let limits = PnsLimits {
            max_nodes: FORK_PNS_NODES.min(s.pns_nodes),
            max_time_s: budget.remaining(),
            vcf_depth: s.vcf_depth,
            check_root_counterattacks: true,
        };
        let status = pns_threat_status(
            &mut after,
            self.opponent,
            &limits,
            &self.brain.opponent_space,
            budget,
        );
        if status == PnsStatus::Disproved {
            candidate
        } else {
            block
        }
    }

    /// The reply to an opponent's VCF starting at `attack` (Python's
    /// `_vcf_aware_search`): a breaker, durable ones preferred, chosen by
    /// the defence policy or by probes; the attack square without one.
    fn vcf_aware(&mut self, attack: Move) -> Result<Move, Interrupt> {
        let s = *self.settings();
        let stone = self.stone;
        let space = self.brain.opponent_space;
        let candidates = radius(&self.state, CANDIDATE_RADIUS);
        let mut search = self.search(self.tactics);
        let classified =
            search.classify_vcf_breakers(&mut self.state, &candidates, stone, s.vcf_depth, &space);
        self.restore(search);
        let breakers = match classified {
            Ok(breakers) => breakers,
            Err(BreakerTimeout { confirmed }) => return Ok(confirmed.unwrap_or(attack)),
        };
        let Some(&first) = breakers.all.first() else {
            if self.board.is_valid_move(attack) {
                return Ok(attack);
            }
            return self
                .brain
                .fallback_move(self.board, stone, self.tactics, &mut self.path);
        };
        let effective = if breakers.durable.is_empty() {
            &breakers.all
        } else {
            &breakers.durable
        };
        let preferred = effective.first().copied().unwrap_or(first);

        if s.defence_policy != DefencePolicy::Baseline
            && breakers.all.len() > 1
            && s.threat_search == ThreatSearchKind::Pns
        {
            let limits = DefenceLimits {
                nodes: s.pns_nodes / 2,
                space,
                vcf_depth: s.vcf_depth,
                counterattacks: true,
            };
            let (fallback, board) = (&self.brain.fallback, self.board);
            let stage = self.tactics.child(s.pns_time_s);
            let rank = |moves: &[Move], budget: SearchBudget<'_>| {
                fallback
                    .search_defence(board, stone, moves, budget)
                    .or_else(|| moves.first().copied())
                    .unwrap_or(preferred)
            };
            let chosen = compare_breakers(
                &mut self.state,
                stone,
                &breakers,
                stage,
                s.defence_policy,
                &limits,
                rank,
            );
            return Ok(chosen.unwrap_or(preferred));
        }

        if effective.len() == 1 {
            return Ok(preferred);
        }
        let mut scored = match scored_moves(&mut self.state, effective, stone, self.tactics) {
            Ok(scored) => scored,
            Err(ScoringTimeout { best }) => return Ok(best.unwrap_or(preferred)),
        };
        if let Some(mv) = self.search_replies(&mut scored) {
            return Ok(mv);
        }
        let (safe, unproven) = self.probe_breakers(&scored, false, None);
        Ok(safe
            .or(unproven)
            .or_else(|| scored.first().map(|&(_, mv)| mv))
            .unwrap_or(preferred))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn board(size: usize, stones: &[(u8, u8, Stone)]) -> Board {
        stones
            .iter()
            .fold(Board::new(size).expect("size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("free cell")
            })
    }

    #[test]
    fn a_full_board_or_an_empty_stone_has_no_move() {
        let brain = ThreatBrain::new(ThreatSettings::default());
        let empty = Board::new(9).expect("size");
        assert_eq!(brain.choose(&empty, Stone::Empty), Err(BrainError::NoMove));
        let mut full = Board::new(5).expect("size");
        for r in 0..5 {
            for c in 0..5 {
                let stone = if (r + c / 2) % 2 == 0 {
                    Stone::Black
                } else {
                    Stone::White
                };
                full = full.place_stone(Move::new(r, c), stone).expect("free");
            }
        }
        assert_eq!(brain.choose(&full, Stone::Black), Err(BrainError::NoMove));
    }

    #[test]
    fn an_immediate_win_comes_first_then_a_block() {
        let brain = ThreatBrain::new(ThreatSettings::default());
        // Black has four on row 4, White four on row 6.
        let mut stones: Vec<(u8, u8, Stone)> = (2..6).map(|c| (4, c, Stone::Black)).collect();
        stones.extend((2..6).map(|c| (6, c, Stone::White)));
        let both = board(15, &stones);
        let win = brain.choose(&both, Stone::Black).expect("a move");
        assert!(win == Move::new(4, 1) || win == Move::new(4, 6), "{win:?}");
        // Without Black's four, Black must block White's.
        let only_white = board(15, &stones[4..]);
        let block = brain.choose(&only_white, Stone::Black).expect("a move");
        assert!(
            block == Move::new(6, 1) || block == Move::new(6, 6),
            "{block:?}"
        );
    }

    #[test]
    fn a_quiet_position_falls_back_to_alphabeta() {
        let settings = ThreatSettings {
            depth: 2,
            ..ThreatSettings::default()
        };
        let quiet = board(
            15,
            &[
                (7, 7, Stone::Black),
                (7, 8, Stone::White),
                (8, 8, Stone::Black),
            ],
        );
        let fallback = AlphaBetaBrain::new(settings.fallback_settings())
            .choose(&quiet, Stone::White)
            .expect("a move");
        assert_eq!(
            ThreatBrain::new(settings).choose(&quiet, Stone::White),
            Ok(fallback)
        );
    }

    #[test]
    fn the_tactics_stop_before_the_whole_limit() {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let parent = SearchBudget::start(10.0, &clock); // read 1: deadline 11
        let tactics = parent.shortened(10.0 * FALLBACK_RESERVE);
        assert_eq!(tactics.deadline(), Some(10.0));
        assert_eq!(reads.get(), 1, "shortening reads no clock");
    }

    #[test]
    fn a_spent_budget_gives_the_emergency_move() {
        // One read of budget: every step and the fallback time out.
        let settings = ThreatSettings {
            time_limit_s: 1.0,
            ..ThreatSettings::default()
        };
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let quiet = board(15, &[(7, 7, Stone::Black)]);
        let mv = ThreatBrain::new(settings)
            .choose_with_clock(&quiet, Stone::White, &clock)
            .expect("a move");
        assert_eq!(Some(mv), emergency_move(&quiet, Stone::White));
    }

    #[test]
    fn an_invalid_fallback_depth_is_an_error_before_any_search() {
        let settings = ThreatSettings {
            fallback: Some(AlphaBetaSettings {
                depth: 0,
                ..AlphaBetaSettings::default()
            }),
            ..ThreatSettings::default()
        };
        let brain = ThreatBrain::new(settings);
        let quiet = board(15, &[(7, 7, Stone::Black), (7, 8, Stone::White)]);
        // Also when an immediate win would end the decision before the
        // fallback (or a defence search) runs.
        let win = board(
            15,
            &(2..6).map(|c| (4, c, Stone::Black)).collect::<Vec<_>>(),
        );
        for position in [&quiet, &win] {
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                0.0
            };
            assert!(matches!(
                brain.choose_with_clock(position, Stone::Black, &clock),
                Err(BrainError::InvalidSetting { field, .. }) if field == "fallback.depth"
            ));
            assert_eq!(reads.get(), 0);
        }
        // Without a fallback table the top-level depth is the fallback's.
        let top = ThreatBrain::new(ThreatSettings {
            depth: 11,
            ..ThreatSettings::default()
        });
        assert!(matches!(
            top.choose(&quiet, Stone::Black),
            Err(BrainError::InvalidSetting { field, .. }) if field == "depth"
        ));
    }

    #[test]
    fn the_spaces_merge_attack_and_defence() {
        let mut spaces = ThreatSpaces::default();
        assert_eq!(spaces.own_space(), ThreatSpace::default());
        spaces.own.split_threes = true;
        spaces.defence.counter_threes = false;
        let own = spaces.own_space();
        assert!(own.split_threes && !own.counter_threes);
        let opponent = spaces.opponent_space();
        assert!(!opponent.split_threes && !opponent.counter_threes);
    }

    #[test]
    fn the_search_kind_names_round_trip() {
        for kind in [ThreatSearchKind::Pns, ThreatSearchKind::Vct] {
            assert_eq!(ThreatSearchKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(ThreatSearchKind::from_name("VCT"), None);
        assert_eq!(ThreatBrain::new(ThreatSettings::default()).name(), "threat");
    }
}

//! The `alphabeta` brain: the search core of Python's `AlphaBetaBrain`.
//!
//! Port of `gomoku_brain/alphabeta.py`: opening book, the root stages of
//! [`crate::alphabeta_root`] (with `vcf_depth > 0`), then iterative
//! deepening with aspiration windows over a negamax
//! alpha-beta search with a transposition table, null-move pruning, late
//! move reductions, futility pruning, threat extensions, killer and history
//! move ordering, and quiescence at the leaves. With the same settings it
//! chooses Python's moves (`docs/PARITY.md`).
//!
//! With `time_limit_s > 0` the search checks a [`SearchBudget`] where
//! Python does (#20): when it runs out, the move of the last completed
//! iteration is played, or the emergency move if none completed.
//!
//! The registry validates its settings (`registry.rs`, #19); the VCF and
//! PNS features came with #33, the file opening book waits for #34.

use std::collections::HashMap;

use gomoku_core::{Board, BoardView, Move, Player, SearchBoard, Stone};

use crate::alphabeta_ordering::{
    check_win, find_urgent_move, is_four_threat_move, is_three_threat_move, makes_four_threat_move,
    own_four_moves, split_threats,
};
use crate::alphabeta_quiescence::{
    INFINITY, MAX_QS_DEPTH, MAX_QS_FORCED_PLIES, QuiesceCtx, WIN, quiesce,
};
use crate::alphabeta_root::{RootVcfLimits, root_vcf, selective_pns};
use crate::decision_path::{Choice, Decide, DecisionPath, PathSlot};
use crate::error::BrainError;
use crate::opening::{deduplicate_by_symmetry, lookup_opening_book};
use crate::priors::compute_priors;
use crate::search::{SearchOutcome, check_depth, check_side};
use crate::search_budget::{Clock, SearchBudget, SearchTimeout, monotonic_clock};
use crate::search_state::SearchState;
use crate::strategies::{
    Evaluator, EvaluatorName, MoveGenerator, MoveGeneratorName, PatternEvaluator, RadiusGenerator,
};
use crate::threat_detect::find_winning_move;
use crate::zobrist::{Bound, TranspositionTable};

/// Killer moves kept per depth (Python's `_KILLER_SLOTS`).
const KILLER_SLOTS: usize = 2;

/// Half-width of the aspiration window (Python's `_ASPIRATION_WINDOW`).
const ASPIRATION_WINDOW: i64 = 50;

/// Scores at least this large (absolute) are wins or losses, searched with
/// a full window.
const ASPIRATION_LIMIT: u64 = 90_000;

/// Candidate radius after the early game (Python's `_MIDGAME_RADIUS`).
pub const MIDGAME_RADIUS: usize = 2;

/// Stone counts up to which candidates are reduced by board symmetry.
const SYMMETRY_MAX_STONES: usize = 8;

/// Transposition table capacity per generation, as in Python.
const TT_ENTRIES: usize = 500_000;

/// How the root VCF check picks a defence (Python's `DefencePolicy`).
///
/// Used by the root VCF pre-check ([`crate::alphabeta_root::root_vcf`])
/// and by the `threat` brain's reply to the opponent's VCF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DefencePolicy {
    /// `baseline` (default).
    #[default]
    Baseline,
    /// `adaptive`.
    Adaptive,
    /// `constrained`.
    Constrained,
    /// `fixed`.
    Fixed,
}

impl DefencePolicy {
    /// Every policy, in Python's order.
    pub const ALL: [Self; 4] = [
        Self::Baseline,
        Self::Adaptive,
        Self::Constrained,
        Self::Fixed,
    ];

    /// Python's name of the policy.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Adaptive => "adaptive",
            Self::Constrained => "constrained",
            Self::Fixed => "fixed",
        }
    }

    /// The policy called `name`, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// Settings of the `alphabeta` brain: Python's `AlphaBetaBrainSettings`,
/// with Python's defaults.
///
/// The search uses every field but `top_candidates` (diagnostics). Python's
/// `opening_book` path is not stored: only its default `""` is accepted
/// (#34).
///
/// The fields are public; [`crate::resolve_spec`] checks Python's ranges.
/// Out-of-range values set in code do not panic; [`AlphaBetaBrain::search`]
/// rejects a depth outside 1-10.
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
    /// Null-move pruning (default false).
    pub null_move_pruning: bool,
    /// Depth reduction of the null-move search (1-4, default 2).
    pub null_move_reduction: u8,
    /// Late move reductions (default false).
    pub lmr: bool,
    /// Move index from which late moves are reduced (2-10, default 3).
    pub lmr_threshold: usize,
    /// Smallest depth that reduces late moves after the early game (2-10,
    /// default 3; 2 in the early game).
    pub lmr_min_depth: u8,
    /// Candidate radius in the early game (1-2, default 1).
    pub early_game_radius: usize,
    /// Stone count up to which the game is early (2-15, default 6).
    pub early_game_threshold: usize,
    /// Branching cap in the early game (5-20, default 10).
    pub early_game_max_candidates: usize,
    /// [`lmr_threshold`](Self::lmr_threshold) in the early game (1-10,
    /// default 2).
    pub early_game_lmr_threshold: usize,
    /// Futility margin in the early game (200-1500, default 800).
    pub early_game_futility_margin: i64,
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
    /// PNS budget per VCF breaker probe (0-1,000,000, default 0 = no
    /// probes).
    pub vcf_breaker_pns_nodes: u32,
    /// Time cap of the breaker probes or comparison in seconds (0.1-60,
    /// default 2.0).
    pub vcf_breaker_time_s: f64,
    /// Threads of the breaker probes (1-64, default 1).
    pub probe_threads: u8,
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
            null_move_pruning: false,
            null_move_reduction: 2,
            lmr: false,
            lmr_threshold: 3,
            lmr_min_depth: 3,
            early_game_radius: 1,
            early_game_threshold: 6,
            early_game_max_candidates: 10,
            early_game_lmr_threshold: 2,
            early_game_futility_margin: 800,
            max_candidates: 20,
            futility_margin: 1500,
            eval_ordering_depth: 3,
            time_limit_s: 0.0,
            selective_pns_nodes: 0,
            vcf_breaker_pns_nodes: 0,
            vcf_breaker_time_s: 2.0,
            probe_threads: 1,
            evaluator: EvaluatorName::default(),
            move_generator: MoveGeneratorName::default(),
        }
    }
}

/// Alpha-beta search with Python's `alphabeta` enhancements.
///
/// `E` scores positions; `midgame` and `early` generate the candidates
/// after and during the early game (Python makes its generator at radius
/// 2 and at `early_game_radius`).
///
/// # Examples
///
/// ```
/// use gomoku_brain::{AlphaBetaBrain, AlphaBetaSettings};
/// use gomoku_core::{Board, Move, Stone};
///
/// let brain = AlphaBetaBrain::new(AlphaBetaSettings { depth: 2, ..AlphaBetaSettings::default() });
/// let board = Board::new(15)?.place_stone(Move::new(7, 7), Stone::Black)?;
/// // The opening book answers the centre diagonally.
/// assert_eq!(brain.choose(&board, Stone::White)?, Move::new(6, 6));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct AlphaBetaBrain<E = PatternEvaluator, G = RadiusGenerator> {
    settings: AlphaBetaSettings,
    evaluator: E,
    midgame: G,
    early: G,
}

impl AlphaBetaBrain {
    /// A brain with the strategies `settings` names.
    #[must_use]
    pub fn new(settings: AlphaBetaSettings) -> Self {
        let generator = |radius| match settings.move_generator {
            MoveGeneratorName::Radius => RadiusGenerator::new(radius),
        };
        Self {
            settings,
            evaluator: settings.evaluator.evaluator(),
            midgame: generator(MIDGAME_RADIUS),
            early: generator(settings.early_game_radius),
        }
    }
}

impl Default for AlphaBetaBrain {
    fn default() -> Self {
        Self::new(AlphaBetaSettings::default())
    }
}

impl<E: Evaluator, G: MoveGenerator> AlphaBetaBrain<E, G> {
    /// A brain with any evaluator and move generators; the strategy names
    /// in `settings` are not used.
    ///
    /// # Errors
    ///
    /// [`BrainError::InvalidSetting`] when `settings.depth` is outside 1-10.
    pub fn with_strategies(
        settings: AlphaBetaSettings,
        evaluator: E,
        midgame: G,
        early: G,
    ) -> Result<Self, BrainError> {
        check_depth(settings.depth)?;
        Ok(Self {
            settings,
            evaluator,
            midgame,
            early,
        })
    }

    /// The settings in use.
    #[must_use]
    pub fn settings(&self) -> &AlphaBetaSettings {
        &self.settings
    }

    /// The evaluator.
    #[must_use]
    pub fn evaluator(&self) -> &E {
        &self.evaluator
    }

    /// The move chosen for `stone` on `board`.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty;
    /// [`BrainError::InvalidSetting`] when the depth is outside 1-10.
    ///
    /// # Panics
    ///
    /// When a move generator breaks its contract by returning a cell that
    /// is occupied or off the board.
    pub fn choose(&self, board: &Board, stone: Stone) -> Result<Move, BrainError> {
        self.search(board, stone).map(|outcome| outcome.best_move)
    }

    /// The move chosen, with the score of the last completed iteration and
    /// the search nodes (Python's `node_count`: calls of the alpha-beta
    /// search, root included, quiescence excluded, the nodes of an
    /// iteration cut by the time limit included). A book move and a move
    /// decided by the root stages ([`crate::alphabeta_root`]) have score
    /// and nodes 0; an emergency move (no iteration completed, or none
    /// found a move) has score 0.
    ///
    /// With `time_limit_s > 0` the limit is kept on a monotonic clock.
    ///
    /// # Errors
    ///
    /// [`BrainError::NoMove`] when the board is full or `stone` is empty;
    /// [`BrainError::InvalidSetting`] when the depth is outside 1-10.
    ///
    /// # Panics
    ///
    /// When a move generator breaks its contract by returning a cell that
    /// is occupied or off the board.
    pub fn search(&self, board: &Board, stone: Stone) -> Result<SearchOutcome, BrainError> {
        let clock = monotonic_clock();
        self.search_with_clock(board, stone, &clock)
    }

    /// [`search`](Self::search) with `time_limit_s` kept on `clock`
    /// (seconds, never decreasing), which Python reads at the same places:
    /// once to start the budget (before the opening book), three times
    /// around the root stages, in the root stages themselves, at every
    /// alpha-beta and quiescence node and for every move the evaluation
    /// ordering scores. A counting clock makes timeouts reproducible. With
    /// `time_limit_s = 0` the clock is read only by the root stages
    /// (`vcf_depth > 0`): the breaker probes and comparison and the
    /// selective PNS run on stages of their own.
    ///
    /// # Errors
    ///
    /// As [`search`](Self::search).
    ///
    /// # Panics
    ///
    /// As [`search`](Self::search).
    pub fn search_with_clock(
        &self,
        board: &Board,
        stone: Stone,
        clock: Clock<'_>,
    ) -> Result<SearchOutcome, BrainError> {
        check_depth(self.settings.depth)?;
        check_side(board, stone)?;
        let budget = SearchBudget::start(self.settings.time_limit_s, clock);
        self.run(board, stone, budget, false, &mut PathSlot::default())
    }

    /// The move chosen on a caller's budget (Python's `choose_move` with
    /// `parent_budget`, used by the `threat` brain for its fallback).
    ///
    /// The search runs on `parent.child(time_limit_s)` when the brain has
    /// a time limit (one clock read), else on `parent` itself. Otherwise it
    /// is [`search_with_clock`](Self::search_with_clock): opening book,
    /// the root stages with their budget checks, iterative deepening.
    ///
    /// Rust's [`SearchBudget::UNLIMITED`] has a clock that never moves, so
    /// a child of it never expires and `time_limit_s` is not kept there
    /// (Python's `UNLIMITED` reads `time.monotonic`); pass
    /// `SearchBudget::start(0.0, &clock)` to keep it.
    ///
    /// # Errors
    ///
    /// [`BrainError::Timeout`] when no iteration found a move on a budget
    /// with a deadline: the caller chooses its own last resort, as Python
    /// re-raises its `SearchTimeout`. Without a deadline the emergency move
    /// is returned instead. Otherwise as [`search`](Self::search).
    ///
    /// # Panics
    ///
    /// As [`search`](Self::search).
    pub fn search_on_budget(
        &self,
        board: &Board,
        stone: Stone,
        parent: SearchBudget<'_>,
    ) -> Result<SearchOutcome, BrainError> {
        self.search_on_budget_into(board, stone, parent, &mut PathSlot::default())
    }

    /// [`search_on_budget`](Self::search_on_budget) writing its decision
    /// path into the caller's `path` (the `threat` brain's fallback writes
    /// into the threat brain's slot, as Python's nested sessions share one
    /// diagnostics record).
    pub(crate) fn search_on_budget_into(
        &self,
        board: &Board,
        stone: Stone,
        parent: SearchBudget<'_>,
        path: &mut PathSlot,
    ) -> Result<SearchOutcome, BrainError> {
        check_depth(self.settings.depth)?;
        check_side(board, stone)?;
        let limit = self.settings.time_limit_s;
        let budget = if limit == 0.0 {
            parent
        } else {
            parent.child(limit)
        };
        self.run(board, stone, budget, true, path)
    }

    /// Iterative deepening over the root moves `moves` only (Python's
    /// `search_defence`): no opening book and no budget checks before it,
    /// and at the root neither the branching cap nor futility pruning.
    /// Below the root the search is unchanged.
    ///
    /// Returns the first move at once when there is only one or `budget`
    /// has expired (one clock read if it has a deadline), and also when no
    /// iteration completes. With `time_limit_s > 0` the search runs on
    /// `budget.child(time_limit_s)`, which, as for
    /// [`search_on_budget`](Self::search_on_budget), never expires on
    /// [`SearchBudget::UNLIMITED`].
    ///
    /// Moves that cannot be played (off the board or occupied) are left
    /// out first; Python's callers never pass one. `None` when no move is
    /// left, `stone` is [`Stone::Empty`] or the depth is outside 1-10
    /// (Python fails there).
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::search_budget::SearchBudget;
    /// use gomoku_brain::{AlphaBetaBrain, AlphaBetaSettings};
    /// use gomoku_core::{Board, Move, Stone};
    ///
    /// // White has four in a row on row 7; only (7, 4) and (7, 9) block it.
    /// let mut board = Board::new(15).unwrap();
    /// for col in 5..9 {
    ///     board = board.place_stone(Move::new(7, col), Stone::White).unwrap();
    /// }
    /// board = board.place_stone(Move::new(7, 4), Stone::Black).unwrap();
    /// let brain = AlphaBetaBrain::new(AlphaBetaSettings { depth: 2, ..AlphaBetaSettings::default() });
    /// let moves = [Move::new(0, 0), Move::new(7, 9)];
    /// let found = brain.search_defence(&board, Stone::Black, &moves, SearchBudget::UNLIMITED);
    /// assert_eq!(found, Some(Move::new(7, 9)));
    /// ```
    #[must_use]
    pub fn search_defence(
        &self,
        board: &Board,
        stone: Stone,
        moves: &[Move],
        budget: SearchBudget<'_>,
    ) -> Option<Move> {
        let moves: Vec<Move> = moves
            .iter()
            .copied()
            .filter(|&mv| board.is_valid_move(mv))
            .collect();
        let first = *moves.first()?;
        if check_depth(self.settings.depth).is_err() || check_side(board, stone).is_err() {
            return None;
        }
        if moves.len() == 1 || budget.expired() {
            return Some(first);
        }
        let limit = self.settings.time_limit_s;
        let budget = if limit == 0.0 {
            budget
        } else {
            budget.child(limit)
        };
        let mut search = Search::new(self, board, stone, budget);
        search.root_moves = Some(moves);
        let found = search.iterate(stone);
        debug_assert!(
            search.state == SearchState::from_board(board, stone),
            "the search restores its board and hash"
        );
        search.state.debug_check_map();
        Some(found.map_or(first, |(mv, _)| mv))
    }

    /// Opening book, the root stages (each after a budget check) and
    /// iterative deepening on `budget`. With `owner_times_out`, a budget with a deadline that ends
    /// before any iteration found a move is [`BrainError::Timeout`];
    /// otherwise the emergency move is played.
    ///
    /// Writes the decision path into `path` where Python writes it, and
    /// returns the slot's value with the move: `opening_book`, the root
    /// stage's path, `alphabeta` for the main search if the slot is still
    /// empty, `alphabeta` for the emergency move.
    fn run(
        &self,
        board: &Board,
        stone: Stone,
        budget: SearchBudget<'_>,
        owner_times_out: bool,
        path: &mut PathSlot,
    ) -> Result<SearchOutcome, BrainError> {
        let decided = |best_move, path: &mut PathSlot, stage| {
            path.set(stage);
            Ok(SearchOutcome {
                best_move,
                score: 0,
                nodes: 0,
                path: path.get(),
            })
        };
        if let Some(best_move) = lookup_opening_book(board) {
            return decided(best_move, path, DecisionPath::OpeningBook);
        }
        match self.root_stages(board, stone, budget) {
            // Python's `root_vcf` sets its path and the brain then writes
            // `path or "vcf_precheck"`, which keeps it.
            Ok(Some((best_move, stage))) => return decided(best_move, path, stage),
            Ok(None) => {}
            Err(SearchTimeout) => {
                return Self::timed_out(board, stone, budget, owner_times_out, path);
            }
        }
        let mut search = Search::new(self, board, stone, budget);
        let found = search.iterate(stone);
        debug_assert!(
            search.state == SearchState::from_board(board, stone),
            "the search restores its board and hash"
        );
        search.state.debug_check_map();
        let Some((best_move, score)) = found else {
            return Self::timed_out(board, stone, budget, owner_times_out, path).map(|outcome| {
                SearchOutcome {
                    nodes: search.nodes,
                    ..outcome
                }
            });
        };
        path.set_if_empty(DecisionPath::Alphabeta);
        Ok(SearchOutcome {
            best_move,
            score,
            nodes: search.nodes,
            path: path.get(),
        })
    }

    /// Python's stages between the opening book and the main search, each
    /// after a budget check: the root VCF pre-check (`vcf_depth > 0`) and
    /// the selective PNS (also `selective_pns_nodes > 0`). `Some` when one
    /// of them decided the move, with its decision path.
    fn root_stages(
        &self,
        board: &Board,
        stone: Stone,
        budget: SearchBudget<'_>,
    ) -> Result<Option<(Move, DecisionPath)>, SearchTimeout> {
        let s = &self.settings;
        budget.checkpoint()?;
        if s.vcf_depth > 0 {
            let limits = RootVcfLimits {
                vcf_depth: u32::from(s.vcf_depth),
                breaker_nodes: s.vcf_breaker_pns_nodes as usize,
                breaker_time_s: s.vcf_breaker_time_s,
                probe_threads: s.probe_threads,
            };
            let rank = |moves: &[Move], stage: SearchBudget<'_>| {
                self.search_defence(board, stone, moves, stage)
            };
            if let Some(decided) = root_vcf(board, stone, &limits, s.defence_policy, budget, rank)?
            {
                return Ok(Some(decided));
            }
        }
        budget.checkpoint()?;
        if s.vcf_depth > 0
            && s.selective_pns_nodes > 0
            && let Some(mv) = selective_pns(board, stone, s.selective_pns_nodes as usize, budget)
        {
            return Ok(Some((mv, DecisionPath::PnsWin)));
        }
        budget.checkpoint()?;
        Ok(None)
    }

    /// The end of a move whose budget ran out before a move was found: the
    /// owner's timeout when it asked for one and the budget has a deadline,
    /// else the emergency move (path `alphabeta`).
    fn timed_out(
        board: &Board,
        stone: Stone,
        budget: SearchBudget<'_>,
        owner_times_out: bool,
        path: &mut PathSlot,
    ) -> Result<SearchOutcome, BrainError> {
        if owner_times_out && budget.deadline().is_some() {
            return Err(BrainError::Timeout);
        }
        let best_move = emergency_move(board, stone).ok_or(BrainError::NoMove)?;
        path.set(DecisionPath::Alphabeta);
        Ok(SearchOutcome {
            best_move,
            score: 0,
            nodes: 0,
            path: path.get(),
        })
    }

    /// The candidates of a node, reduced by symmetry on a sparse board
    /// (Python's `_generate_candidates`).
    fn candidates(&self, state: &SearchState, stone: Stone, is_early: bool) -> Vec<Move> {
        let generator = if is_early { &self.early } else { &self.midgame };
        let candidates = generator.candidates(state, stone);
        if !candidates.is_empty() && state.stone_count() <= SYMMETRY_MAX_STONES {
            deduplicate_by_symmetry(state, &candidates)
        } else {
            candidates
        }
    }
}

impl<E: Evaluator, G: MoveGenerator> Player for AlphaBetaBrain<E, G> {
    fn name(&self) -> &'static str {
        "alphabeta"
    }

    /// # Panics
    ///
    /// When the board is full, `stone` is empty or the depth is invalid:
    /// [`Player::get_move`] is only called with a free cell and a side to
    /// move, on a brain built with valid settings.
    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self.choose(board, stone) {
            Ok(mv) => mv,
            Err(err) => panic!("alphabeta called outside its contract: {err}"),
        }
    }
}

impl<E: Evaluator, G: MoveGenerator> Decide for AlphaBetaBrain<E, G> {
    /// The move of [`search`](Self::search) with its path.
    ///
    /// # Panics
    ///
    /// As [`Player::get_move`].
    fn decide(&mut self, board: &Board, stone: Stone) -> Choice {
        match self.search(board, stone) {
            Ok(outcome) => Choice {
                mv: outcome.best_move,
                path: outcome.path,
            },
            Err(err) => panic!("alphabeta called outside its contract: {err}"),
        }
    }
}

/// The move when no iteration found one (Python's `_emergency_move`): an
/// immediate win, else the block of the opponent's, else the free cell
/// nearest the centre (the first in row-major order on ties). `None` when
/// the board is full or `stone` is [`Stone::Empty`].
///
/// # Examples
///
/// ```
/// use gomoku_brain::emergency_move;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(15).unwrap();
/// assert_eq!(emergency_move(&board, Stone::Black), Some(Move::new(7, 7)));
/// ```
#[must_use]
pub fn emergency_move(board: &Board, stone: Stone) -> Option<Move> {
    let opponent = stone.opponent()?;
    find_winning_move(board, stone)
        .or_else(|| find_winning_move(board, opponent))
        .or_else(|| {
            let centre = i64::try_from(board.size() / 2).unwrap_or(0);
            let size = u8::try_from(board.size()).unwrap_or(u8::MAX);
            (0..size)
                .flat_map(|r| (0..size).map(move |c| Move::new(r, c)))
                .filter(|&mv| board.is_valid_move(mv))
                .min_by_key(|mv| {
                    let (dr, dc) = (i64::from(mv.row) - centre, i64::from(mv.col) - centre);
                    dr * dr + dc * dc
                })
        })
}

/// History heuristic: `(stone, row, col)` to accumulated cut-off depths².
type History = HashMap<(Stone, u8, u8), i64>;

/// One move's search: the board, tables and counters Python keeps per
/// `_iterative_search`.
struct Search<'b, E: Evaluator, G> {
    brain: &'b AlphaBetaBrain<E, G>,
    budget: SearchBudget<'b>,
    state: SearchState,
    tt: TranspositionTable,
    /// Quiescence context; its evaluation cache is the search's.
    qs: QuiesceCtx<'b, E>,
    history: History,
    /// Killer moves by remaining depth, most recent first; reset per
    /// iteration.
    killers: HashMap<i32, Vec<Move>>,
    nodes: u64,
    /// The root moves of a constrained search (Python's `root_moves`),
    /// else `None`.
    root_moves: Option<Vec<Move>>,
    /// Set before each root call of an iteration and taken by it, so only
    /// the root uses `root_moves`.
    at_root: bool,
}

impl<'b, E: Evaluator, G: MoveGenerator> Search<'b, E, G> {
    fn new(
        brain: &'b AlphaBetaBrain<E, G>,
        board: &Board,
        stone: Stone,
        budget: SearchBudget<'b>,
    ) -> Self {
        let mut state = SearchState::from_board(board, stone);
        // Quiescence asks for threats at every leaf.
        state.track_threats();
        Self {
            brain,
            budget,
            state,
            tt: TranspositionTable::new(TT_ENTRIES),
            qs: QuiesceCtx {
                qs_vcf_depth: u32::from(brain.settings.qs_vcf_depth),
                ..QuiesceCtx::with_budget(&brain.evaluator, budget)
            },
            history: History::new(),
            killers: HashMap::new(),
            nodes: 0,
            root_moves: None,
            at_root: false,
        }
    }

    /// Iterative deepening with aspiration windows: the best move of the
    /// last completed iteration that found one, and the last completed
    /// iteration's score. An iteration cut by the time limit is dropped;
    /// `None` when no completed iteration found a move.
    fn iterate(&mut self, stone: Stone) -> Option<(Move, i64)> {
        let mut best_move = None;
        let mut prev_score: Option<i64> = None;
        for depth in 1..=i32::from(self.brain.settings.depth) {
            self.killers.clear();
            let Ok((score, mv)) = self.iteration(depth, prev_score, stone) else {
                break;
            };
            prev_score = Some(score);
            if mv.is_some() {
                best_move = mv;
            }
            if score >= WIN {
                break;
            }
        }
        best_move.map(|mv| (mv, prev_score.unwrap_or(0)))
    }

    /// One iteration at `depth`: a window around `prev_score`, widened on
    /// failure, or the full window.
    fn iteration(
        &mut self,
        depth: i32,
        prev_score: Option<i64>,
        stone: Stone,
    ) -> Result<(i64, Option<Move>), SearchTimeout> {
        let ext = self.brain.settings.threat_extensions;
        match prev_score {
            Some(prev) if prev.unsigned_abs() < ASPIRATION_LIMIT => {
                let (a, b) = (prev - ASPIRATION_WINDOW, prev + ASPIRATION_WINDOW);
                self.at_root = true;
                let narrow = self.alphabeta(depth, a, b, stone, ext, true)?;
                if narrow.0 <= a || narrow.0 >= b {
                    self.at_root = true;
                    self.alphabeta(depth, -INFINITY, INFINITY, stone, ext, true)
                } else {
                    Ok(narrow)
                }
            }
            _ => {
                self.at_root = true;
                self.alphabeta(depth, -INFINITY, INFINITY, stone, ext, true)
            }
        }
    }

    fn play(&mut self, mv: Move, stone: Stone) {
        self.state
            .make(mv, stone)
            .expect("the move generator returns empty cells on the board");
    }

    fn take_back(&mut self) {
        let undone = self.state.unmake();
        debug_assert!(undone.is_some(), "every take-back follows a play");
    }

    /// Static evaluation of the current position for `stone` to move,
    /// cached by hash.
    fn cached_eval(&mut self, stone: Stone) -> i64 {
        let evaluator = &self.brain.evaluator;
        let state = &self.state;
        *self
            .qs
            .eval_cache
            .entry(state.zobrist())
            .or_insert_with(|| evaluator.evaluate(state, stone))
    }

    fn quiesce(&mut self, alpha: i64, beta: i64, stone: Stone) -> Result<i64, SearchTimeout> {
        quiesce(
            &mut self.state,
            alpha,
            beta,
            stone,
            &mut self.qs,
            MAX_QS_DEPTH,
            MAX_QS_FORCED_PLIES,
        )
    }

    /// Python's `_alphabeta`: the score of the position for `stone` to move
    /// and its best move. Bounds below `-INFINITY` are read as `-INFINITY`.
    /// The node is counted, then the budget checked, like Python; the
    /// state is restored on every return, a timeout included.
    #[allow(
        clippy::too_many_lines,
        reason = "one function, like Python's, keeps the port reviewable side by side"
    )]
    fn alphabeta(
        &mut self,
        depth: i32,
        alpha: i64,
        beta: i64,
        stone: Stone,
        ext_left: u8,
        allow_null: bool,
    ) -> Result<(i64, Option<Move>), SearchTimeout> {
        // Taken first, so no other call (null move, children) sees it.
        let root = std::mem::take(&mut self.at_root);
        self.nodes += 1;
        self.budget.checkpoint()?;
        let settings = self.brain.settings;
        let (mut alpha, mut beta) = (alpha.max(-INFINITY), beta.max(-INFINITY));
        let Some(opponent) = stone.opponent() else {
            return Ok((0, None));
        };
        let zh = self.state.zobrist();

        // Transposition table: a different allowance of extensions can
        // change even the direction of a cutoff.
        let alpha_orig = alpha;
        let entry = self.tt.probe_search(zh);
        let tt_move = entry.and_then(|e| e.best_move);
        if let Some(e) = entry
            && i32::from(e.depth) >= depth
            && e.ext_left == ext_left
        {
            match e.bound {
                Bound::Exact => return Ok((e.score, e.best_move)),
                Bound::Lower => alpha = alpha.max(e.score),
                Bound::Upper => beta = beta.min(e.score),
            }
            if alpha >= beta {
                return Ok((e.score, e.best_move));
            }
        }

        // Null move: pass, and prune if a reduced search still fails high.
        if settings.null_move_pruning
            && allow_null
            && depth >= 3
            && alpha.checked_add(1) == Some(beta)
            && self.state.stone_count() >= 4
            && self.cached_eval(stone) >= beta
        {
            let null_depth = (depth - 1 - i32::from(settings.null_move_reduction)).max(0);
            self.state.pass_turn();
            let null_child = if null_depth <= 0 {
                self.quiesce(-beta, -beta + 1, opponent)
            } else {
                self.alphabeta(null_depth, -beta, -beta + 1, opponent, ext_left, false)
                    .map(|(score, _)| score)
            };
            self.state.pass_turn();
            if -null_child? >= beta {
                return Ok((beta, None));
            }
        }

        let is_early = self.state.stone_count() <= settings.early_game_threshold;
        // A constrained root searches its given moves, uncapped and without
        // futility pruning (Python's `root_moves is not None`).
        let root_moves = if root { self.root_moves.clone() } else { None };
        let constrained = root_moves.is_some();
        let mut candidates =
            root_moves.unwrap_or_else(|| self.brain.candidates(&self.state, stone, is_early));
        if candidates.is_empty() {
            return Ok((0, None));
        }
        let (futility_margin, lmr_threshold, lmr_min_depth, cap) = if is_early {
            (
                settings.early_game_futility_margin,
                settings.early_game_lmr_threshold,
                2,
                settings.early_game_max_candidates,
            )
        } else {
            (
                settings.futility_margin,
                settings.lmr_threshold,
                i32::from(settings.lmr_min_depth),
                settings.max_candidates,
            )
        };

        // An instant win is played, a forced block searched first.
        let mut fours = Vec::new();
        let mut fours_known = false;
        if let Some(urgent) = find_urgent_move(&self.state, &candidates, stone) {
            self.play(urgent, stone);
            let is_win = check_win(&self.state, urgent);
            self.take_back();
            if is_win {
                return Ok((WIN + i64::from(depth), Some(urgent)));
            }
            candidates.retain(|&mv| mv != urgent);
            candidates.insert(0, urgent);
        } else if depth >= i32::from(settings.eval_ordering_depth) {
            candidates = self.order_moves(&candidates, stone, depth, tt_move)?;
        } else {
            fours = own_four_moves(&self.state, &candidates, stone);
            fours_known = true;
            candidates = self.prior_order(&candidates, stone, depth, tt_move, &fours);
        }

        // Branching cap; at prior-ordered nodes the mover's fours survive.
        if !constrained {
            cap_candidates(&mut candidates, cap, &fours);
        }

        let mut best_score = -INFINITY;
        let mut best_move = None;
        let mut futility_eval = None;
        for (i, &mv) in candidates.iter().enumerate() {
            // Futility at the frontier; forcing moves are never skipped.
            let mut four_threat = None;
            if !constrained && depth == 2 && i > 0 {
                let eval = match futility_eval {
                    Some(eval) => eval,
                    None => *futility_eval.insert(self.cached_eval(stone)),
                };
                if eval.saturating_add(futility_margin) <= alpha {
                    let four = is_four_threat_move(&self.state, mv, stone);
                    four_threat = Some(four);
                    if !(four
                        || makes_four_threat_move(&self.state, mv, stone)
                        || is_three_threat_move(&self.state, mv, stone))
                    {
                        continue;
                    }
                }
            }

            // Read before the move: whether it makes a four, split or not.
            let own_four = depth >= 2
                && ext_left > 0
                && if fours_known {
                    fours.contains(&mv)
                } else {
                    makes_four_threat_move(&self.state, mv, stone)
                };

            self.play(mv, stone);
            if check_win(&self.state, mv) {
                self.take_back();
                let score = WIN + i64::from(depth);
                self.tt
                    .store(zh, tt_depth(depth), score, Bound::Exact, Some(mv), ext_left);
                return Ok((score, Some(mv)));
            }

            // Threat extension: a four of the mover's, split or not, and a
            // block of an unbroken four keep the depth. The reduction below
            // spares only `is_threat` moves.
            let mut child_depth = depth - 1;
            let mut child_ext = ext_left;
            let mut is_threat = false;
            if (ext_left > 0 || settings.lmr) && depth >= 2 {
                is_threat =
                    four_threat.unwrap_or_else(|| is_four_threat_move(&self.state, mv, stone));
                if (is_threat || own_four) && ext_left > 0 {
                    child_depth = depth;
                    child_ext = ext_left - 1;
                }
            }
            let is_tactical = is_threat
                || tt_move == Some(mv)
                || self.killers.get(&depth).is_some_and(|k| k.contains(&mv));

            let child = self.child_score(
                depth,
                child_depth,
                (alpha, beta),
                opponent,
                child_ext,
                i,
                (lmr_min_depth, lmr_threshold),
                is_tactical,
            );
            self.take_back();
            let score = child?;

            if score > best_score {
                best_score = score;
                best_move = Some(mv);
            }
            alpha = alpha.max(score);
            if alpha >= beta {
                self.record_killer(depth, mv);
                *self.history.entry((stone, mv.row, mv.col)).or_insert(0) +=
                    i64::from(depth) * i64::from(depth);
                break;
            }
        }

        let bound = if best_score <= alpha_orig {
            Bound::Upper
        } else if best_score >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        self.tt
            .store(zh, tt_depth(depth), best_score, bound, best_move, ext_left);
        Ok((best_score, best_move))
    }

    /// The score of the `i`-th candidate, already played, for the mover
    /// (`opponent` is now to move): quiescence at the frontier, a full window for the first
    /// move, else late move reduction and a zero-window scout (PVS) with
    /// re-searches. The caller takes the move back, also on a timeout.
    #[allow(
        clippy::too_many_arguments,
        reason = "the loop state of Python's `_alphabeta` that this part of it reads"
    )]
    fn child_score(
        &mut self,
        depth: i32,
        child_depth: i32,
        (alpha, beta): (i64, i64),
        opponent: Stone,
        child_ext: u8,
        i: usize,
        (lmr_min_depth, lmr_threshold): (i32, usize),
        is_tactical: bool,
    ) -> Result<i64, SearchTimeout> {
        if depth <= 1 {
            return Ok(-self.quiesce(-beta, -alpha, opponent)?);
        }
        if i == 0 {
            return Ok(-self
                .alphabeta(child_depth, -beta, -alpha, opponent, child_ext, true)?
                .0);
        }
        let settings = self.brain.settings;
        let reduced = settings.lmr && depth >= lmr_min_depth && i >= lmr_threshold && !is_tactical;
        let scout_depth = if reduced {
            (child_depth - 1).max(1)
        } else {
            child_depth
        };
        let mut score = -self
            .alphabeta(scout_depth, -alpha - 1, -alpha, opponent, child_ext, true)?
            .0;
        if reduced && score > alpha {
            score = -self
                .alphabeta(child_depth, -alpha - 1, -alpha, opponent, child_ext, true)?
                .0;
        }
        if alpha < score && score < beta {
            score = -self
                .alphabeta(child_depth, -beta, -score, opponent, child_ext, true)?
                .0;
        }
        Ok(score)
    }

    /// Stores `mv` as a killer at `depth`: most recent first, no
    /// duplicates, [`KILLER_SLOTS`] at most (Python's `_record_killer`).
    fn record_killer(&mut self, depth: i32, mv: Move) {
        let slots = self.killers.entry(depth).or_default();
        if slots.contains(&mv) {
            return;
        }
        slots.insert(0, mv);
        slots.truncate(KILLER_SLOTS);
    }

    /// The TT move and the killers at `depth` that are candidates, in that
    /// order and without repeats, and the other candidates in their order.
    fn promote(
        &self,
        candidates: &[Move],
        depth: i32,
        tt_move: Option<Move>,
    ) -> (Vec<Move>, Vec<Move>) {
        let killers = self.killers.get(&depth).map_or(&[][..], Vec::as_slice);
        let mut promoted = Vec::new();
        for &mv in tt_move.iter().chain(killers) {
            if candidates.contains(&mv) && !promoted.contains(&mv) {
                promoted.push(mv);
            }
        }
        let rest = candidates
            .iter()
            .copied()
            .filter(|mv| !promoted.contains(mv))
            .collect();
        (promoted, rest)
    }

    /// Shallow-node ordering (Python's `_prior_order`): TT move and
    /// killers, then the mover's `fours`, then the rest by descending
    /// pattern prior; ties keep candidate order.
    fn prior_order(
        &self,
        candidates: &[Move],
        stone: Stone,
        depth: i32,
        tt_move: Option<Move>,
        fours: &[Move],
    ) -> Vec<Move> {
        let (mut promoted, rest) = self.promote(candidates, depth, tt_move);
        if rest.is_empty() {
            return promoted;
        }
        let prior = compute_priors(&self.state, &rest, stone);
        let mut order: Vec<usize> = (0..rest.len()).collect();
        order.sort_by(|&i, &j| {
            let not_four = |k: usize| !fours.contains(&rest[k]);
            not_four(i)
                .cmp(&not_four(j))
                .then_with(|| prior[j].total_cmp(&prior[i]))
        });
        promoted.extend(order.into_iter().map(|k| rest[k]));
        promoted
    }

    /// Deep-node ordering (Python's `_order_moves`): TT move and killers,
    /// then threats, then the rest, each tier by descending evaluation
    /// plus history; ties keep candidate order.
    fn order_moves(
        &mut self,
        candidates: &[Move],
        stone: Stone,
        depth: i32,
        tt_move: Option<Move>,
    ) -> Result<Vec<Move>, SearchTimeout> {
        let (mut promoted, rest) = self.promote(candidates, depth, tt_move);
        let (threats, quiet) = if self.brain.settings.threat_ordering {
            split_threats(&self.state, &rest, stone, true)
        } else {
            (Vec::new(), rest)
        };
        for tier in [threats, quiet] {
            let mut scored = Vec::with_capacity(tier.len());
            for mv in tier {
                scored.push((self.score_move(mv, stone)?, mv));
            }
            scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
            promoted.extend(scored.into_iter().map(|(_, mv)| mv));
        }
        Ok(promoted)
    }

    /// The mover's evaluation after `mv` plus its history score. The cache
    /// holds the evaluation for the side to move in the cached position,
    /// here the opponent, so it is negated.
    /// Checks the budget first, like Python's `_score_move`.
    fn score_move(&mut self, mv: Move, stone: Stone) -> Result<i64, SearchTimeout> {
        self.budget.checkpoint()?;
        let opponent = stone.opponent().unwrap_or(Stone::Empty);
        self.play(mv, stone);
        let score = -self.cached_eval(opponent);
        self.take_back();
        Ok(score
            + self
                .history
                .get(&(stone, mv.row, mv.col))
                .copied()
                .unwrap_or(0))
    }
}

/// Keeps the first `cap` candidates and any of `fours` after them
/// (Python's branching cap).
fn cap_candidates(candidates: &mut Vec<Move>, cap: usize, fours: &[Move]) {
    if candidates.len() > cap {
        let late_fours: Vec<Move> = candidates[cap..]
            .iter()
            .copied()
            .filter(|mv| fours.contains(mv))
            .collect();
        candidates.truncate(cap);
        candidates.extend(late_fours);
    }
}

/// A remaining depth as stored in the transposition table.
fn tt_depth(depth: i32) -> u8 {
    u8::try_from(depth.max(0)).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use gomoku_core::Board;

    use super::*;
    use crate::zobrist::hash_board;

    const X: Stone = Stone::Black;
    const O: Stone = Stone::White;

    fn board(stones: &[(u8, u8, Stone)]) -> Board {
        stones
            .iter()
            .fold(Board::new(15).expect("valid size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("empty cell")
            })
    }

    fn settings(depth: u8) -> AlphaBetaSettings {
        AlphaBetaSettings {
            depth,
            ..AlphaBetaSettings::default()
        }
    }

    #[test]
    fn defaults_are_pythons() {
        let s = AlphaBetaSettings::default();
        assert_eq!(s.depth, 4);
        assert!(s.threat_ordering && !s.null_move_pruning && !s.lmr);
        assert_eq!((s.threat_extensions, s.null_move_reduction), (0, 2));
        assert_eq!((s.lmr_threshold, s.lmr_min_depth), (3, 3));
        assert_eq!((s.early_game_radius, s.early_game_threshold), (1, 6));
        assert_eq!(
            (s.early_game_max_candidates, s.early_game_lmr_threshold),
            (10, 2)
        );
        assert_eq!(
            (s.early_game_futility_margin, s.futility_margin),
            (800, 1500)
        );
        assert_eq!((s.max_candidates, s.eval_ordering_depth), (20, 3));
        assert_eq!(s.defence_policy, DefencePolicy::Baseline);
        assert_eq!((s.top_candidates, s.vcf_depth, s.qs_vcf_depth), (10, 0, 0));
        assert_eq!((s.selective_pns_nodes, s.vcf_breaker_pns_nodes), (0, 0));
        assert_eq!((s.time_limit_s, s.vcf_breaker_time_s), (0.0, 2.0));
        assert_eq!(s.probe_threads, 1);
    }

    #[test]
    fn defence_policies_round_trip_by_name() {
        for policy in DefencePolicy::ALL {
            assert_eq!(DefencePolicy::from_name(policy.name()), Some(policy));
        }
        assert_eq!(DefencePolicy::from_name("Baseline"), None);
    }

    #[test]
    fn the_opening_book_answers_without_searching() {
        let brain = AlphaBetaBrain::new(settings(4));
        let b = board(&[(7, 7, X), (6, 6, O)]);
        let outcome = brain.search(&b, X).unwrap();
        assert_eq!(outcome.best_move, Move::new(8, 8));
        assert_eq!(outcome.nodes, 0);
    }

    #[test]
    fn an_instant_win_at_the_root_is_played_at_once() {
        // Black has four in a row open at both ends; White has a four too.
        let b = board(&[
            (3, 3, X),
            (3, 4, X),
            (3, 5, X),
            (3, 6, X),
            (10, 3, O),
            (10, 4, O),
            (10, 5, O),
            (10, 6, O),
            (0, 0, O),
        ]);
        let brain = AlphaBetaBrain::new(settings(4));
        let outcome = brain.search(&b, X).unwrap();
        // The first winning candidate in generator order: (3, 2) before (3, 7).
        assert_eq!(outcome.best_move, Move::new(3, 2));
        assert_eq!(outcome.score, WIN + 1);
        assert_eq!(outcome.nodes, 1, "the depth-1 root returns, the loop stops");
    }

    #[test]
    fn a_forced_block_is_chosen() {
        // White threatens five at (5, 9) only; Black has nothing.
        let b = board(&[
            (5, 5, O),
            (5, 6, O),
            (5, 7, O),
            (5, 8, O),
            (5, 4, X),
            (9, 9, X),
            (11, 2, X),
        ]);
        for depth in 1..=3 {
            let brain = AlphaBetaBrain::new(settings(depth));
            assert_eq!(
                brain.choose(&b, X).unwrap(),
                Move::new(5, 9),
                "depth {depth}"
            );
        }
    }

    #[test]
    fn invalid_depth_and_side_are_errors() {
        let b = board(&[(7, 7, X), (7, 8, O), (9, 9, X), (2, 2, O), (12, 12, X)]);
        assert!(matches!(
            AlphaBetaBrain::new(settings(0)).choose(&b, O),
            Err(BrainError::InvalidSetting { .. })
        ));
        assert!(matches!(
            AlphaBetaBrain::new(settings(11)).choose(&b, O),
            Err(BrainError::InvalidSetting { .. })
        ));
        assert_eq!(
            AlphaBetaBrain::new(settings(2)).choose(&b, Stone::Empty),
            Err(BrainError::NoMove)
        );
        assert!(
            AlphaBetaBrain::with_strategies(
                settings(0),
                PatternEvaluator::pattern(),
                RadiusGenerator::new(2),
                RadiusGenerator::new(1)
            )
            .is_err()
        );
    }

    fn search_on<'b>(
        brain: &'b AlphaBetaBrain,
        b: &Board,
        stone: Stone,
    ) -> Search<'b, PatternEvaluator, RadiusGenerator> {
        Search::new(brain, b, stone, SearchBudget::UNLIMITED)
    }

    #[test]
    fn killers_keep_two_most_recent_first_without_repeats() {
        let brain = AlphaBetaBrain::default();
        let b = board(&[(7, 7, X)]);
        let mut s = search_on(&brain, &b, O);
        let (first, second, third) = (Move::new(1, 1), Move::new(2, 2), Move::new(3, 3));
        s.record_killer(3, first);
        s.record_killer(3, second);
        s.record_killer(3, second);
        assert_eq!(s.killers[&3], [second, first]);
        s.record_killer(3, third);
        assert_eq!(s.killers[&3], [third, second]);
        s.record_killer(2, first);
        assert_eq!(s.killers[&2], [first]);
    }

    #[test]
    fn promotion_puts_tt_move_then_killers_first() {
        let brain = AlphaBetaBrain::default();
        let b = board(&[(7, 7, X)]);
        let mut s = search_on(&brain, &b, O);
        let moves: Vec<Move> = (0..5).map(|c| Move::new(6, c + 5)).collect();
        s.record_killer(2, moves[3]);
        s.record_killer(2, Move::new(0, 0)); // not a candidate
        s.record_killer(2, moves[1]);
        let (promoted, rest) = s.promote(&moves, 2, Some(moves[1]));
        // Killers are [moves[1], (0,0)] after the third record; moves[3] fell out.
        assert_eq!(promoted, [moves[1]]);
        assert_eq!(rest, [moves[0], moves[2], moves[3], moves[4]]);
    }

    #[test]
    fn a_cutoff_records_a_killer_and_history() {
        // A zero window far below any score fails high on the first move.
        let b = board(&[
            (7, 7, X),
            (7, 8, O),
            (8, 8, X),
            (6, 6, O),
            (8, 7, X),
            (9, 9, O),
            (6, 8, X),
            (8, 6, O),
        ]);
        let brain = AlphaBetaBrain::new(settings(3));
        let mut s = search_on(&brain, &b, X);
        let before = s.state.clone();
        let (score, mv) = s
            .alphabeta(2, -90_000, -89_999, X, 0, true)
            .expect("no time limit");
        assert!(score >= -89_999);
        let mv = mv.expect("a move");
        assert_eq!(s.killers[&2], [mv]);
        assert_eq!(s.history[&(X, mv.row, mv.col)], 4);
        assert_eq!(s.state, before, "the search restores its board");
    }

    #[test]
    fn the_null_move_restores_the_hash() {
        let b = board(&[
            (7, 7, X),
            (7, 8, O),
            (8, 8, X),
            (6, 6, O),
            (8, 7, X),
            (9, 9, O),
            (6, 8, X),
            (8, 6, O),
        ]);
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            null_move_pruning: true,
            ..settings(4)
        });
        let mut s = search_on(&brain, &b, X);
        let hash = s.state.zobrist();
        assert_eq!(hash, hash_board(&b, X));
        // A zero window far below the evaluation passes and prunes.
        let (score, mv) = s
            .alphabeta(3, -50_001, -50_000, X, 0, true)
            .expect("no time limit");
        assert_eq!((score, mv), (-50_000, None), "null move cut-off");
        assert_eq!(s.state.zobrist(), hash);
        assert_eq!(s.state.ply(), 0);
        // Without null moves the same window searches a move.
        let mut s = search_on(&brain, &b, X);
        assert!(
            s.alphabeta(3, -50_001, -50_000, X, 0, false)
                .expect("no time limit")
                .1
                .is_some()
        );
    }

    #[test]
    fn a_tt_entry_counts_only_for_the_same_extension_allowance() {
        let b = board(&[(7, 7, X), (7, 8, O), (8, 8, X), (6, 6, O), (9, 9, X)]);
        let brain = AlphaBetaBrain::new(settings(3));
        let fake = Move::new(0, 0);
        let mut s = search_on(&brain, &b, O);
        let zh = s.state.zobrist();
        // An exact entry deep enough to answer, searched with 1 extension left.
        s.tt.store(zh, 9, 12_345, Bound::Exact, Some(fake), 1);
        assert_eq!(
            s.alphabeta(3, -INFINITY, INFINITY, O, 1, true)
                .expect("no time limit"),
            (12_345, Some(fake)),
            "the same allowance uses the entry"
        );
        assert_eq!(s.nodes, 1);
        let (score, mv) = s
            .alphabeta(3, -INFINITY, INFINITY, O, 0, true)
            .expect("no time limit");
        assert_ne!(score, 12_345, "another allowance searches");
        assert_ne!(mv, Some(fake));
        assert!(s.nodes > 2);
    }

    /// A cell by its name, e.g. `H8`.
    fn at(name: &str) -> Move {
        let col = name.as_bytes()[0] - b'A';
        let row: u8 = name[1..].parse().expect("a row number");
        Move::new(row - 1, col)
    }

    /// The board after `moves`, Black first, and the side to move.
    fn game(moves: &str) -> (Board, Stone) {
        let (mut b, mut side) = (Board::new(15).expect("valid size"), X);
        for name in moves.split_whitespace() {
            b = b.place_stone(at(name), side).expect("empty cell");
            side = side.opponent().expect("a player");
        }
        (b, side)
    }

    #[test]
    fn split_four_extensions_show_the_forced_loss() {
        // Python #234: after G6 I7 the mover's two counter-fours (G4, G5)
        // pushed the double three past the horizon. The settings are those
        // of [brains.alphabeta] in gomoku.toml that the main search reads.
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            qs_vcf_depth: 12,
            threat_extensions: 2,
            null_move_pruning: true,
            lmr: true,
            evaluator: EvaluatorName::PatternOpen3,
            ..settings(4)
        });
        let prefix = "H8 G7 I9 H6 F8 I5 I8 J4 K3 G8 G9";
        for (suffix, cell, depth) in [("", "G6", 4), ("G6 I7", "G4", 2), ("G6 I7", "G5", 2)] {
            let (b, side) = game(&format!("{prefix} {suffix}"));
            let mut s = search_on(&brain, &b, side);
            // Only the first move is given: a full window and a fresh table
            // make the score the branch's value, not a scout's bound.
            s.root_moves = Some(vec![at(cell)]);
            s.at_root = true;
            let (score, _) = s
                .alphabeta(depth, -INFINITY, INFINITY, side, 2, true)
                .expect("no time limit");
            assert!(score <= -WIN, "{suffix} {cell}: score {score}");
            let root = s.tt.probe_search(s.state.zobrist()).expect("root entry");
            assert_eq!(root.bound, Bound::Exact, "{suffix} {cell}");
        }
    }

    /// The depth and extensions left that `moves`' last move was searched
    /// with, read from its table entry.
    fn child_search(
        s: &mut Search<'_, PatternEvaluator, RadiusGenerator>,
        moves: &[Move],
        stone: Stone,
        depth: i32,
        ext_left: u8,
    ) -> (u8, u8) {
        s.root_moves = Some(moves.to_vec());
        s.at_root = true;
        // Every score is below this window, so no scout is repeated.
        s.alphabeta(depth, 10 * WIN, 10 * WIN + 1, stone, ext_left, true)
            .expect("no time limit");
        s.play(moves[moves.len() - 1], stone);
        let hash = s.state.zobrist();
        s.take_back();
        let entry = s.tt.probe_search(hash).expect("the child was searched");
        (entry.depth, entry.ext_left)
    }

    #[test]
    fn only_own_fours_and_blocks_of_unbroken_fours_extend() {
        // (White's stones, mover, extensions left, the child's depth and
        // extensions after G4 at depth 2).
        let cases = [
            ("G6 G7 G8", O, 2, (2, 1), "own split four"),
            ("G6 G7 G8", O, 0, (1, 0), "no extensions left"),
            ("G6 G7 G8", X, 2, (1, 2), "the opponent's split four"),
            ("G5 G6 G7", O, 2, (2, 1), "own unbroken four"),
            ("G5 G6 G7", X, 2, (2, 1), "block of an unbroken four"),
            ("E5 H7 I8", O, 2, (1, 2), "quiet move"),
        ];
        // Depth 2 is evaluation-ordered with 1 and prior-ordered with 3.
        for eval_ordering_depth in [1, 3] {
            let brain = AlphaBetaBrain::new(AlphaBetaSettings {
                eval_ordering_depth,
                lmr: true,
                ..settings(2)
            });
            for (stones, mover, ext_left, expected, name) in cases {
                let stones: Vec<_> = stones
                    .split_whitespace()
                    .map(|cell| (at(cell).row, at(cell).col, O))
                    .collect();
                let mut s = search_on(&brain, &board(&stones), mover);
                assert_eq!(
                    child_search(&mut s, &[at("G4")], mover, 2, ext_left),
                    expected,
                    "{name}, eval_ordering_depth {eval_ordering_depth}"
                );
            }
        }
    }

    #[test]
    fn a_split_four_extends_beside_an_urgent_block() {
        // Black's open four wins next move whatever White plays. With a
        // block to search first, the fours are not listed at the
        // prior-ordered node (depth 2 < 3) and G4 must be read from the
        // board: extended, it loses at depth 2 like the block, else at 1.
        let mut stones: Vec<_> = ["G6", "G7", "G8"]
            .map(|cell| (at(cell).row, at(cell).col, O))
            .into();
        stones.extend(["C12", "D12", "E12", "F12"].map(|cell| (at(cell).row, at(cell).col, X)));
        let brain = AlphaBetaBrain::new(settings(2));
        assert_eq!(brain.settings.eval_ordering_depth, 3);
        let mut s = search_on(&brain, &board(&stones), O);
        s.root_moves = Some(vec![at("B12"), at("G4")]);
        s.at_root = true;
        let (score, _) = s
            .alphabeta(2, -INFINITY, INFINITY, O, 2, true)
            .expect("no time limit");
        assert_eq!(score, -(WIN + 2));
    }

    #[test]
    fn an_extended_split_four_is_still_reduced() {
        // Late move reduction spares four-threat moves, not split fours: at
        // depth 3 both keep the depth, and only the split four loses a ply.
        for eval_ordering_depth in [1, 4] {
            let brain = AlphaBetaBrain::new(AlphaBetaSettings {
                eval_ordering_depth,
                lmr: true,
                lmr_threshold: 1,
                early_game_threshold: 0,
                ..settings(3)
            });
            for (stones, expected) in [("G6 G7 G8", (2, 1)), ("G5 G6 G7", (3, 1))] {
                let stones: Vec<_> = stones
                    .split_whitespace()
                    .map(|cell| (at(cell).row, at(cell).col, O))
                    .collect();
                let mut s = search_on(&brain, &board(&stones), O);
                // A killer goes first, so G4 is a late move.
                s.record_killer(3, at("E5"));
                assert_eq!(
                    child_search(&mut s, &[at("E5"), at("G4")], O, 3, 2),
                    expected,
                    "eval_ordering_depth {eval_ordering_depth}"
                );
            }
        }
    }

    #[test]
    fn the_cap_keeps_the_movers_fours() {
        // Black's split three on row 7 makes fours at (7, 4) and (7, 8)..;
        // a cap of 1 still searches every four after the first move.
        let b = board(&[
            (7, 5, X),
            (7, 6, X),
            (7, 7, X),
            (2, 2, O),
            (12, 12, O),
            (2, 12, O),
            (12, 2, O),
        ]);
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            max_candidates: 1,
            eval_ordering_depth: 5,
            ..settings(1)
        });
        let s = search_on(&brain, &b, X);
        let state = s.state.clone();
        let candidates = brain.candidates(&state, X, false);
        let fours = own_four_moves(&state, &candidates, X);
        assert!(fours.len() >= 2, "fours {fours:?}");
        let mut ordered = s.prior_order(&candidates, X, 1, None, &fours);
        let n = fours.len();
        let mut head = ordered[..n].to_vec();
        head.sort_unstable();
        assert_eq!(head, fours, "fours first");
        // The cap of 1 keeps the first move and every later four.
        let first = ordered[0];
        ordered.swap(0, n); // a quiet move first, fours behind the cap
        let quiet = ordered[0];
        cap_candidates(&mut ordered, 1, &fours);
        assert_eq!(ordered[0], quiet);
        let mut kept = ordered[1..].to_vec();
        kept.sort_unstable();
        assert_eq!(kept, fours, "first four was {first:?}");
        // Without fours the cap cuts to one move.
        let mut plain = candidates.clone();
        cap_candidates(&mut plain, 1, &[]);
        assert_eq!(plain, [candidates[0]]);
    }

    #[test]
    fn extreme_windows_do_not_overflow() {
        let b = board(&[(7, 7, X), (7, 8, O), (8, 8, X), (6, 6, O), (9, 9, X)]);
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            lmr: true,
            null_move_pruning: true,
            threat_extensions: 2,
            ..settings(3)
        });
        let mut s = search_on(&brain, &b, O);
        for (a, z) in [
            (i64::MIN, i64::MIN),
            (i64::MAX, i64::MAX),
            (i64::MIN, i64::MAX),
        ] {
            let _ = s.alphabeta(3, a, z, O, 2, true).expect("no time limit");
            assert_eq!(s.state.ply(), 0);
        }
    }

    #[test]
    fn a_second_search_chooses_the_same_move() {
        let b = board(&[(7, 7, X), (7, 8, O), (8, 8, X), (6, 6, O), (9, 9, X)]);
        let brain = AlphaBetaBrain::new(settings(3));
        assert_eq!(brain.search(&b, O), brain.search(&b, O));
    }

    #[test]
    fn the_emergency_move_prefers_wins_blocks_then_the_centre() {
        let b = board(&[(0, 0, X), (0, 1, X), (0, 2, X), (0, 3, X)]);
        assert_eq!(emergency_move(&b, X), Some(Move::new(0, 4)));
        assert_eq!(emergency_move(&b, O), Some(Move::new(0, 4)));
        let b = board(&[(7, 7, X)]);
        assert_eq!(emergency_move(&b, O), Some(Move::new(6, 7)));
        assert_eq!(emergency_move(&b, Stone::Empty), None);
    }

    /// A middle game on 15x15 with threats for both sides.
    fn middle_game() -> Board {
        board(&[
            (7, 7, X),
            (7, 8, O),
            (8, 8, X),
            (6, 6, O),
            (9, 9, X),
            (6, 8, O),
            (8, 6, X),
            (8, 7, O),
            (6, 7, X),
            (5, 8, O),
            (9, 7, X),
        ])
    }

    #[test]
    fn a_timeout_at_any_node_restores_the_board_and_hash() {
        // Null move, LMR and extensions on, so every take-back path runs.
        let all_on = AlphaBetaSettings {
            depth: 4,
            threat_extensions: 2,
            null_move_pruning: true,
            null_move_reduction: 1,
            lmr: true,
            lmr_threshold: 2,
            lmr_min_depth: 2,
            eval_ordering_depth: 2,
            ..AlphaBetaSettings::default()
        };
        let positions = [
            (middle_game(), O),
            (
                board(&[(7, 7, X), (7, 8, O), (8, 8, X), (6, 6, O), (9, 9, X)]),
                O,
            ),
        ];
        for settings in [settings(4), all_on] {
            let brain = AlphaBetaBrain::new(settings);
            for (b, stone) in &positions {
                let start = SearchState::from_board(b, *stone);
                let (mut limit, mut completed) = (1_u32, false);
                while !completed {
                    let reads = std::cell::Cell::new(0_u32);
                    let clock = || {
                        reads.set(reads.get() + 1);
                        f64::from(reads.get())
                    };
                    let budget = SearchBudget::start(f64::from(limit), &clock);
                    let mut search = Search::new(&brain, b, *stone, budget);
                    let found = search.iterate(*stone);
                    assert!(search.state == start, "limit {limit}: state restored");
                    assert_eq!(search.qs.budget.expired(), reads.get() > limit);
                    completed = reads.get() <= limit;
                    if completed {
                        assert!(found.is_some(), "a completed search finds a move");
                    }
                    // Every read up to 300, then sparser.
                    limit += if limit < 300 { 1 } else { limit / 7 };
                }
                assert!(limit > 300, "the sweep reached deep cuts");
            }
        }
    }

    #[test]
    fn the_real_clock_keeps_the_time_limit() {
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            depth: 10,
            time_limit_s: 0.25,
            ..AlphaBetaSettings::default()
        });
        let b = middle_game();
        let start = std::time::Instant::now();
        let outcome = brain.search(&b, O).unwrap();
        let elapsed = start.elapsed().as_secs_f64();
        assert!(
            b.is_valid_move(outcome.best_move),
            "{:?}",
            outcome.best_move
        );
        assert!(elapsed < 0.5, "took {elapsed:.3} s for a 0.25 s limit");
    }

    #[test]
    fn a_timeout_before_any_iteration_plays_the_emergency_move() {
        // A clock reading 0, 1, 2, ... and a 1 s limit: the start reads 0,
        // so the deadline is 1, and the first pre-search checkpoint (reading
        // 1) times out before any node.
        let b = middle_game();
        let reads = std::cell::Cell::new(0_u32);
        let clock = || {
            let now = f64::from(reads.get());
            reads.set(reads.get() + 1);
            now
        };
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            time_limit_s: 1.0,
            ..AlphaBetaSettings::default()
        });
        let outcome = brain.search_with_clock(&b, O, &clock).unwrap();
        assert_eq!(outcome.best_move, emergency_move(&b, O).unwrap());
        assert_eq!((outcome.score, outcome.nodes), (0, 0));
        assert_eq!(
            reads.get(),
            2,
            "the start and the first pre-search checkpoint"
        );
    }

    /// White's four on row 7 (columns 5-8), blocked at (7, 4) by Black, and
    /// a black stone far away: Black to move must block at (7, 9).
    fn four_to_block() -> Board {
        board(&[
            (7, 5, O),
            (7, 6, O),
            (7, 7, O),
            (7, 8, O),
            (7, 4, X),
            (0, 0, X),
        ])
    }

    /// A clock whose n-th read returns `n` and counts the reads.
    fn counting(reads: &std::cell::Cell<u32>) -> impl Fn() -> f64 + '_ {
        || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        }
    }

    #[test]
    fn search_defence_searches_only_the_given_moves() {
        let b = four_to_block();
        let brain = AlphaBetaBrain::new(settings(3));
        let list = [Move::new(14, 14), Move::new(7, 9), Move::new(3, 3)];
        assert_eq!(
            brain.search_defence(&b, X, &list, SearchBudget::UNLIMITED),
            Some(Move::new(7, 9))
        );
        // Without the block in the list, one of the given moves comes back.
        let losing = [Move::new(14, 14), Move::new(3, 3)];
        let found = brain.search_defence(&b, X, &losing, SearchBudget::UNLIMITED);
        assert!(found.is_some_and(|mv| losing.contains(&mv)));
    }

    #[test]
    fn search_defence_returns_the_first_move_without_searching() {
        let b = four_to_block();
        let brain = AlphaBetaBrain::new(settings(3));
        let reads = std::cell::Cell::new(0);
        let clock = counting(&reads);
        // One move: no budget check at all.
        let budget = SearchBudget::start(100.0, &clock); // read 1
        let one = [Move::new(3, 3)];
        assert_eq!(
            brain.search_defence(&b, X, &one, budget),
            Some(Move::new(3, 3))
        );
        assert_eq!(reads.get(), 1);
        // An expired budget: one read, the first move.
        let expired = SearchBudget::start(1.0, &clock); // read 2: deadline 3
        reads.set(3);
        let list = [Move::new(3, 3), Move::new(7, 9)];
        assert_eq!(
            brain.search_defence(&b, X, &list, expired),
            Some(Move::new(3, 3))
        );
        assert_eq!(reads.get(), 4);
    }

    #[test]
    fn search_defence_without_a_playable_move_is_none() {
        let b = four_to_block();
        let brain = AlphaBetaBrain::new(settings(3));
        let unlimited = SearchBudget::UNLIMITED;
        assert_eq!(brain.search_defence(&b, X, &[], unlimited), None);
        let occupied = [Move::new(7, 5), Move::new(20, 20)];
        assert_eq!(brain.search_defence(&b, X, &occupied, unlimited), None);
        assert_eq!(
            brain.search_defence(&b, Stone::Empty, &[Move::new(7, 9)], unlimited),
            None
        );
        // Unplayable moves are left out before the one-move shortcut.
        let mixed = [Move::new(7, 5), Move::new(7, 9)];
        assert_eq!(
            brain.search_defence(&b, X, &mixed, unlimited),
            Some(Move::new(7, 9))
        );
    }

    #[test]
    fn a_timeout_before_the_first_iteration() {
        let b = four_to_block();
        let brain = AlphaBetaBrain::new(settings(3));
        let reads = std::cell::Cell::new(0);
        let clock = counting(&reads);
        // Deadline 1 read after the start: the first precheck times out.
        let parent = SearchBudget::start(1.0, &clock); // read 1: deadline 2
        assert_eq!(
            brain.search_on_budget(&b, X, parent),
            Err(BrainError::Timeout)
        );
        assert_eq!(reads.get(), 2, "the first precheck times out");
        // search_defence returns its first move instead (the first root
        // check is the first read after the expiry test).
        let parent = SearchBudget::start(2.0, &clock); // read 3: deadline 5
        let list = [Move::new(3, 3), Move::new(7, 9)];
        assert_eq!(
            brain.search_defence(&b, X, &list, parent),
            Some(Move::new(3, 3))
        );
        // Read 4 is the expiry test, read 5 the root checkpoint of depth 1.
        assert_eq!(reads.get(), 5);
    }

    #[test]
    fn a_parent_without_a_deadline_never_times_out() {
        let b = four_to_block();
        let brain = AlphaBetaBrain::new(settings(3));
        let reads = std::cell::Cell::new(0);
        let clock = counting(&reads);
        let parent = SearchBudget::start(0.0, &clock);
        let outcome = brain.search_on_budget(&b, X, parent).expect("no deadline");
        assert_eq!(outcome.best_move, Move::new(7, 9));
        assert_eq!(reads.get(), 0, "no deadline: the clock is never read");
        // The brain's own limit becomes a child of the parent: one read.
        let limited = AlphaBetaBrain::new(AlphaBetaSettings {
            time_limit_s: 1e6,
            ..settings(3)
        });
        let outcome = limited
            .search_on_budget(&b, X, parent)
            .expect("a far deadline");
        assert_eq!(outcome.best_move, Move::new(7, 9));
        // One read for the child deadline, three prechecks, one per node.
        let nodes = u32::try_from(outcome.nodes).expect("few nodes");
        assert!(reads.get() >= 1 + 3 + nodes, "reads {}", reads.get());
        // The same position on the brain's own clock gives the same move
        // and nodes.
        let own = brain.search(&b, X).expect("a legal position");
        assert_eq!(
            (own.best_move, own.nodes),
            (
                Move::new(7, 9),
                brain
                    .search_on_budget(&b, X, parent)
                    .expect("no deadline")
                    .nodes
            )
        );
    }

    #[test]
    fn a_root_list_longer_than_the_cap_is_searched() {
        // The block is the last of six root moves with a cap of 5. Here the
        // urgent-move promotion puts it first anyway; that no cap applies
        // at a constrained root is pinned by the `alphabeta_defence.json`
        // plan with caps of 5 (dropping the guard fails it).
        let b = four_to_block();
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            max_candidates: 5,
            early_game_max_candidates: 5,
            ..settings(2)
        });
        let list = [
            Move::new(0, 14),
            Move::new(14, 0),
            Move::new(14, 14),
            Move::new(1, 13),
            Move::new(13, 1),
            Move::new(7, 9),
        ];
        assert_eq!(
            brain.search_defence(&b, X, &list, SearchBudget::UNLIMITED),
            Some(Move::new(7, 9))
        );
    }
}

//! Root stages of the `alphabeta` brain: the VCF pre-check and the
//! selective proof-number search.
//!
//! Port of `gomoku_brain/alphabeta_root.py` at Python `57bead3`. Before its
//! main search the brain runs, when `vcf_depth > 0`:
//!
//! 1. [`root_vcf`]: an instant win, else our forced VCF, else a reply to
//!    the opponent's VCF (a breaker, durable ones preferred, or a block);
//! 2. [`selective_pns`] (with `selective_pns_nodes > 0`): a proof-number
//!    search of our three attacks when the opponent has a four threat.
//!
//! Either may decide the move; otherwise the main search runs. Both read
//! the budget's clock at Python's places, also without a time limit (the
//! breaker probes and the PNS run on stages of their own), so a counting
//! clock reproduces Python's decisions read for read.

use gomoku_core::{Board, Move, Stone};

use crate::alphabeta::DefencePolicy;
use crate::alphabeta_ordering::scored_moves;
use crate::candidates::radius;
use crate::decision_path::DecisionPath;
use crate::defence::{DefenceLimits, compare_breakers};
use crate::pns::{PnsLimits, PnsStatus, pns_threat_status};
use crate::probe::{Verdict, probe_in_order, probe_in_parallel};
use crate::search_budget::{SearchBudget, SearchTimeout};
use crate::search_state::SearchState;
use crate::threat_detect::{find_three_threats, find_winning_move, has_any_four_threat};
use crate::threat_search::{BreakerTimeout, ThreatSearch};
use crate::threat_space::ThreatSpace;

/// Radius of the breaker candidates around the stones (Python's
/// `get_candidate_moves(board, radius=2)`).
const CANDIDATE_RADIUS: usize = 2;

/// Longest selective PNS stage in seconds (Python's `min(5.0, ...)`).
const SELECTIVE_PNS_MAX_S: f64 = 5.0;

/// The limits of [`root_vcf`], from `AlphaBetaSettings`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootVcfLimits {
    /// Plies of both sides' VCF and of the breaker classification
    /// (`vcf_depth`, above 0).
    pub vcf_depth: u32,
    /// Node limit of each breaker probe and of the breaker comparison
    /// (`vcf_breaker_pns_nodes`); 0 skips the probes.
    pub breaker_nodes: usize,
    /// Seconds of the stage that holds the probes or the comparison
    /// (`vcf_breaker_time_s`).
    pub breaker_time_s: f64,
    /// Threads for the breaker probes (`probe_threads`, at least 1); the
    /// comparison runs on one.
    pub probe_threads: u8,
}

/// The root VCF pre-check for `stone` on `board` (Python's `root_vcf`).
///
/// In order:
///
/// 1. a cell where `stone` makes five;
/// 2. the first attack of `stone`'s VCF;
/// 3. if the opponent has a VCF, the breakers among the cells within
///    distance 2 of a stone (`classify_vcf_breakers`). When the
///    classification runs out of time: its confirmed breaker, else the
///    opponent's winning cell, else the VCF's first attack. With no
///    breaker: the opponent's winning cell, else the first attack. With a
///    `policy` other than `baseline` and more than one breaker:
///    [`compare_breakers`] on a stage of `breaker_time_s`, ranking with
///    `rank` (the brain's `search_defence`; `None` stands for the first
///    of the moves it was given). Otherwise one breaker (durable ones
///    preferred), or the breakers by evaluation ([`scored_moves`]; the
///    first breaker if the scoring runs out of time), probed when
///    `breaker_nodes > 0`: the first after which the opponent's
///    threat-space PNS finds no win, else the first unproven, else the
///    best evaluated.
///
/// The move comes with Python's decision path: `instant_win` (step 1),
/// `vcf_win` (step 2), `vcf_precheck` (the classification ran out of time
/// without a confirmed breaker), `vcf_block_no_breaker` (no breaker), else
/// `vcf_breaker`.
///
/// `None` when neither side has a VCF: the main search decides.
///
/// # Errors
///
/// [`SearchTimeout`] when `budget` runs out during either side's VCF (as
/// Python lets its `SearchTimeout` through); later stages fall back as
/// described above instead.
pub fn root_vcf(
    board: &Board,
    stone: Stone,
    limits: &RootVcfLimits,
    policy: DefencePolicy,
    budget: SearchBudget<'_>,
    rank: impl FnOnce(&[Move], SearchBudget<'_>) -> Option<Move>,
) -> Result<Option<(Move, DecisionPath)>, SearchTimeout> {
    let Some(opponent) = stone.opponent() else {
        return Ok(None);
    };
    if let Some(win) = find_winning_move(board, stone) {
        return Ok(Some((win, DecisionPath::InstantWin)));
    }
    let space = ThreatSpace::default();
    // Each VCF has a cache of its own, as Python's `_vcf` without one.
    let mut own = SearchState::from_board(board, stone);
    if let Some(attack) =
        ThreatSearch::new(budget).vcf(&mut own, stone, limits.vcf_depth, &space)?
    {
        return Ok(Some((attack, DecisionPath::VcfWin)));
    }
    let mut theirs = SearchState::from_board(board, opponent);
    let Some(attack) =
        ThreatSearch::new(budget).vcf(&mut theirs, opponent, limits.vcf_depth, &space)?
    else {
        return Ok(None);
    };
    let block = || find_winning_move(board, opponent).unwrap_or(attack);

    let candidates = radius(board, CANDIDATE_RADIUS);
    let classified = ThreatSearch::new(budget).classify_vcf_breakers(
        &mut own,
        &candidates,
        stone,
        limits.vcf_depth,
        &space,
    );
    let breakers = match classified {
        Ok(breakers) => breakers,
        Err(BreakerTimeout {
            confirmed: Some(breaker),
        }) => return Ok(Some((breaker, DecisionPath::VcfBreaker))),
        Err(BreakerTimeout { confirmed: None }) => {
            return Ok(Some((block(), DecisionPath::VcfPrecheck)));
        }
    };
    let Some(&first) = breakers.all.first() else {
        return Ok(Some((block(), DecisionPath::VcfBlockNoBreaker)));
    };
    let effective = if breakers.durable.is_empty() {
        &breakers.all
    } else {
        &breakers.durable
    };
    let preferred = effective.first().copied().unwrap_or(first);

    if policy != DefencePolicy::Baseline && breakers.all.len() > 1 {
        // Python's `compare_breakers` defaults besides `nodes`.
        let defence = DefenceLimits::new(limits.breaker_nodes);
        let stage = budget.child(limits.breaker_time_s);
        let rank = |moves: &[Move], budget: SearchBudget<'_>| {
            rank(moves, budget)
                .or_else(|| moves.first().copied())
                .unwrap_or(preferred)
        };
        let chosen = compare_breakers(&mut own, stone, &breakers, stage, policy, &defence, rank);
        return Ok(Some((
            chosen.unwrap_or(preferred),
            DecisionPath::VcfBreaker,
        )));
    }

    let breaker = |mv| Ok(Some((mv, DecisionPath::VcfBreaker)));
    if effective.len() == 1 {
        return breaker(preferred);
    }
    let Ok(scored) = scored_moves(&mut own, effective, stone, budget) else {
        return breaker(preferred);
    };
    let moves: Vec<Move> = scored.iter().map(|&(_, mv)| mv).collect();
    if limits.breaker_nodes > 0
        && let Some(probed) = probe_breakers(&mut own, stone, &moves, limits, budget)
    {
        return breaker(probed);
    }
    breaker(moves.first().copied().unwrap_or(preferred))
}

/// The breaker after which the opponent's threat-space PNS finds no win,
/// probing `moves` in order on a stage of `breaker_time_s`, else the first
/// unproven one, else `None` (Python's `_probe_breakers`).
fn probe_breakers(
    root: &mut SearchState,
    stone: Stone,
    moves: &[Move],
    limits: &RootVcfLimits,
    budget: SearchBudget<'_>,
) -> Option<Move> {
    let opponent = stone.opponent()?;
    let stage = budget.child(limits.breaker_time_s);
    if stage.expired() {
        return None;
    }
    let space = ThreatSpace::default();
    let probe = |after: &mut SearchState, stage: SearchBudget<'_>| {
        let remaining = stage.remaining();
        if remaining == 0.0 {
            return Ok(Verdict::Unproven);
        }
        let pns = PnsLimits {
            max_nodes: limits.breaker_nodes,
            max_time_s: remaining,
            ..PnsLimits::default()
        };
        Ok(Verdict::from_pns(pns_threat_status(
            after, opponent, &pns, &space, stage,
        )))
    };
    let threads = usize::from(limits.probe_threads);
    let result = if threads > 1 && moves.len() > 1 {
        probe_in_parallel(root, stone, moves, stage, threads, || probe)
    } else {
        probe_in_order(root, stone, moves, stage, |after| probe(after, stage))
    };
    result.no_win_in_scope.or(result.unproven)
}

/// A proved attack of `stone` among its live threes, when the opponent's
/// counter-fours could hide it from the VCF (Python's `selective_pns`).
///
/// Runs only if the opponent has a four threat and `stone` has live-three
/// attacks on at least 2 distinct cells. The threat-space PNS gets `nodes`
/// and a stage of half the remaining time, at most 5 s; `None` without
/// time left or without a proof.
#[must_use]
pub fn selective_pns(
    board: &Board,
    stone: Stone,
    nodes: usize,
    budget: SearchBudget<'_>,
) -> Option<Move> {
    let opponent = stone.opponent()?;
    if !has_any_four_threat(board, opponent, true) {
        return None;
    }
    let mut attacks: Vec<Move> = find_three_threats(board, stone, false)
        .into_iter()
        .map(|(mv, _)| mv)
        .collect();
    attacks.sort_unstable();
    attacks.dedup();
    if attacks.len() < 2 {
        return None;
    }
    let limit = SELECTIVE_PNS_MAX_S.min(budget.remaining() / 2.0);
    if limit <= 0.0 {
        return None;
    }
    let limits = PnsLimits {
        max_nodes: nodes,
        max_time_s: limit,
        ..PnsLimits::default()
    };
    let mut state = SearchState::from_board(board, stone);
    match pns_threat_status(
        &mut state,
        stone,
        &limits,
        &ThreatSpace::default(),
        budget.child(limit),
    ) {
        PnsStatus::Proved(mv) => Some(mv),
        PnsStatus::Disproved | PnsStatus::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(stones: &[(u8, u8, Stone)]) -> Board {
        stones
            .iter()
            .fold(Board::new(15).expect("size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("free cell")
            })
    }

    const LIMITS: RootVcfLimits = RootVcfLimits {
        vcf_depth: 20,
        breaker_nodes: 0,
        breaker_time_s: 2.0,
        probe_threads: 1,
    };

    fn root(b: &Board, stone: Stone) -> Option<(Move, DecisionPath)> {
        root_vcf(
            b,
            stone,
            &LIMITS,
            DefencePolicy::Baseline,
            SearchBudget::UNLIMITED,
            |_, _| None,
        )
        .expect("no deadline")
    }

    #[test]
    fn a_quiet_position_leaves_the_move_to_the_search() {
        let quiet = board(&[(7, 7, Stone::Black), (7, 8, Stone::White)]);
        assert_eq!(root(&quiet, Stone::Black), None);
        assert_eq!(root(&quiet, Stone::Empty), None);
        assert_eq!(
            selective_pns(&quiet, Stone::Black, 1_000, SearchBudget::UNLIMITED),
            None
        );
    }

    #[test]
    fn an_own_four_wins_and_an_opponent_four_is_blocked() {
        // Black has an open four on row 4; White has three on row 9.
        let mut stones: Vec<(u8, u8, Stone)> = (3..7).map(|c| (4, c, Stone::Black)).collect();
        stones.extend((3..6).map(|c| (9, c, Stone::White)));
        let both = board(&stones);
        let (win, path) = root(&both, Stone::Black).expect("a win");
        assert!(win == Move::new(4, 2) || win == Move::new(4, 7), "{win:?}");
        assert_eq!(path, DecisionPath::InstantWin);
        // White must stop the open four: it cannot be broken, so White blocks.
        let (block, path) = root(&both, Stone::White).expect("a block");
        assert_eq!(path, DecisionPath::VcfBlockNoBreaker);
        assert!(
            block == Move::new(4, 2) || block == Move::new(4, 7),
            "{block:?}"
        );
    }

    #[test]
    fn a_spent_budget_times_out_in_the_vcf() {
        let clock = || 10.0;
        let spent = SearchBudget::start(1.0, &clock).shortened(2.0);
        let quiet = board(&[(7, 7, Stone::Black), (7, 8, Stone::White)]);
        let result = root_vcf(
            &quiet,
            Stone::Black,
            &LIMITS,
            DefencePolicy::Baseline,
            spent,
            |_, _| None,
        );
        assert_eq!(result, Err(SearchTimeout));
    }
}

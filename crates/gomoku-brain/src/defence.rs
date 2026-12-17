//! Choosing among the moves that break the opponent's VCF.
//!
//! Port of `gomoku_brain/defence.py` at Python `57bead3` (without the
//! diagnostics notes). [`compare_breakers`] ranks every breaker, durable
//! ones first, and probes each with the opponent's proof-number search:
//! only a scoped proof removes a move. Both brains use it when, among
//! other conditions, their `defence_policy` is not `baseline` and there is
//! more than one breaker (the `threat` brain in #32, the `alphabeta` root
//! in #33).

use gomoku_core::{Move, SearchBoard, Stone};

use crate::DefencePolicy;
use crate::alphabeta_ordering::scored_moves;
use crate::pns::{PnsLimits, PnsStatus, pns_threat_status};
use crate::search_budget::SearchBudget;
use crate::search_state::SearchState;
use crate::threat_search::Breakers;
use crate::threat_space::{DEFAULT_THREAT_SPACE, ThreatSpace};

/// Node limit of the probes of the `fixed` policy, and of the second
/// `adaptive` probe.
const FULL_PROBE_NODES: usize = 30_000;

/// Upper bound of the first-pass probes of the other policies.
const FIRST_PASS_MAX_NODES: usize = 10_000;

/// Share of the remaining budget for the first pass of the policies other
/// than `fixed`; the rest is reserved for the second pass.
const FIRST_PASS_SHARE: f64 = 0.6;

/// The probe options of [`compare_breakers`] (Python's keyword arguments).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefenceLimits {
    /// Node limit the caller grants the probes (`nodes`): the first pass
    /// uses `min(nodes, 10_000)` (30,000 for `fixed`), and the second
    /// `adaptive` probe runs only if it is not 0.
    pub nodes: usize,
    /// The opponent's threat space in the probes (`space`).
    pub space: ThreatSpace,
    /// Depth of the VCF of the side that defends in the probes, checked at
    /// their root (`vcf_depth`).
    pub vcf_depth: u32,
    /// At the probes' root, if that side has a VCF, play only the moves
    /// that break it (`counterattacks`).
    pub counterattacks: bool,
}

impl DefenceLimits {
    /// `nodes` with Python's defaults for the rest: the default threat
    /// space, VCF depth 20, no counter-attack check.
    #[must_use]
    pub fn new(nodes: usize) -> Self {
        Self {
            nodes,
            space: DEFAULT_THREAT_SPACE,
            vcf_depth: 20,
            counterattacks: false,
        }
    }
}

/// The breaker to play against the opponent's VCF (Python's
/// `compare_breakers`), or `None` when no breaker can be played, for
/// example when `breakers.all` is empty (Python fails there; its callers
/// never pass an empty list).
///
/// In Python's order:
///
/// 1. Score every breaker with [`scored_moves`] for `stone` on `budget`. On
///    a timeout, return the first durable breaker, else the first breaker.
/// 2. Order them by score, durable breakers first (both stable).
/// 3. First pass: play each and run the opponent's proof-number search,
///    with 30,000 nodes on `budget` for [`DefencePolicy::Fixed`], else with
///    `min(nodes, 10_000)` nodes on `budget.child(0.6 * budget.remaining())`.
///    A probe is skipped (unknown) when its node limit is 0 or its budget
///    has expired; otherwise its time limit is the budget's remaining time.
///    The first disproved breaker is returned.
/// 4. With no unknown breaker left, return the best-ordered one.
/// 5. [`DefencePolicy::Adaptive`] with `nodes` not 0 and more than one
///    unknown: probe the first unknown again with 30,000 nodes on `budget`;
///    if that proves a win, return the second unknown.
/// 6. [`DefencePolicy::Constrained`] with more than one unknown and
///    `budget` not expired: return `rank(unknown, budget)` (called at most
///    once).
/// 7. Otherwise return the first unknown.
///
/// `state` is left as it was. A breaker that cannot be played is left out
/// by the scoring, as in [`scored_moves`]; only the scoring-timeout
/// fallback of step 1 returns the first durable breaker or breaker
/// without checking it.
///
/// # Examples
///
/// ```
/// use gomoku_brain::defence::{DefenceLimits, compare_breakers};
/// use gomoku_brain::search_budget::SearchBudget;
/// use gomoku_brain::threat_search::Breakers;
/// use gomoku_brain::{DefencePolicy, SearchState};
/// use gomoku_core::{Board, Move, Stone};
///
/// // White has an open three on row 7; Black, to move, must block it.
/// let mut board = Board::new(15).unwrap();
/// for col in 6..9 {
///     board = board.place_stone(Move::new(7, col), Stone::White).unwrap();
/// }
/// board = board.place_stone(Move::new(0, 0), Stone::Black).unwrap();
/// let mut state = SearchState::from_board(&board, Stone::Black);
/// let breakers = Breakers {
///     durable: vec![],
///     all: vec![Move::new(7, 5), Move::new(7, 9)],
/// };
/// let choice = compare_breakers(
///     &mut state,
///     Stone::Black,
///     &breakers,
///     SearchBudget::UNLIMITED,
///     DefencePolicy::Fixed,
///     &DefenceLimits::new(1_000),
///     |unknown, _| unknown[0],
/// );
/// assert!(choice.is_some_and(|mv| breakers.all.contains(&mv)));
/// ```
pub fn compare_breakers(
    state: &mut SearchState,
    stone: Stone,
    breakers: &Breakers,
    budget: SearchBudget<'_>,
    policy: DefencePolicy,
    limits: &DefenceLimits,
    rank: impl FnOnce(&[Move], SearchBudget<'_>) -> Move,
) -> Option<Move> {
    let Ok(scored) = scored_moves(state, &breakers.all, stone, budget) else {
        return breakers
            .durable
            .first()
            .or_else(|| breakers.all.first())
            .copied();
    };
    let mut ordered: Vec<Move> = scored.into_iter().map(|(_, mv)| mv).collect();
    ordered.sort_by_key(|mv| !breakers.durable.contains(mv));
    let best = *ordered.first()?;

    let fixed = policy == DefencePolicy::Fixed;
    let first = if fixed {
        budget
    } else {
        budget.child(FIRST_PASS_SHARE * budget.remaining())
    };
    let limit = if fixed {
        FULL_PROBE_NODES
    } else {
        limits.nodes.min(FIRST_PASS_MAX_NODES)
    };
    let mut unknown = Vec::new();
    for &mv in &ordered {
        match probe(state, stone, mv, limit, first, limits) {
            PnsStatus::Disproved => return Some(mv),
            PnsStatus::Unknown => unknown.push(mv),
            PnsStatus::Proved(_) => {}
        }
    }
    let [head, second, ..] = unknown[..] else {
        return Some(unknown.first().copied().unwrap_or(best));
    };
    if policy == DefencePolicy::Adaptive
        && limits.nodes != 0
        && matches!(
            probe(state, stone, head, FULL_PROBE_NODES, budget, limits),
            PnsStatus::Proved(_)
        )
    {
        return Some(second);
    }
    if policy == DefencePolicy::Constrained && !budget.expired() {
        return Some(rank(&unknown, budget));
    }
    Some(head)
}

/// The opponent's proof-number search after `stone` plays `mv`, with
/// `limit` nodes on `pass_budget` (Python's inner `probe` and its `stage`):
/// unknown without a search when `limit` is 0 or the budget has expired.
fn probe(
    state: &mut SearchState,
    stone: Stone,
    mv: Move,
    limit: usize,
    pass_budget: SearchBudget<'_>,
    limits: &DefenceLimits,
) -> PnsStatus {
    if limit == 0 || pass_budget.expired() {
        return PnsStatus::Unknown;
    }
    let Some(opponent) = stone.opponent() else {
        return PnsStatus::Unknown;
    };
    if state.make(mv, stone).is_err() {
        return PnsStatus::Unknown;
    }
    let pns_limits = PnsLimits {
        max_nodes: limit,
        max_time_s: pass_budget.remaining(),
        vcf_depth: limits.vcf_depth,
        check_root_counterattacks: limits.counterattacks,
    };
    let status = pns_threat_status(state, opponent, &pns_limits, &limits.space, pass_budget);
    let undone = state.unmake();
    debug_assert_eq!(undone, Some((mv, stone)), "the breaker is taken back");
    status
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gomoku_core::Board;

    use super::*;

    const fn at(row: u8, col: u8) -> Move {
        Move { row, col }
    }

    /// White's open three on row 7 (columns 6 to 8), one black stone far
    /// away; Black to move. Blocking either end leaves White no forced win;
    /// a move far away lets the three become an open four.
    fn open_three() -> SearchState {
        let mut board = Board::new(15).expect("15 is a valid size");
        for col in 6..9 {
            board = board
                .place_stone(at(7, col), Stone::White)
                .expect("an empty cell");
        }
        board = board
            .place_stone(at(0, 0), Stone::Black)
            .expect("an empty cell");
        SearchState::from_board(&board, Stone::Black)
    }

    const LEFT: Move = at(7, 5);
    const RIGHT: Move = at(7, 9);
    const FAR: Move = at(0, 14);

    fn breakers(durable: &[Move], all: &[Move]) -> Breakers {
        Breakers {
            durable: durable.to_vec(),
            all: all.to_vec(),
        }
    }

    fn never_ranked(_: &[Move], _: SearchBudget<'_>) -> Move {
        panic!("rank is not called on this path")
    }

    #[test]
    fn the_first_disproved_breaker_wins_durable_first() {
        let mut state = open_three();
        let before = state.clone();
        let found = compare_breakers(
            &mut state,
            Stone::Black,
            &breakers(&[RIGHT], &[FAR, LEFT, RIGHT]),
            SearchBudget::UNLIMITED,
            DefencePolicy::Fixed,
            &DefenceLimits::new(1_000),
            never_ranked,
        );
        assert_eq!(found, Some(RIGHT), "the durable block comes first");
        assert_eq!(state, before);
    }

    #[test]
    fn a_proved_breaker_is_passed_over() {
        let mut state = open_three();
        let found = compare_breakers(
            &mut state,
            Stone::Black,
            &breakers(&[FAR], &[FAR, LEFT]),
            SearchBudget::UNLIMITED,
            DefencePolicy::Fixed,
            &DefenceLimits::new(1_000),
            never_ranked,
        );
        assert_eq!(found, Some(LEFT), "the far move loses to the open four");
    }

    #[test]
    fn without_probes_the_policy_chooses_among_the_unknown() {
        // 0 nodes: every first-pass probe is skipped, so every breaker is
        // unknown, in score order (the blocks score above the far move).
        let all = [FAR, LEFT, RIGHT];
        let limits = DefenceLimits::new(0);
        let run = |policy, rank: &dyn Fn(&[Move]) -> Move| {
            let mut state = open_three();
            let found = compare_breakers(
                &mut state,
                Stone::Black,
                &breakers(&[], &all),
                SearchBudget::UNLIMITED,
                policy,
                &limits,
                |unknown, _| rank(unknown),
            );
            assert_eq!(state, open_three());
            found
        };
        let first = run(DefencePolicy::Baseline, &|_| panic!("not ranked"));
        assert!(first == Some(LEFT) || first == Some(RIGHT));
        // adaptive needs a node budget for its second probe: with the far
        // move first (durable), that probe would prove White's win and
        // switch to the block.
        let mut state = open_three();
        let adaptive = compare_breakers(
            &mut state,
            Stone::Black,
            &breakers(&[FAR], &all),
            SearchBudget::UNLIMITED,
            DefencePolicy::Adaptive,
            &limits,
            never_ranked,
        );
        assert_eq!(adaptive, Some(FAR));
        assert_eq!(state, open_three());
        let ranked = Cell::new(0);
        let chosen = run(DefencePolicy::Constrained, &|unknown| {
            ranked.set(ranked.get() + 1);
            assert_eq!(unknown.len(), 3);
            assert_eq!(Some(unknown[0]), first);
            assert_eq!(unknown[2], FAR);
            unknown[2]
        });
        assert_eq!((chosen, ranked.get()), (Some(FAR), 1));
    }

    #[test]
    fn adaptive_takes_the_second_unknown_when_the_first_loses() {
        // One node per first-pass probe settles nothing; the second probe
        // (30,000 nodes) proves White's win after the far move.
        let mut state = open_three();
        let found = compare_breakers(
            &mut state,
            Stone::Black,
            &breakers(&[FAR], &[FAR, LEFT]),
            SearchBudget::UNLIMITED,
            DefencePolicy::Adaptive,
            &DefenceLimits::new(1),
            never_ranked,
        );
        assert_eq!(found, Some(LEFT));
        assert_eq!(state, open_three());
    }

    #[test]
    fn a_scoring_timeout_returns_the_first_durable_else_the_first_breaker() {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        for (durable, expected) in [(vec![RIGHT], RIGHT), (vec![], FAR)] {
            let mut state = open_three();
            // Deadline 1 read away: the first checkpoint of the scoring fails.
            let budget = SearchBudget::start(1.0, &clock);
            let found = compare_breakers(
                &mut state,
                Stone::Black,
                &breakers(&durable, &[FAR, LEFT, RIGHT]),
                budget,
                DefencePolicy::Constrained,
                &DefenceLimits::new(1_000),
                never_ranked,
            );
            assert_eq!(found, Some(expected));
            assert_eq!(state, open_three());
        }
    }

    #[test]
    fn no_breaker_gives_none() {
        let mut state = open_three();
        for policy in DefencePolicy::ALL {
            let found = compare_breakers(
                &mut state,
                Stone::Black,
                &Breakers::default(),
                SearchBudget::UNLIMITED,
                policy,
                &DefenceLimits::new(1_000),
                never_ranked,
            );
            assert_eq!(found, None);
        }
    }

    #[test]
    fn every_timeout_restores_the_state_and_returns_a_breaker() {
        let all = [FAR, LEFT, RIGHT];
        for policy in DefencePolicy::ALL {
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get())
            };
            let far = SearchBudget::start(1e9, &clock);
            let mut state = open_three();
            let rank = |unknown: &[Move], _: SearchBudget<'_>| unknown[0];
            let limits = DefenceLimits::new(1_000);
            let _ = compare_breakers(
                &mut state,
                Stone::Black,
                &breakers(&[], &all),
                far,
                policy,
                &limits,
                rank,
            );
            let total = reads.get();
            for ticks in 1..total {
                reads.set(0);
                let budget = SearchBudget::start(f64::from(ticks), &clock);
                let found = compare_breakers(
                    &mut state,
                    Stone::Black,
                    &breakers(&[], &all),
                    budget,
                    policy,
                    &limits,
                    rank,
                );
                assert!(
                    found.is_some_and(|mv| all.contains(&mv)),
                    "{policy:?} {ticks}"
                );
                assert_eq!(state, open_three(), "{policy:?} {ticks}");
            }
        }
    }

    #[test]
    fn python_defaults() {
        let limits = DefenceLimits::new(7);
        assert_eq!(
            (
                limits.nodes,
                limits.space,
                limits.vcf_depth,
                limits.counterattacks
            ),
            (7, DEFAULT_THREAT_SPACE, 20, false)
        );
    }
}

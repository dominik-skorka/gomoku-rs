//! `defence_policy = "constrained"` of the `alphabeta` brain, as shipped in
//! `[brains.alphabeta]` (#121): among replies to the opponent's win by fours
//! that the probes leave unclear, the alpha-beta search chooses.
//!
//! The parity tests pin the policy against Python; these tests show what it
//! gains over `baseline` and what it keeps. The positions come from recorded
//! games.

use std::cell::Cell;

use gomoku_brain::pns::{PnsLimits, PnsStatus, pns_threat_status};
use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_brain::{
    AlphaBetaBrain, AlphaBetaSettings, BreakerProbes, DecisionPath, DefencePolicy, SearchState,
};
use gomoku_core::{Board, Move, Stone};

/// Moves as `(row, col)`, Black first; White is to move.
type Moves = [(u8, u8); 15];

/// The probes prove no reply safe. The best one by the static evaluation,
/// (7, 4), loses.
const UNCLEAR: Moves = [
    (9, 5),
    (5, 5),
    (8, 4),
    (6, 4),
    (5, 4),
    (8, 7),
    (7, 5),
    (6, 2),
    (8, 5),
    (6, 5),
    (6, 3),
    (8, 2),
    (7, 3),
    (7, 2),
    (5, 2),
];

/// The search prefers (8, 10), which a probe proves lost; no reply is shown
/// to be safe.
const PROVED_LOSS: Moves = [
    (5, 4),
    (9, 9),
    (9, 7),
    (10, 10),
    (10, 7),
    (9, 5),
    (8, 9),
    (11, 7),
    (8, 8),
    (10, 6),
    (12, 8),
    (11, 6),
    (8, 6),
    (8, 4),
    (7, 3),
];

/// The probes show (4, 6) safe. The best reply by the static evaluation,
/// (4, 4), loses.
const SAFE_REPLY: Moves = [
    (9, 4),
    (5, 6),
    (4, 8),
    (5, 9),
    (6, 10),
    (6, 5),
    (7, 6),
    (5, 5),
    (5, 7),
    (7, 4),
    (4, 7),
    (6, 7),
    (4, 5),
    (8, 3),
    (9, 2),
];

/// Node limit of each probe.
const PROBE_NODES: u32 = 2_000;

/// Seconds that the counting clock moves at each read.
const TICK_S: f64 = 1e-3;

fn board(moves: &Moves) -> Board {
    let mut board = Board::new(15).expect("a valid size");
    let mut side = Stone::Black;
    for &(row, col) in moves {
        board = board
            .place_stone(Move::new(row, col), side)
            .expect("a free cell");
        side = side.opponent().expect("a side to move");
    }
    board
}

fn settings(policy: DefencePolicy, time_limit_s: f64) -> AlphaBetaSettings {
    AlphaBetaSettings {
        depth: 3,
        vcf_depth: 12,
        time_limit_s,
        defence_policy: policy,
        breaker_probes: BreakerProbes {
            pns_nodes: PROBE_NODES,
            time_s: 60.0,
            threads: 1,
        },
        ..AlphaBetaSettings::default()
    }
}

/// The move, which must be a reply to the win by fours, and the seconds it
/// took on a counting clock.
fn reply(moves: &Moves, policy: DefencePolicy, time_limit_s: f64) -> (Move, f64) {
    let reads = Cell::new(0_u32);
    let clock = || {
        reads.set(reads.get() + 1);
        f64::from(reads.get()) * TICK_S
    };
    let outcome = AlphaBetaBrain::new(settings(policy, time_limit_s))
        .search_with_clock(&board(moves), Stone::White, &clock)
        .expect("a move");
    if time_limit_s == 0.0 {
        assert_eq!(outcome.path, Some(DecisionPath::VcfBreaker));
    }
    (outcome.best_move, f64::from(reads.get()) * TICK_S)
}

/// Does a search of `nodes` nodes prove a win of Black after White's
/// `reply`?
fn loses(moves: &Moves, reply: Move, nodes: usize) -> bool {
    let after = board(moves)
        .place_stone(reply, Stone::White)
        .expect("a free cell");
    let limits = PnsLimits {
        max_nodes: nodes,
        max_time_s: 60.0,
        ..PnsLimits::default()
    };
    let status = pns_threat_status(
        &mut SearchState::from_board(&after, Stone::Black),
        Stone::Black,
        &limits,
        &ThreatSpace::default(),
        SearchBudget::UNLIMITED,
    );
    matches!(status, PnsStatus::Proved(_))
}

#[test]
fn an_unclear_reply_is_chosen_by_the_search() {
    let (baseline, _) = reply(&UNCLEAR, DefencePolicy::Baseline, 0.0);
    assert_eq!(baseline, Move::new(7, 4));
    assert!(loses(&UNCLEAR, baseline, 100_000));
    let (searched, _) = reply(&UNCLEAR, DefencePolicy::Constrained, 0.0);
    assert_eq!(searched, Move::new(10, 2));
    // Not proved lost; it is not shown to be safe either.
    assert!(!loses(&UNCLEAR, searched, 100_000));
}

/// The search does not get a reply that a probe proves lost, although it
/// would prefer it.
#[test]
fn a_reply_with_a_proved_loss_is_not_played() {
    let (lost, played) = (Move::new(8, 10), Move::new(8, 7));
    assert!(loses(&PROVED_LOSS, lost, PROBE_NODES as usize));
    let brain = AlphaBetaBrain::new(settings(DefencePolicy::Constrained, 0.0));
    let preferred = brain.search_defence(
        &board(&PROVED_LOSS),
        Stone::White,
        &[played, lost],
        SearchBudget::UNLIMITED,
    );
    assert_eq!(preferred, Some(lost));
    let (reply, _) = reply(&PROVED_LOSS, DefencePolicy::Constrained, 0.0);
    assert_eq!(reply, played);
}

/// In this position the comparison ends in time, and at every limit where
/// `baseline` avoids the losing reply, `constrained` avoids it too.
#[test]
fn a_time_limit_keeps_the_safe_reply() {
    let policies = [DefencePolicy::Baseline, DefencePolicy::Constrained];
    let mut safe = 0;
    for limit in [0.5, 1.0, 2.0, 3.0, 5.0, 7.0, 10.0, 30.0] {
        let [baseline, constrained] = policies.map(|policy| reply(&SAFE_REPLY, policy, limit));
        assert!(constrained.1 < limit + 0.1, "{limit} s: {}", constrained.1);
        if !loses(&SAFE_REPLY, baseline.0, 100_000) {
            assert!(!loses(&SAFE_REPLY, constrained.0, 100_000), "{limit} s");
            safe += 1;
        }
    }
    assert_eq!(safe, 4);
}

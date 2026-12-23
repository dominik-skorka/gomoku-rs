//! `defence_search_time_s` (#113, Rust only): the fallback of the `threat`
//! brain searches the replies to the opponent's forced win, and the reply
//! it prefers is probed first.
//!
//! The positions come from recorded games in which `threat` had to answer a
//! win by fours (`vcf_aware_search`) or with threes (`vct_aware_search`).
//! Without the setting the parity tests cover the brain.

use std::cell::Cell;

use gomoku_brain::pns::{PnsLimits, PnsStatus, pns_threat_status};
use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_brain::{
    AlphaBetaBrain, AlphaBetaSettings, Choice, DecisionPath, SearchState, ThreatBrain,
    ThreatSettings,
};
use gomoku_core::{Board, Move, Stone};

/// A position by its moves, Black first, and the replies `(row, col)`.
struct Case {
    path: DecisionPath,
    moves: &'static [(u8, u8)],
    /// The first safe reply in the order of the static evaluation.
    by_evaluation: (u8, u8),
    /// The reply that a depth-3 search prefers.
    by_search: (u8, u8),
}

/// Both replies are safe.
const SAFE: [Case; 2] = [
    Case {
        path: DecisionPath::VcfAwareSearch,
        moves: &[
            (5, 4),
            (5, 7),
            (4, 9),
            (6, 9),
            (10, 6),
            (8, 7),
            (6, 8),
            (7, 8),
        ],
        by_evaluation: (5, 10),
        by_search: (9, 6),
    },
    Case {
        path: DecisionPath::VctAwareSearch,
        moves: &[
            (9, 8),
            (7, 4),
            (9, 4),
            (4, 8),
            (7, 10),
            (9, 5),
            (8, 7),
            (8, 5),
            (10, 9),
            (7, 6),
        ],
        by_evaluation: (7, 5),
        by_search: (11, 10),
    },
];

/// The reply that the search prefers loses to a win it does not see.
const LOSING: [Case; 2] = [
    Case {
        path: DecisionPath::VcfAwareSearch,
        moves: &[
            (9, 4),
            (10, 8),
            (7, 10),
            (6, 10),
            (6, 5),
            (9, 8),
            (8, 4),
            (8, 8),
        ],
        by_evaluation: (7, 8),
        by_search: (11, 8),
    },
    Case {
        path: DecisionPath::VctAwareSearch,
        moves: &[
            (9, 9),
            (5, 10),
            (8, 6),
            (5, 6),
            (7, 5),
            (5, 8),
            (7, 8),
            (5, 7),
            (5, 9),
            (5, 5),
            (5, 4),
        ],
        by_evaluation: (6, 4),
        by_search: (6, 8),
    },
];

/// The search prefers the first reply by the static evaluation, (5, 6), and
/// it loses.
const SAME_FIRST: Case = Case {
    path: DecisionPath::VcfAwareSearch,
    moves: &[
        (6, 9),
        (9, 5),
        (4, 4),
        (9, 7),
        (6, 7),
        (7, 6),
        (4, 7),
        (9, 6),
        (9, 8),
        (6, 6),
    ],
    by_evaluation: (8, 6),
    by_search: (5, 6),
};

fn at((row, col): (u8, u8)) -> Move {
    Move::new(row, col)
}

fn position(moves: &[(u8, u8)]) -> (Board, Stone) {
    let mut board = Board::new(15).expect("a valid size");
    let mut side = Stone::Black;
    for &mv in moves {
        board = board.place_stone(at(mv), side).expect("a free cell");
        side = side.opponent().expect("a side to move");
    }
    (board, side)
}

/// A shallow fallback, so that the tests are fast; the searches never reach
/// a time limit.
fn settings(defence_search_time_s: f64) -> ThreatSettings {
    ThreatSettings {
        depth: 3,
        pns_time_s: 60.0,
        defence_search_time_s,
        ..ThreatSettings::default()
    }
}

fn decide(case: &Case, settings: ThreatSettings) -> Choice {
    let (board, side) = position(case.moves);
    ThreatBrain::new(settings)
        .decide_move(&board, side)
        .expect("a move")
}

/// Does the opponent have a proved win after `reply`?
fn loses(case: &Case, reply: (u8, u8)) -> bool {
    let (board, side) = position(case.moves);
    let opponent = side.opponent().expect("a side to move");
    let after = board.place_stone(at(reply), side).expect("a free cell");
    let status = pns_threat_status(
        &mut SearchState::from_board(&after, opponent),
        opponent,
        &PnsLimits {
            max_nodes: 100_000,
            max_time_s: 60.0,
            check_root_counterattacks: true,
            ..PnsLimits::default()
        },
        &ThreatSpace::default(),
        SearchBudget::UNLIMITED,
    );
    matches!(status, PnsStatus::Proved(_))
}

/// The reply that the fallback of [`settings`] prefers among the two.
fn preferred(case: &Case) -> Option<Move> {
    let (board, side) = position(case.moves);
    let fallback = AlphaBetaBrain::new(AlphaBetaSettings {
        depth: 3,
        ..AlphaBetaSettings::default()
    });
    let replies = [at(case.by_evaluation), at(case.by_search)];
    fallback.search_defence(&board, side, &replies, SearchBudget::UNLIMITED)
}

#[test]
fn the_searched_reply_replaces_the_best_evaluated_one() {
    for case in &SAFE {
        assert!(!loses(case, case.by_evaluation) && !loses(case, case.by_search));
        assert_eq!(preferred(case), Some(at(case.by_search)));
        for (time, reply) in [(0.0, case.by_evaluation), (60.0, case.by_search)] {
            let choice = decide(case, settings(time));
            assert_eq!(choice.mv, at(reply), "{:?}, {time} s", case.path);
            assert_eq!(choice.path, Some(case.path), "{time} s");
        }
    }
}

#[test]
fn a_searched_reply_that_loses_is_not_played() {
    for case in &LOSING {
        assert!(loses(case, case.by_search) && !loses(case, case.by_evaluation));
        assert_eq!(preferred(case), Some(at(case.by_search)));
        let choice = decide(case, settings(60.0));
        assert_eq!(choice.mv, at(case.by_evaluation), "{:?}", case.path);
        assert_eq!(choice.path, Some(case.path));
    }
}

#[test]
fn threads_play_the_same_searched_reply() {
    for case in SAFE.iter().chain(&LOSING) {
        let parallel = ThreatSettings {
            probe_threads: 4,
            ..settings(60.0)
        };
        assert_eq!(decide(case, parallel), decide(case, settings(60.0)));
    }
}

/// Seconds that the counting clock of the tests below moves at each read.
const TICK_S: f64 = 1e-3;

/// The choice on a counting clock and the seconds it took.
fn timed(case: &Case, settings: ThreatSettings) -> (Choice, f64) {
    let reads = Cell::new(0_u32);
    let clock = || {
        reads.set(reads.get() + 1);
        f64::from(reads.get()) * TICK_S
    };
    let (board, side) = position(case.moves);
    let choice = ThreatBrain::new(settings)
        .decide_with_clock(&board, side, &clock)
        .expect("a move");
    (choice, f64::from(reads.get()) * TICK_S)
}

/// A depth-10 search does not end by itself in these times.
fn deep(defence_search_time_s: f64, time_limit_s: f64) -> ThreatSettings {
    ThreatSettings {
        depth: 10,
        time_limit_s,
        pns_time_s: 60.0,
        defence_search_time_s,
        ..ThreatSettings::default()
    }
}

#[test]
fn the_search_ends_after_its_own_time() {
    for case in SAFE.iter().chain(&LOSING) {
        let (_, without) = timed(case, deep(0.0, 0.0));
        let (choice, with) = timed(case, deep(5.0, 0.0));
        assert_eq!(choice.path, Some(case.path));
        assert!(!loses(case, (choice.mv.row, choice.mv.col)));
        // The probes may cost more or less than before: another reply is
        // the first.
        assert!(with > 5.0, "{:?}: {with} s", case.path);
        assert!(with < 2.0 * without + 5.1, "{:?}: {with} s", case.path);
    }
}

/// The tactical steps have 54 s here. A search of 60 s would use them up
/// and leave no probe; with a third of them, the probes even end early.
#[test]
fn under_a_time_limit_the_probes_keep_their_share() {
    for case in SAFE.iter().chain(&LOSING) {
        let (choice, seconds) = timed(case, deep(60.0, 60.0));
        assert_eq!(choice.path, Some(case.path));
        assert!(!loses(case, (choice.mv.row, choice.mv.col)));
        assert!(seconds < 40.0, "{:?}: {seconds} s", case.path);
    }
}

/// A probe of a losing reply that does not end in time must not keep the
/// safe one from being probed: where `threat` finds it without the search
/// here, it finds it with the search too.
#[test]
fn a_slow_probe_of_the_searched_reply_leaves_time_for_the_others() {
    let mut safe = Vec::new();
    for (index, case) in LOSING.iter().enumerate() {
        for limit in [1_u8, 2, 3, 4, 5, 7, 10] {
            let play = |defence_search_time_s| {
                let limited = ThreatSettings {
                    time_limit_s: f64::from(limit),
                    pns_time_s: 5.0,
                    ..settings(defence_search_time_s)
                };
                let (choice, _) = timed(case, limited);
                loses(case, (choice.mv.row, choice.mv.col))
            };
            if !play(0.0) {
                assert!(!play(60.0), "{:?}, {limit} s", case.path);
                safe.push((index, limit));
            }
        }
    }
    let by_fours = [1, 2, 3, 4, 5, 7, 10].map(|limit| (0, limit));
    let with_threes = [3, 4, 5].map(|limit| (1, limit));
    assert_eq!(safe, [&by_fours[..], &with_threes].concat());
}

/// A search that keeps the order must not add a probe that is cut off and
/// starts again: it would take the time of the safe reply.
#[test]
fn a_search_that_keeps_the_order_costs_no_second_probe() {
    for limit in [5.0, 7.0] {
        for defence_search_time_s in [0.0, 60.0] {
            let limited = ThreatSettings {
                time_limit_s: limit,
                pns_time_s: 5.0,
                ..settings(defence_search_time_s)
            };
            let (choice, _) = timed(&SAME_FIRST, limited);
            assert_eq!(choice.path, Some(SAME_FIRST.path));
            assert_eq!(choice.mv, at(SAME_FIRST.by_evaluation), "{limit} s");
        }
    }
    assert!(loses(&SAME_FIRST, SAME_FIRST.by_search));
    assert!(!loses(&SAME_FIRST, SAME_FIRST.by_evaluation));
}

#[test]
fn under_a_time_limit_the_searched_reply_is_played_too() {
    for case in &SAFE {
        let limited = ThreatSettings {
            time_limit_s: 600.0,
            ..settings(60.0)
        };
        assert_eq!(
            decide(case, limited).mv,
            at(case.by_search),
            "{:?}",
            case.path
        );
    }
}

#[test]
fn every_time_limit_gives_a_legal_reply_in_time() {
    for case in SAFE.iter().chain(&LOSING) {
        let (board, _) = position(case.moves);
        for ticks in (1..400_u32).chain((400..20_000).step_by(487)) {
            let limit = f64::from(ticks) * TICK_S;
            let (choice, seconds) = timed(case, deep(60.0, limit));
            assert!(board.is_valid_move(choice.mv), "{limit} s");
            assert!(seconds <= limit + 5.0 * TICK_S, "{limit} s: {seconds} s");
        }
    }
}

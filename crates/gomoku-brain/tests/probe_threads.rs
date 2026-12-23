//! `probe_threads` (#68): with no time limit reached, `threat` and
//! `alphabeta` choose the same move and path on 1, 2 and 4 threads.
//!
//! The cases are those of `decision_paths.json` where the brain answers the
//! opponent's forced win, so that it probes its replies. They run on the
//! real clock, with time limits far above what they take and at most
//! [`MAX_NODES`] nodes per search. The last tests check that both brains
//! really hand their probes to the threads, and that `threat` gives them
//! the move's time limit.

mod common;

use std::cell::Cell;
use std::time::{Duration, Instant};

use gomoku_brain::{
    AlphaBetaBrain, AlphaBetaSettings, BreakerProbes, DecisionPath, DefencePolicy, ThreatBrain,
    ThreatSettings,
};
use gomoku_core::{Board, Move, Stone};
use serde_json::Value;

const MAX_NODES: usize = 10_000;

/// Parts the cases are split into, run in parallel by the test harness.
const PARTS: usize = 4;

type Choice = (Move, Option<DecisionPath>);

fn threat(settings: &Value, threads: u8, board: &Board, side: Stone) -> Choice {
    let settings = common::threat_settings(settings);
    let choice = ThreatBrain::new(ThreatSettings {
        pns_nodes: settings.pns_nodes.min(MAX_NODES),
        pns_time_s: 60.0,
        probe_threads: threads,
        ..settings
    })
    .decide_move(board, side)
    .expect("a move");
    (choice.mv, choice.path)
}

fn alphabeta(settings: &Value, threads: u8, board: &Board, side: Stone) -> Choice {
    let outcome = AlphaBetaBrain::new(AlphaBetaSettings {
        // The other policies compare the breakers on one thread.
        defence_policy: DefencePolicy::Baseline,
        breaker_probes: BreakerProbes {
            pns_nodes: 10_000,
            time_s: 60.0,
            threads,
        },
        ..common::alphabeta_spec(settings)
    })
    .search(board, side)
    .expect("a move");
    (outcome.best_move, outcome.path)
}

/// Compares the threads on the cases of `part`; returns the number of
/// `threat` cases after the opponent's VCF and after its PNS or VCT, each
/// with PNS and with VCT probes, and of `alphabeta` cases.
fn check_part(part: usize) -> [usize; 5] {
    let fixture = common::load("decision_paths.json");
    let plans = &fixture["plans"];
    let mut counts = [0; 5];
    for row in common::rows(&fixture, "positions")
        .iter()
        .skip(part)
        .step_by(PARTS)
    {
        let pos = common::board_of(&row["board_size"], &row["moves"]);
        let side = row.get("side").map_or(pos.to_move, |code| {
            Stone::from_code(code.as_u64().expect("stone code")).expect("a player")
        });
        for result in row["results"].as_array().expect("results") {
            let path = match result[4].as_str() {
                Some("vcf_aware_search") => 0,
                Some("vct_aware_search") => 2,
                Some("vcf_breaker") => 4,
                _ => continue,
            };
            if !result[2].is_null() {
                continue; // cut off by a time limit of clock reads
            }
            let brain = result[0].as_str().expect("brain");
            let settings = &plans[brain][result[1].as_str().expect("plan")];
            let choose = if brain == "threat" { threat } else { alphabeta };
            let serial = choose(settings, 1, &pos.board, side);
            for threads in [2, 4] {
                assert_eq!(
                    choose(settings, threads, &pos.board, side),
                    serial,
                    "{} {brain} {}, {threads} threads",
                    row["id"],
                    result[1]
                );
            }
            let vct = usize::from(settings["threat_search"] == "vct");
            counts[path + vct] += 1;
        }
    }
    counts
}

#[test]
fn part_0() {
    assert_eq!(check_part(0), [47, 13, 8, 4, 104]);
}

#[test]
fn part_1() {
    assert_eq!(check_part(1), [57, 0, 3, 0, 82]);
}

#[test]
fn part_2() {
    assert_eq!(check_part(2), [48, 0, 3, 0, 101]);
}

#[test]
fn part_3() {
    assert_eq!(check_part(3), [45, 0, 2, 0, 86]);
}

/// The position after `moves` on a 15x15 board, Black first, and the side
/// to move.
fn after(moves: &[(u8, u8)]) -> (Board, Stone) {
    let mut board = Board::new(15).expect("a valid size");
    let mut side = Stone::Black;
    for &(row, col) in moves {
        board = board
            .place_stone(Move::new(row, col), side)
            .expect("a free cell");
        side = side.opponent().expect("a player");
    }
    (board, side)
}

/// The result of `choose` and how often it read its clock, which shows
/// microseconds per read and so never reaches a limit.
fn count_reads<T>(choose: impl FnOnce(&dyn Fn() -> f64) -> T) -> (T, u32) {
    let reads = Cell::new(0_u32);
    let clock = || {
        reads.set(reads.get() + 1);
        f64::from(reads.get()) * 1e-6
    };
    let result = choose(&clock);
    (result, reads.get())
}

// Parallel probes read the real clock instead of the injected one, so most
// of the reads disappear when the probes run on threads.

#[test]
fn threat_probes_on_threads() {
    let (board, side) = after(&[
        (7, 9),
        (4, 10),
        (5, 5),
        (7, 6),
        (5, 6),
        (6, 10),
        (6, 7),
        (5, 10),
        (7, 10),
    ]);
    let run = |probe_threads| {
        let settings = ThreatSettings {
            probe_threads,
            ..ThreatSettings::default()
        };
        count_reads(|clock| {
            ThreatBrain::new(settings)
                .decide_with_clock(&board, side, clock)
                .expect("a move")
        })
    };
    let (serial, serial_reads) = run(1);
    let (parallel, parallel_reads) = run(2);
    assert_eq!(serial.path, Some(DecisionPath::VctAwareSearch));
    assert_eq!(parallel, serial);
    assert!(
        parallel_reads < serial_reads / 10,
        "{parallel_reads} reads on 2 threads, {serial_reads} on 1"
    );
}

#[test]
fn alphabeta_probes_on_threads() {
    let (board, side) = after(&[
        (10, 10),
        (4, 10),
        (10, 6),
        (5, 9),
        (10, 9),
        (5, 7),
        (10, 8),
        (10, 7),
        (11, 9),
        (3, 11),
    ]);
    let run = |threads| {
        let settings = AlphaBetaSettings {
            vcf_depth: 20,
            breaker_probes: BreakerProbes {
                pns_nodes: 10_000,
                threads,
                ..BreakerProbes::default()
            },
            ..AlphaBetaSettings::default()
        };
        count_reads(|clock| {
            AlphaBetaBrain::new(settings)
                .search_with_clock(&board, side, clock)
                .expect("a move")
        })
    };
    let (serial, serial_reads) = run(1);
    let (parallel, parallel_reads) = run(2);
    assert_eq!(serial.path, Some(DecisionPath::VcfBreaker));
    assert_eq!(
        (parallel.best_move, parallel.path),
        (serial.best_move, serial.path)
    );
    assert!(
        parallel_reads < serial_reads / 10,
        "{parallel_reads} reads on 2 threads, {serial_reads} on 1"
    );
}

/// The nodes allow each probe 10 s here; the time limit must end them.
#[test]
fn parallel_probes_keep_the_time_limit() {
    let (board, side) = after(&[(10, 6), (4, 9), (9, 9), (7, 7), (8, 9), (7, 8), (8, 10)]);
    let start = Instant::now();
    ThreatBrain::new(ThreatSettings {
        pns_nodes: 10_000_000,
        pns_time_s: 20.0,
        time_limit_s: 1.0,
        probe_threads: 4,
        ..ThreatSettings::default()
    })
    .decide_move(&board, side)
    .expect("a move");
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
}

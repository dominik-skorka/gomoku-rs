//! `probe_threads` (#68): with no time limit reached, `threat` and
//! `alphabeta` choose the same move and path on 1, 2 and 4 threads.
//!
//! The cases are those of `decision_paths.json` where the brain answers the
//! opponent's forced win, so that it probes its replies. They run on the
//! real clock, with time limits far above what they take and at most
//! [`MAX_NODES`] nodes per search.

mod common;

use gomoku_brain::{
    AlphaBetaBrain, AlphaBetaSettings, DecisionPath, DefencePolicy, ThreatBrain, ThreatSettings,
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
        vcf_breaker_pns_nodes: 10_000,
        vcf_breaker_time_s: 60.0,
        probe_threads: threads,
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

//! Decision paths against Python's (`decision_paths.json`, #46): the same
//! move and the same `decision_path` for `alphabeta` and `threat` on a
//! counting clock (the n-th read is `n * 2^-12` s), and no path for the
//! other brains.
//!
//! The cases are subsets of `threat.json`, `threat_timeout.json`,
//! `alphabeta_vcf.json` and `alphabeta_vcf_timeout.json`. Python ran them
//! with its diagnostics on, on a clock that does not count the reads its
//! diagnostics alone make, and checked that each run read the clock as
//! often as the plain run: the paths are those of the plain runs, which
//! Rust (without diagnostics) must give.

mod common;

use std::cell::Cell;
use std::collections::BTreeSet;

use gomoku_brain::{AlphaBetaBrain, DecisionPath, ThreatBrain, resolve_spec};
use gomoku_core::{Board, Move, Stone};
use serde_json::Value;

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// Parts the positions are split into, run in parallel by the test harness.
const PARTS: usize = 5;

/// The paths each brain must show in the fixture (the generator's
/// `PATH_COVERAGE`; the file opening book's are not ported).
const COVERAGE: [(&str, &[DecisionPath]); 2] = [
    (
        "alphabeta",
        &[
            DecisionPath::OpeningBook,
            DecisionPath::InstantWin,
            DecisionPath::VcfWin,
            DecisionPath::VcfBreaker,
            DecisionPath::VcfBlockNoBreaker,
            DecisionPath::VcfPrecheck,
            DecisionPath::PnsWin,
            DecisionPath::Alphabeta,
        ],
    ),
    (
        "threat",
        &[
            DecisionPath::ImmediateWin,
            DecisionPath::BlockImmediateWin,
            DecisionPath::VcfWin,
            DecisionPath::PnsWin,
            DecisionPath::VctWin,
            DecisionPath::VcfAwareSearch,
            DecisionPath::VctAwareSearch,
            DecisionPath::BlockFork,
            DecisionPath::ThreatTimeout,
            DecisionPath::ThreatFallbackTimeout,
            DecisionPath::ThreatReservedFallback,
            DecisionPath::Alphabeta,
            DecisionPath::OpeningBook,
        ],
    ),
];

/// The plan's settings, with `time_limit_s` set to `ticks` clock reads.
fn settings(plans: &Value, brain: &str, plan: &str, ticks: &Value) -> Value {
    let mut settings = plans[brain][plan].clone();
    if let Some(ticks) = ticks.as_u64() {
        let seconds = f64::from(u32::try_from(ticks).expect("ticks fit u32")) * TICK_S;
        settings
            .as_object_mut()
            .expect("settings object")
            .insert("time_limit_s".to_owned(), Value::from(seconds));
    }
    settings
}

/// The Python path of a result (`null` is `None`).
fn python_path(value: &Value) -> Option<DecisionPath> {
    value
        .as_str()
        .map(|name| name.parse().expect("a known decision path"))
}

/// Rust's move and path for one result on a fresh counting clock.
fn rust_choice(
    plans: &Value,
    result: &Value,
    board: &Board,
    side: Stone,
) -> (Move, Option<DecisionPath>) {
    let brain = result[0].as_str().expect("brain");
    let plan = result[1].as_str().expect("plan");
    let settings = settings(plans, brain, plan, &result[2]);
    let reads = Cell::new(0_u32);
    let clock = || {
        reads.set(reads.get() + 1);
        f64::from(reads.get()) * TICK_S
    };
    match brain {
        "threat" => {
            let choice = ThreatBrain::new(common::threat_settings(&settings))
                .decide_with_clock(board, side, &clock)
                .expect("a move");
            (choice.mv, choice.path)
        }
        "alphabeta" => {
            let outcome = AlphaBetaBrain::new(common::alphabeta_spec(&settings))
                .search_with_clock(board, side, &clock)
                .expect("a move");
            (outcome.best_move, outcome.path)
        }
        other => {
            let choice = resolve_spec("alias", &common::alias_table(other, &settings))
                .expect("a brain")
                .build(None)
                .decide(board, side);
            (choice.mv, choice.path)
        }
    }
}

/// Checks every result of the positions of `part`; returns their number.
fn check_part(part: usize) -> usize {
    let fixture = common::load("decision_paths.json");
    let plans = &fixture["plans"];
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), ROWS);
    let (mut cases, mut mismatches) = (0, Vec::new());
    for row in rows.iter().skip(part).step_by(PARTS) {
        let pos = common::board_of(&row["board_size"], &row["moves"]);
        // Rows for the side that is not to move name it.
        let side = row.get("side").map_or(pos.to_move, |code| {
            Stone::from_code(code.as_u64().expect("stone code")).expect("a player")
        });
        for result in row["results"].as_array().expect("results") {
            let got = rust_choice(plans, result, &pos.board, side);
            let want = (common::mv(&result[3]), python_path(&result[4]));
            if got != want {
                mismatches.push(format!(
                    "{} {} {} {}: Python (move, path) {want:?}, Rust {got:?}",
                    row["id"], result[0], result[1], result[2]
                ));
            }
            cases += 1;
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {cases} cases differ:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
    cases
}

/// Rows of the fixture.
const ROWS: usize = 784;

/// Results per part: a change in the fixture shows.
const PART_CASES: [usize; PARTS] = [970, 989, 975, 981, 891];

#[test]
fn the_parts_cover_every_case() {
    let fixture = common::load("decision_paths.json");
    let total: usize = common::rows(&fixture, "positions")
        .iter()
        .map(|row| row["results"].as_array().expect("results").len())
        .sum();
    assert_eq!(PART_CASES.iter().sum::<usize>(), total);
}

#[test]
fn every_path_occurs() {
    let fixture = common::load("decision_paths.json");
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for row in common::rows(&fixture, "positions") {
        for result in row["results"].as_array().expect("results") {
            if let Some(path) = result[4].as_str() {
                seen.insert((
                    result[0].as_str().expect("brain").to_owned(),
                    path.to_owned(),
                ));
            }
        }
    }
    for (brain, paths) in COVERAGE {
        for path in paths {
            assert!(
                seen.contains(&(brain.to_owned(), path.as_str().to_owned())),
                "no {brain} case with path {path}"
            );
        }
    }
    // Brains without paths never report one.
    assert!(
        seen.iter()
            .all(|(brain, _)| brain == "alphabeta" || brain == "threat"),
        "{seen:?}"
    );
}

#[test]
fn brains_without_paths_report_none() {
    let fixture = common::load("decision_paths.json");
    let rows = common::rows(&fixture, "positions");
    let mut checked = 0;
    for row in rows.iter().step_by(8) {
        let pos = common::board_of(&row["board_size"], &row["moves"]);
        if pos.board.is_full() {
            continue;
        }
        for (brain, settings) in [
            ("random", r"{}"),
            ("alphabeta_basic", r#"{"depth": 1}"#),
            ("minimax", r#"{"depth": 1}"#),
            ("negamax", r#"{"depth": 1}"#),
        ] {
            let settings: Value = serde_json::from_str(settings).expect("JSON");
            let choice = resolve_spec("alias", &common::alias_table(brain, &settings))
                .expect("a brain")
                .build(Some(7))
                .decide(&pos.board, pos.to_move);
            assert_eq!(choice.path, None, "{brain} at {}", row["id"]);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn decision_paths_match_python_part_0() {
    assert_eq!(check_part(0), PART_CASES[0]);
}

#[test]
fn decision_paths_match_python_part_1() {
    assert_eq!(check_part(1), PART_CASES[1]);
}

#[test]
fn decision_paths_match_python_part_2() {
    assert_eq!(check_part(2), PART_CASES[2]);
}

#[test]
fn decision_paths_match_python_part_3() {
    assert_eq!(check_part(3), PART_CASES[3]);
}

#[test]
fn decision_paths_match_python_part_4() {
    assert_eq!(check_part(4), PART_CASES[4]);
}

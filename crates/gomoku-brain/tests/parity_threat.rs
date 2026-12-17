//! `threat` moves against Python's (`threat.json`, #32): the same move and
//! the same number of clock reads on a counting clock (the n-th read is
//! `n * 2^-12` s; the PNS stages read it also without a time limit).
//!
//! The `threats.json` positions with the defaults, and in subsets with
//! VCT, the shipped `[brains.threat]` alias and other threat spaces; the
//! `defence.json` positions (the opponent has a VCF) with every defence
//! policy.

mod common;

use std::cell::Cell;

use gomoku_brain::ThreatBrain;

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// Parts the positions are split into, run in parallel by the test harness.
const PARTS: usize = 5;

/// Checks every result of the positions of `part`; returns their number.
fn check_part(part: usize) -> usize {
    let fixture = common::load("threat.json");
    let plans = &fixture["plans"];
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 651);
    let (mut cases, mut mismatches) = (0, Vec::new());
    for row in rows.iter().skip(part).step_by(PARTS) {
        let pos = common::board_of(&row["board_size"], &row["moves"]);
        for result in row["results"].as_array().expect("results") {
            let plan = result[0].as_str().expect("plan");
            let settings = common::threat_settings(&plans[plan]);
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get()) * TICK_S
            };
            let mv = ThreatBrain::new(settings)
                .choose_with_clock(&pos.board, pos.to_move, &clock)
                .expect("a move");
            let got = (mv, u64::from(reads.get()));
            let want = (common::mv(&result[1]), result[2].as_u64().expect("reads"));
            if got != want {
                mismatches.push(format!(
                    "{} {plan}: Python (move, reads) {want:?}, Rust {got:?}",
                    row["id"]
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

/// Results per part: a change in the fixture shows.
const PART_CASES: [usize; PARTS] = [396, 388, 388, 390, 390];

#[test]
fn the_parts_cover_every_case() {
    assert_eq!(PART_CASES.iter().sum::<usize>(), 1_952);
}

#[test]
fn threat_matches_python_part_0() {
    assert_eq!(check_part(0), PART_CASES[0]);
}

#[test]
fn threat_matches_python_part_1() {
    assert_eq!(check_part(1), PART_CASES[1]);
}

#[test]
fn threat_matches_python_part_2() {
    assert_eq!(check_part(2), PART_CASES[2]);
}

#[test]
fn threat_matches_python_part_3() {
    assert_eq!(check_part(3), PART_CASES[3]);
}

#[test]
fn threat_matches_python_part_4() {
    assert_eq!(check_part(4), PART_CASES[4]);
}

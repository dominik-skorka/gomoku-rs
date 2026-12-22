//! `alphabeta` with Python's VCF and PNS features against Python
//! (`alphabeta_vcf.json`, #33): the same move and the same number of clock
//! reads on a counting clock (the n-th read is `n * 2^-12` s; the root
//! stages read it also without a time limit).
//!
//! The `threats.json` positions with the root VCF pre-check (with and
//! without breaker probes), the selective PNS, the quiescence VCF and
//! Python's shipped `[brains.alphabeta]` and `[brains.alphabeta_depth_6]` aliases;
//! the `defence.json` positions (the opponent has a VCF) with every
//! defence policy; and every position again with the selective PNS for the
//! side that is not to move, where it proves attacks.

mod common;

use std::cell::Cell;

use gomoku_brain::AlphaBetaBrain;
use gomoku_core::Stone;

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// Parts the positions are split into, run in parallel by the test harness.
const PARTS: usize = 5;

/// Checks every result of the positions of `part`; returns their number.
fn check_part(part: usize) -> usize {
    let fixture = common::load("alphabeta_vcf.json");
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
            let plan = result[0].as_str().expect("plan");
            let brain = AlphaBetaBrain::new(common::alphabeta_spec(&plans[plan]));
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get()) * TICK_S
            };
            let outcome = brain
                .search_with_clock(&pos.board, side, &clock)
                .expect("a move");
            let got = (outcome.best_move, u64::from(reads.get()));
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

/// Positions in the fixture.
const ROWS: usize = 1_174;

/// Results per part: a change in the fixture shows.
const PART_CASES: [usize; PARTS] = [697, 689, 691, 690, 689];

#[test]
fn the_parts_cover_every_case() {
    assert_eq!(PART_CASES.iter().sum::<usize>(), 3_456);
}

#[test]
fn alphabeta_vcf_matches_python_part_0() {
    assert_eq!(check_part(0), PART_CASES[0]);
}

#[test]
fn alphabeta_vcf_matches_python_part_1() {
    assert_eq!(check_part(1), PART_CASES[1]);
}

#[test]
fn alphabeta_vcf_matches_python_part_2() {
    assert_eq!(check_part(2), PART_CASES[2]);
}

#[test]
fn alphabeta_vcf_matches_python_part_3() {
    assert_eq!(check_part(3), PART_CASES[3]);
}

#[test]
fn alphabeta_vcf_matches_python_part_4() {
    assert_eq!(check_part(4), PART_CASES[4]);
}

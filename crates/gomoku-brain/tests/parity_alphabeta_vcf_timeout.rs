//! The `alphabeta` time limit with Python's VCF and PNS features against
//! Python (`alphabeta_vcf_timeout.json`, #33): with the same counting
//! clock, the same move and the same number of clock reads, and the same
//! node count when the main search chose the move (a move decided at the
//! root has no node count in the fixture: Python's counter then holds the
//! last defence search's).

mod common;

use std::cell::Cell;

use gomoku_brain::AlphaBetaBrain;
use serde_json::Value;

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

#[test]
fn alphabeta_vcf_timeouts_match_python() {
    let fixture = common::load("alphabeta_vcf_timeout.json");
    let plans = &fixture["plans"];
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), ROWS);
    let (mut cases, mut timed_out, mut root, mut mismatches) = (0, 0, 0, Vec::new());
    for row in rows {
        let pos = common::board_of(&row["board_size"], &row["moves"]);
        for case in row["cases"].as_array().expect("cases") {
            let plan = case[0].as_str().expect("plan");
            let ticks = case[1].as_u64().expect("ticks");
            let mut params = plans[plan].clone();
            let limit = f64::from(u32::try_from(ticks).expect("ticks fit u32")) * TICK_S;
            params["time_limit_s"] = Value::from(limit);
            let brain = AlphaBetaBrain::new(common::alphabeta_spec(&params));
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get()) * TICK_S
            };
            let outcome = brain
                .search_with_clock(&pos.board, pos.to_move, &clock)
                .expect("a move");
            let python_nodes = case[3].as_u64();
            let got = (
                outcome.best_move,
                python_nodes.map(|_| outcome.nodes),
                u64::from(reads.get()),
            );
            let want = (
                common::mv(&case[2]),
                python_nodes,
                case[4].as_u64().expect("reads"),
            );
            if got.2 > ticks {
                timed_out += 1;
            }
            if python_nodes.is_none() {
                root += 1;
            }
            if got != want {
                mismatches.push(format!(
                    "{} {plan} limit {ticks}: Python (move, nodes, reads) {want:?}, Rust {got:?}",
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
    println!("{cases} cases, {timed_out} timed out, {root} decided at the root");
    assert_eq!(cases, CASES);
    assert!(timed_out > 0 && root > 0 && cases - root > 0);
}

/// Positions and cases in the fixture: a change shows.
const ROWS: usize = 103;
const CASES: usize = 1_161;

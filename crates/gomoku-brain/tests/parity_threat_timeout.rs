//! The `threat` time limit against Python's (`threat_timeout.json`, #32):
//! with the same counting clock (the n-th read is `n * 2^-12` s), the same
//! move and the same number of clock reads, for limits that stop every
//! stage and the fallback.

mod common;

use std::cell::Cell;

use gomoku_brain::ThreatBrain;
use serde_json::Value;

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

#[test]
fn threat_timeouts_match_python() {
    let fixture = common::load("threat_timeout.json");
    let plans = &fixture["plans"];
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 66);
    let (mut cases, mut timed_out, mut mismatches) = (0, 0, Vec::new());
    for row in rows {
        let pos = common::board_of(&row["board_size"], &row["moves"]);
        for case in row["cases"].as_array().expect("cases") {
            let plan = case[0].as_str().expect("plan");
            let ticks = case[1].as_u64().expect("ticks");
            let mut params = plans[plan].clone();
            let limit = f64::from(u32::try_from(ticks).expect("ticks fit u32")) * TICK_S;
            params["time_limit_s"] = Value::from(limit);
            let settings = common::threat_settings(&params);
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get()) * TICK_S
            };
            let mv = ThreatBrain::new(settings)
                .choose_with_clock(&pos.board, pos.to_move, &clock)
                .expect("a move");
            let got = (mv, u64::from(reads.get()));
            let want = (common::mv(&case[2]), case[3].as_u64().expect("reads"));
            if got.1 > ticks {
                timed_out += 1;
            }
            if got != want {
                mismatches.push(format!(
                    "{} {plan} limit {ticks}: Python (move, reads) {want:?}, Rust {got:?}",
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
    assert_eq!(cases, 913);
    // Both kinds of case are covered: cut by the limit, and completed.
    assert!(
        timed_out > 300 && cases - timed_out > 50,
        "{timed_out} timed out"
    );
}

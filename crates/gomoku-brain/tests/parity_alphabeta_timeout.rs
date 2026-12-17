//! The `alphabeta` time limit against Python's (`alphabeta_timeout.json`,
//! #20): with the same counting clock (the n-th read is `n * 2^-12` s),
//! the same move, the same node count and the same number of clock reads.
//! Equal reads and nodes show that the budget is checked at Python's
//! places, so a timeout cuts the search at the same node.

mod common;

use std::cell::Cell;

use gomoku_brain::AlphaBetaBrain;

/// Seconds per clock read in the fixture (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

#[test]
fn alphabeta_timeouts_match_python() {
    let positions = common::positions();
    let fixture = common::load("alphabeta_timeout.json");
    let rows = common::rows(&fixture, "cases");
    assert_eq!(rows.len(), 494);
    let (mut timed_out, mut mismatches) = (0, Vec::new());
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let pos = &positions[id];
        let settings = common::alphabeta_settings(&row["settings"]);
        let ticks = row["ticks"].as_f64().expect("ticks");
        assert_eq!(
            settings.time_limit_s,
            ticks * TICK_S,
            "{id}: fixture budget"
        );
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get()) * TICK_S
        };
        let outcome = AlphaBetaBrain::new(settings)
            .search_with_clock(&pos.board, pos.to_move, &clock)
            .expect("a move");
        let got = (outcome.best_move, outcome.nodes, u64::from(reads.get()));
        let want = (
            common::mv(&row["move"]),
            row["nodes"].as_u64().expect("nodes"),
            row["clock_reads"].as_u64().expect("reads"),
        );
        if f64::from(reads.get()) > ticks {
            timed_out += 1;
        }
        if got != want {
            mismatches.push(format!(
                "{id} {} ticks {ticks}: Python (move, nodes, reads) {want:?}, Rust {got:?}",
                row["settings"]
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} cases differ:\n{}",
        mismatches.len(),
        rows.len(),
        mismatches.join("\n")
    );
    // Both kinds of case are covered: cut by the limit, and completed.
    assert!(
        timed_out > 100 && rows.len() - timed_out > 100,
        "{timed_out} timed out"
    );
}

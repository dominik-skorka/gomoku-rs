//! The time limit of minimax and negamax against Python's
//! (`search_timeout.json`, #146): with the same counting clock (the n-th read
//! is `n * 2^-12` s), the same move and the same number of clock reads. Equal
//! reads show that the budget is checked at Python's places, so a timeout cuts
//! the search at the same position.

mod common;

use std::cell::Cell;

use gomoku_brain::{MinimaxBrain, NegamaxBrain, SearchSettings, TimedSearchSettings};

/// Seconds per clock read in the fixture (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

#[test]
fn timeouts_match_python() {
    let positions = common::positions();
    let fixture = common::load("search_timeout.json");
    let rows = common::rows(&fixture, "cases");
    let mut timed_out = 0;
    for row in rows {
        let pos = &positions[row["id"].as_str().expect("id")];
        let ticks = row["ticks"].as_f64().expect("ticks");
        let settings = TimedSearchSettings {
            search: SearchSettings::with_depth(3).expect("valid depth"),
            time_limit_s: ticks * TICK_S,
        };
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get()) * TICK_S
        };
        let mv = match row["brain"].as_str().expect("brain") {
            "minimax" => {
                MinimaxBrain::new(settings).choose_with_clock(&pos.board, pos.to_move, &clock)
            }
            _ => NegamaxBrain::new(settings)
                .search_with_clock(&pos.board, pos.to_move, &clock)
                .map(|outcome| outcome.best_move),
        };
        assert_eq!(mv, Ok(common::mv(&row["move"])), "{row}");
        assert_eq!(row["clock_reads"], reads.get(), "{row}");
        timed_out += usize::from(f64::from(reads.get()) > ticks);
    }
    // Both kinds of case are covered: cut by the limit, and completed.
    assert!(
        timed_out > 50 && rows.len() - timed_out > 50,
        "{timed_out} of {} timed out",
        rows.len()
    );
}

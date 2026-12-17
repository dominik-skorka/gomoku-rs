//! The `alphabeta` brain against Python's (`alphabeta.json`, JIT on, time
//! limit and VCF off): the chosen move for every position and settings
//! case. Only the move is a parity value (#18).

mod common;

use gomoku_brain::AlphaBetaBrain;

/// Parts the cases are split into, run in parallel by the test harness.
const PARTS: usize = 4;

/// Every `DETERMINISM_STEP`-th case is searched twice by the same brain.
const DETERMINISM_STEP: usize = 5;

/// Checks the cases whose index is `part` modulo [`PARTS`].
fn check_part(part: usize) {
    let positions = common::positions();
    let fixture = common::load("alphabeta.json");
    let rows = common::rows(&fixture, "cases");
    assert_eq!(rows.len(), 4010);
    let mut mismatches = Vec::new();
    let mut checked = 0;
    for (index, row) in rows.iter().enumerate().skip(part).step_by(PARTS) {
        let id = row["id"].as_str().expect("id");
        let pos = &positions[id];
        let brain = AlphaBetaBrain::new(common::alphabeta_settings(&row["settings"]));
        let want = common::mv(&row["move"]);
        let got = brain.choose(&pos.board, pos.to_move).expect("a move");
        if index % DETERMINISM_STEP == 0 {
            let again = brain.choose(&pos.board, pos.to_move).expect("a move");
            assert_eq!(got, again, "{id} {}: not deterministic", row["settings"]);
        }
        if got != want {
            mismatches.push(format!(
                "{id} {}: Python {want:?}, Rust {got:?}",
                row["settings"]
            ));
        }
        checked += 1;
    }
    assert!(
        mismatches.is_empty(),
        "{} of {checked} cases differ:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn alphabeta_moves_match_python_part_0() {
    check_part(0);
}

#[test]
fn alphabeta_moves_match_python_part_1() {
    check_part(1);
}

#[test]
fn alphabeta_moves_match_python_part_2() {
    check_part(2);
}

#[test]
fn alphabeta_moves_match_python_part_3() {
    check_part(3);
}

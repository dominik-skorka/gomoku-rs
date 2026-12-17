//! The `alphabeta` brain against Python's (`alphabeta.json`, JIT on, time
//! limit and VCF off): the chosen move for every position and settings
//! case. Only the move is a parity value (#18).

mod common;

use gomoku_brain::{AlphaBetaBrain, AlphaBetaSettings, EvaluatorName};
use serde_json::Value;

/// Settings from a fixture row: the defaults with the row's fields.
fn settings(row: &Value) -> AlphaBetaSettings {
    let mut s = AlphaBetaSettings::default();
    for (key, value) in row.as_object().expect("settings object") {
        let small = || u8::try_from(common::num(value)).expect("fits u8");
        let flag = || value.as_bool().expect("bool");
        let margin = || value.as_i64().expect("integer");
        match key.as_str() {
            "depth" => s.depth = small(),
            "threat_ordering" => s.threat_ordering = flag(),
            "threat_extensions" => s.threat_extensions = small(),
            "null_move_pruning" => s.null_move_pruning = flag(),
            "null_move_reduction" => s.null_move_reduction = small(),
            "lmr" => s.lmr = flag(),
            "lmr_threshold" => s.lmr_threshold = common::num(value),
            "lmr_min_depth" => s.lmr_min_depth = small(),
            "early_game_radius" => s.early_game_radius = common::num(value),
            "early_game_threshold" => s.early_game_threshold = common::num(value),
            "early_game_max_candidates" => s.early_game_max_candidates = common::num(value),
            "early_game_lmr_threshold" => s.early_game_lmr_threshold = common::num(value),
            "early_game_futility_margin" => s.early_game_futility_margin = margin(),
            "max_candidates" => s.max_candidates = common::num(value),
            "futility_margin" => s.futility_margin = margin(),
            "eval_ordering_depth" => s.eval_ordering_depth = small(),
            "evaluator" => {
                s.evaluator = value
                    .as_str()
                    .expect("name")
                    .parse::<EvaluatorName>()
                    .expect("known evaluator");
            }
            other => panic!("unknown setting {other}"),
        }
    }
    s
}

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
        let brain = AlphaBetaBrain::new(settings(&row["settings"]));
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

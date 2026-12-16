//! `pattern` and `pattern_open3` scores against Python (`evaluate.json`).

mod common;

use gomoku_brain::{Evaluator, EvaluatorName};
use gomoku_core::Stone;

#[test]
fn evaluations_match_python() {
    let positions = common::positions();
    let fixture = common::load("evaluate.json");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), positions.len());
    let mut checked = 0;
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let board = &positions[id].board;
        for evaluator in EvaluatorName::ALL {
            let pair = &row["scores"][evaluator.name()];
            for (i, stone) in [Stone::Black, Stone::White].into_iter().enumerate() {
                let expected = pair[i].as_i64().expect("integer score");
                assert_eq!(
                    evaluator.evaluator().evaluate(board, stone),
                    expected,
                    "{id} {evaluator} {stone:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 400, "only {checked} scores checked");
}

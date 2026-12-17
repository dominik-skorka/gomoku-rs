//! The `alphabeta` quiescence search and `find_winning_move` against
//! Python's (`quiescence.json`, JIT on, `qs_vcf_depth = 0`).
//!
//! Only the scores are parity values (decision 2026-12-16, #17); the node
//! counts in the fixture are printed on a mismatch to help find it.

mod common;

use gomoku_brain::alphabeta_quiescence::{INFINITY, QuiesceCtx, quiesce};
use gomoku_brain::threat_detect::find_winning_move;
use gomoku_brain::{EvaluatorName, SearchState};
use gomoku_core::{BoardView, Stone};
use serde_json::Value;

fn int(value: &Value) -> i64 {
    value.as_i64().expect("integer")
}

/// A window bound: `null` is infinite.
fn bound(value: &Value, infinite: i64) -> i64 {
    if value.is_null() {
        infinite
    } else {
        int(value)
    }
}

#[test]
fn quiescence_scores_match_python() {
    let positions = common::positions();
    let fixture = common::load("quiescence.json");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 209);
    let mut cases = 0;
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let pos = &positions[id];
        let name: EvaluatorName = row["evaluator"]
            .as_str()
            .expect("evaluator")
            .parse()
            .expect("known evaluator");
        let evaluator = name.evaluator();
        for (code, side) in row["sides"].as_object().expect("sides") {
            let stone = Stone::from_code(code.parse().expect("code")).expect("a stone");
            let mut state = SearchState::from_board(&pos.board, stone);
            let before = (state.cells().to_vec(), state.ply(), state.zobrist());

            let want = (!side["winning_move"].is_null()).then(|| common::mv(&side["winning_move"]));
            assert_eq!(
                find_winning_move(&state, stone),
                want,
                "{id} {stone:?} winning move"
            );
            assert_eq!(
                gomoku_brain::Evaluator::evaluate(&evaluator, &state, stone),
                int(&side["stand_pat"]),
                "{id} {stone:?} stand pat"
            );

            for case in side["cases"].as_array().expect("cases") {
                let depth = i32::try_from(int(&case[0])).expect("depth");
                let forced = u32::try_from(int(&case[1])).expect("forced plies");
                let alpha = bound(&case[2], -INFINITY);
                let beta = bound(&case[3], INFINITY);
                let mut ctx = QuiesceCtx::new(&evaluator);
                let score = quiesce(&mut state, alpha, beta, stone, &mut ctx, depth, forced);
                assert_eq!(
                    score,
                    Ok(int(&case[4])),
                    "{id} {stone:?} depth {depth} forced {forced} window ({alpha}, {beta}); nodes {} vs Python {}",
                    ctx.nodes,
                    int(&case[5])
                );
                assert_eq!(
                    (state.cells().to_vec(), state.ply(), state.zobrist()),
                    before,
                    "{id} restored"
                );
                cases += 1;
            }
        }
    }
    assert!(cases > 14_000, "{cases} cases");
}

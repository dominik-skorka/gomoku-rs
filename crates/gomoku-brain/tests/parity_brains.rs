//! Moves chosen by minimax and negamax against Python (`brains.json`).

mod common;

use gomoku_brain::{MinimaxBrain, NegamaxBrain, SearchSettings};

#[test]
fn chosen_moves_match_python() {
    let positions = common::positions();
    let fixture = common::load("brains.json");
    let mut depth3 = 0;
    for case in common::rows(&fixture, "cases") {
        let id = case["id"].as_str().expect("id");
        let depth = u8::try_from(common::num(&case["depth"])).expect("depth");
        let evaluator = case["evaluator"]
            .as_str()
            .expect("evaluator")
            .parse()
            .expect("known evaluator");
        let settings =
            SearchSettings::new(depth, evaluator, gomoku_brain::MoveGeneratorName::default())
                .expect("valid settings");
        let pos = &positions[id];
        let chosen = match case["brain"].as_str().expect("brain") {
            "minimax" => MinimaxBrain::new(settings).choose(&pos.board, pos.to_move),
            "negamax" => NegamaxBrain::new(settings).choose(&pos.board, pos.to_move),
            other => panic!("unexpected brain {other}"),
        };
        assert_eq!(chosen, Ok(common::mv(&case["move"])), "{case}");
        if depth == 3 {
            depth3 += 1;
        }
    }
    assert!(depth3 >= 12, "only {depth3} depth-3 cases");
}

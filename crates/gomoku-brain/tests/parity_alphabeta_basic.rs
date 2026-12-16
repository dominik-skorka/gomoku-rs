//! `alphabeta_basic` against negamax on the parity positions: the same move
//! as Python's negamax (`brains.json`), the same score as the Rust negamax,
//! and fewer positions searched.

mod common;

use gomoku_brain::{AlphaBetaBasicBrain, MoveGeneratorName, NegamaxBrain, SearchSettings};

#[test]
fn same_move_and_score_as_negamax_with_fewer_nodes() {
    let positions = common::positions();
    let fixture = common::load("brains.json");
    let mut cases = 0;
    // Node totals by depth (index = depth): alpha-beta, negamax.
    let mut pruned_nodes = [0_u64; 5];
    let mut full_nodes = [0_u64; 5];
    for case in common::rows(&fixture, "cases") {
        if case["brain"].as_str() != Some("negamax") {
            continue;
        }
        let id = case["id"].as_str().expect("id");
        let depth = u8::try_from(common::num(&case["depth"])).expect("depth");
        let evaluator = case["evaluator"]
            .as_str()
            .expect("evaluator")
            .parse()
            .expect("known evaluator");
        let settings = SearchSettings::new(depth, evaluator, MoveGeneratorName::default())
            .expect("valid settings");
        let pos = &positions[id];
        let pruned = AlphaBetaBasicBrain::new(settings)
            .search(&pos.board, pos.to_move)
            .expect("the board has free cells");
        let full = NegamaxBrain::new(settings)
            .search(&pos.board, pos.to_move)
            .expect("the board has free cells");
        assert_eq!(pruned.best_move, common::mv(&case["move"]), "{case}");
        assert_eq!(pruned.score, full.score, "{case}");
        assert!(pruned.nodes <= full.nodes, "{case}: {pruned:?} {full:?}");
        let d = usize::from(depth);
        pruned_nodes[d] += pruned.nodes;
        full_nodes[d] += full.nodes;
        cases += 1;
    }
    assert_eq!(cases, 579, "negamax cases in brains.json");
    for depth in 2..=4 {
        println!(
            "depth {depth}: alphabeta_basic {} nodes, negamax {} nodes",
            pruned_nodes[depth], full_nodes[depth]
        );
        assert!(
            pruned_nodes[depth] < full_nodes[depth],
            "no pruning at depth {depth}"
        );
    }
    // Depth 1 has nothing to prune: every root move is a leaf.
    assert_eq!(pruned_nodes[1], full_nodes[1]);
}

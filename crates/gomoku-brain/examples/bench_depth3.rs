//! Time of one depth-3 move of minimax, negamax, `alphabeta_basic` and
//! `alphabeta` (other settings default) on a
//! 15x15 middle-game position (8 stones), with the positions searched. Not a CI gate; run with
//! `cargo run --release -p gomoku-brain --example bench_depth3`.
//!
//! The same position takes about 22 s a move in Python (JIT on), see #4.

use std::time::Instant;

use gomoku_brain::{
    AlphaBetaBasicBrain, AlphaBetaBrain, AlphaBetaSettings, MinimaxBrain, NegamaxBrain,
    SearchSettings,
};
use gomoku_core::{Board, Move, Stone};

const OPENING: [(u8, u8); 8] = [
    (7, 7),
    (7, 8),
    (8, 8),
    (6, 6),
    (8, 7),
    (9, 9),
    (6, 8),
    (8, 6),
];

fn main() {
    let mut board = Board::new(15).expect("15 is a valid size");
    let mut stone = Stone::Black;
    for (row, col) in OPENING {
        board = board
            .place_stone(Move::new(row, col), stone)
            .expect("the opening cells are distinct");
        stone = stone.opponent().expect("a side to move");
    }
    let settings = SearchSettings::with_depth(3).expect("3 is a valid depth");
    let runs = 5;
    for name in ["minimax", "negamax", "alphabeta_basic", "alphabeta"] {
        let mut times = Vec::with_capacity(runs);
        let mut chosen = None;
        let mut nodes = None;
        for _ in 0..runs {
            let start = Instant::now();
            let mv = match name {
                "minimax" => MinimaxBrain::new(settings).choose(&board, stone),
                "negamax" => NegamaxBrain::new(settings)
                    .search(&board, stone)
                    .map(|outcome| {
                        nodes = Some(outcome.nodes);
                        outcome.best_move
                    }),
                "alphabeta_basic" => AlphaBetaBasicBrain::new(settings)
                    .search(&board, stone)
                    .map(|outcome| {
                        nodes = Some(outcome.nodes);
                        outcome.best_move
                    }),
                _ => AlphaBetaBrain::new(AlphaBetaSettings {
                    depth: 3,
                    ..AlphaBetaSettings::default()
                })
                .search(&board, stone)
                .map(|outcome| {
                    nodes = Some(outcome.nodes);
                    outcome.best_move
                }),
            }
            .expect("the board has free cells");
            times.push(start.elapsed().as_secs_f64());
            chosen = Some(mv);
        }
        times.sort_by(f64::total_cmp);
        let mv = chosen.expect("at least one run");
        let nodes = nodes.map_or_else(String::new, |n| format!(", {n} nodes"));
        println!(
            "{name} depth 3: move {} median {:.3} s (min {:.3} s, max {:.3} s, {runs} runs{nodes})",
            mv.position(),
            times[runs / 2],
            times[0],
            times[runs - 1]
        );
    }
}

//! Time and peak memory of the proof-number search at 10,000 nodes (the
//! `threat` brain's default `pns_nodes`) and 200,000 nodes (the shipped
//! `selective_pns_nodes`), for both sides of two positions. Not a CI gate;
//! run with `cargo run --release -p gomoku-brain --example pns_bench`.
//!
//! The peak resident memory (`VmHWM` from `/proc/self/status`, Linux only)
//! never decreases, so read it in the order printed.

use std::time::Instant;

use gomoku_brain::SearchState;
use gomoku_brain::pns::{PnsLimits, pns_threat_status};
use gomoku_brain::search_budget::{SearchBudget, monotonic_clock};
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_core::{Board, Move, Stone};

/// The 15x15 middle-game opening of `bench_depth3` (Black first).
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

/// Fixture position "game 0 n9" (9x9, Black first): White's search stays
/// unknown at 10,000 nodes.
const GAME_0_N9: [(u8, u8); 9] = [
    (4, 4),
    (2, 2),
    (3, 4),
    (2, 4),
    (3, 5),
    (2, 3),
    (2, 5),
    (4, 3),
    (1, 4),
];

fn board(size: usize, moves: &[(u8, u8)]) -> Board {
    let mut board = Board::new(size).expect("a valid size");
    let mut stone = Stone::Black;
    for &(row, col) in moves {
        board = board
            .place_stone(Move::new(row, col), stone)
            .expect("the cells are distinct");
        stone = stone.opponent().expect("a side to move");
    }
    board
}

fn peak_memory() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmHWM:"))
                .map(|line| line.trim_start_matches("VmHWM:").trim().to_owned())
        })
        .unwrap_or_else(|| "n/a".to_owned())
}

fn main() {
    let positions = [
        ("15x15 opening", board(15, &OPENING)),
        ("game 0 n9", board(9, &GAME_0_N9)),
    ];
    let clock = monotonic_clock();
    let space = ThreatSpace::default();
    println!("start: peak memory {}", peak_memory());
    for max_nodes in [10_000, 200_000] {
        for (name, board) in &positions {
            for stone in [Stone::Black, Stone::White] {
                let to_move = if board.stone_count() % 2 == 0 {
                    Stone::Black
                } else {
                    Stone::White
                };
                let mut state = SearchState::from_board(board, to_move);
                let limits = PnsLimits {
                    max_nodes,
                    max_time_s: 600.0,
                    ..PnsLimits::default()
                };
                let start = Instant::now();
                let status = pns_threat_status(
                    &mut state,
                    stone,
                    &limits,
                    &space,
                    SearchBudget::start(0.0, &clock),
                );
                println!(
                    "{max_nodes} nodes, {name}, {stone:?}: {status:?} in {:.3} s, peak memory {}",
                    start.elapsed().as_secs_f64(),
                    peak_memory()
                );
            }
        }
    }
}

//! Win and draw detection against Python's `get_game_status` (rules.json).

mod common;

use common::{coord, load, num};
use gomoku_core::{Board, GameResult, Move, Stone, game_status};
use serde_json::Value;

fn expected_status(value: &Value) -> Option<GameResult> {
    if value.is_null() {
        return None;
    }
    let winner = value["winner"]
        .as_u64()
        .map(|code| Stone::from_code(code).expect("fixture stone code"));
    let winning_moves = value["winning_moves"].as_array().map(|cells| {
        cells
            .iter()
            .map(|cell| Move::new(coord(&cell[0]), coord(&cell[1])))
            .collect()
    });
    Some(GameResult {
        winner,
        winning_moves,
    })
}

#[test]
fn game_status_matches_python_after_every_move() {
    let fixture = load("rules.json");
    let cases = fixture["cases"].as_array().expect("cases array");
    assert!(
        cases.len() > 300,
        "fixture unexpectedly small: {}",
        cases.len()
    );
    let mut checked = 0;
    for case in cases {
        let name = case["name"].as_str().expect("case name");
        let win_length = num(&case["win_length"]);
        let mut board = Board::new(num(&case["board_size"])).expect("fixture board size");
        let moves = case["moves"].as_array().expect("moves");
        let statuses = case["status"].as_array().expect("status");
        assert_eq!(moves.len(), statuses.len(), "{name}");
        for (index, (m, status)) in moves.iter().zip(statuses).enumerate() {
            let stone = Stone::from_code(m[0].as_u64().expect("stone")).expect("stone code");
            let mv = Move::new(coord(&m[1]), coord(&m[2]));
            board = board
                .place_stone(mv, stone)
                .unwrap_or_else(|e| panic!("{name} move {index}: {e}"));
            assert_eq!(
                game_status(&board, mv, win_length),
                expected_status(status),
                "{name}, after move {index} ({mv})"
            );
            checked += 1;
        }
    }
    assert!(checked > 5_000, "only {checked} positions checked");
}

//! Helpers shared by the parity tests.

// Each test binary includes this module and uses a different subset.
#![allow(dead_code, reason = "shared by several test binaries")]

use std::collections::HashMap;
use std::path::PathBuf;

use gomoku_core::{Board, Move, Stone};
use serde_json::Value;

/// `tests/fixtures/parity` at the workspace root.
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/parity")
}

/// A parsed JSON fixture.
pub fn load(name: &str) -> Value {
    let path = fixture_dir().join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A JSON number as `usize`.
pub fn num(value: &Value) -> usize {
    usize::try_from(value.as_u64().expect("non-negative integer")).expect("fits usize")
}

/// A JSON `[row, col]` as a move.
pub fn mv(value: &Value) -> Move {
    let coord = |i: usize| u8::try_from(num(&value[i])).expect("coordinate fits u8");
    Move::new(coord(0), coord(1))
}

/// A parity position: the board and the side to move.
pub struct Position {
    pub board: Board,
    pub to_move: Stone,
}

/// `positions.json` by id.
pub fn positions() -> HashMap<String, Position> {
    let fixture = load("positions.json");
    let mut out = HashMap::new();
    for pos in fixture["positions"].as_array().expect("positions") {
        let mut board = Board::new(num(&pos["board_size"])).expect("valid size");
        let moves = pos["moves"].as_array().expect("moves");
        for m in moves {
            let stone = Stone::from_code(m[0].as_u64().expect("stone")).expect("stone code");
            let at = Move::new(
                u8::try_from(num(&m[1])).expect("row"),
                u8::try_from(num(&m[2])).expect("col"),
            );
            board = board.place_stone(at, stone).expect("legal fixture move");
        }
        let to_move = if moves.len() % 2 == 0 {
            Stone::Black
        } else {
            Stone::White
        };
        let id = pos["id"].as_str().expect("id").to_owned();
        assert!(
            out.insert(id.clone(), Position { board, to_move })
                .is_none(),
            "duplicate {id}"
        );
    }
    out
}

/// Fixture rows: `fixture[key]`.
pub fn rows<'a>(fixture: &'a Value, key: &str) -> &'a Vec<Value> {
    fixture[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} array"))
}

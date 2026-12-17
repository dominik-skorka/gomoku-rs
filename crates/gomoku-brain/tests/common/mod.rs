//! Helpers shared by the parity tests.

// Each test binary includes this module and uses a different subset.
#![allow(dead_code, reason = "shared by several test binaries")]

use std::collections::HashMap;
use std::path::PathBuf;

use gomoku_brain::{AlphaBetaSettings, BrainSpec, EvaluatorName, ThreatSettings, resolve_spec};
use gomoku_core::{Board, Move, Stone};
use serde_json::Value;
use toml::{Table, Value as Toml};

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
        let to_move = if moves.len().is_multiple_of(2) {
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

/// `alphabeta` settings from a fixture row: the defaults with the row's
/// fields.
pub fn alphabeta_settings(row: &Value) -> AlphaBetaSettings {
    let mut s = AlphaBetaSettings::default();
    for (key, value) in row.as_object().expect("settings object") {
        let small = || u8::try_from(num(value)).expect("fits u8");
        let flag = || value.as_bool().expect("bool");
        let margin = || value.as_i64().expect("integer");
        match key.as_str() {
            "depth" => s.depth = small(),
            "threat_ordering" => s.threat_ordering = flag(),
            "threat_extensions" => s.threat_extensions = small(),
            "null_move_pruning" => s.null_move_pruning = flag(),
            "null_move_reduction" => s.null_move_reduction = small(),
            "lmr" => s.lmr = flag(),
            "lmr_threshold" => s.lmr_threshold = num(value),
            "lmr_min_depth" => s.lmr_min_depth = small(),
            "early_game_radius" => s.early_game_radius = num(value),
            "early_game_threshold" => s.early_game_threshold = num(value),
            "early_game_max_candidates" => s.early_game_max_candidates = num(value),
            "early_game_lmr_threshold" => s.early_game_lmr_threshold = num(value),
            "early_game_futility_margin" => s.early_game_futility_margin = margin(),
            "max_candidates" => s.max_candidates = num(value),
            "futility_margin" => s.futility_margin = margin(),
            "eval_ordering_depth" => s.eval_ordering_depth = small(),
            "time_limit_s" => s.time_limit_s = value.as_f64().expect("seconds"),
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

/// A board from fixture moves `[[stone, row, col], ...]` and the side to
/// move after them.
pub fn board_of(size: &Value, moves: &Value) -> Position {
    let mut board = Board::new(num(size)).expect("valid size");
    let moves = moves.as_array().expect("moves");
    for m in moves {
        let stone = Stone::from_code(m[0].as_u64().expect("stone")).expect("stone code");
        let at = Move::new(
            u8::try_from(num(&m[1])).expect("row"),
            u8::try_from(num(&m[2])).expect("col"),
        );
        board = board.place_stone(at, stone).expect("legal fixture move");
    }
    let to_move = if moves.len().is_multiple_of(2) {
        Stone::Black
    } else {
        Stone::White
    };
    Position { board, to_move }
}

/// A JSON value as the TOML value `gomoku.toml` would hold.
pub fn to_toml(value: &Value) -> Toml {
    match value {
        Value::Bool(b) => Toml::Boolean(*b),
        Value::Number(n) => n
            .as_i64()
            .map_or_else(|| Toml::Float(n.as_f64().expect("number")), Toml::Integer),
        Value::String(s) => Toml::String(s.clone()),
        Value::Array(items) => Toml::Array(items.iter().map(to_toml).collect()),
        Value::Object(map) => {
            Toml::Table(map.iter().map(|(k, v)| (k.clone(), to_toml(v))).collect())
        }
        Value::Null => panic!("null is not representable in TOML"),
    }
}

/// `[brains.alias]` with `type = brain_type` and the fixture's settings.
pub fn alias_table(brain_type: &str, settings: &Value) -> Table {
    let mut alias = Table::new();
    alias.insert("type".into(), Toml::String(brain_type.into()));
    for (key, value) in settings.as_object().expect("settings object") {
        alias.insert(key.clone(), to_toml(value));
    }
    Table::from_iter([("alias".to_owned(), Toml::Table(alias))])
}

/// `threat` settings from a fixture table, through the registry (as
/// Python's fixtures build them, through `resolve_brain`).
pub fn threat_settings(settings: &Value) -> ThreatSettings {
    match resolve_spec("alias", &alias_table("threat", settings)) {
        Ok(BrainSpec::Threat(s)) => s,
        other => panic!("{settings}: {other:?}"),
    }
}

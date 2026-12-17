//! The threat-detection scans against Python's JIT kernels (`threats.json`),
//! on a `Board` and on a `SearchState` of each position.

mod common;

use std::collections::BTreeSet;

use gomoku_brain::SearchState;
use gomoku_brain::evaluate::find_fork_cells;
use gomoku_brain::threat_detect::{
    Immediate, count_distinct_three_cells, find_four_threats, find_three_threats,
    has_any_four_threat, has_unblockable_four, line_cells, probe_immediate,
};
use gomoku_brain::threat_space::{DEFAULT_THREAT_SPACE, RUNS_ONLY_THREAT_SPACE, ThreatSpace};
use gomoku_core::{Board, BoardView, DIRECTIONS, Move, SearchBoard, Stone};
use serde_json::Value;

/// Caps of `count_distinct_three_cells`, as in the generator's `THREAT_CAPS`.
const CAPS: [usize; 5] = [0, 1, 2, 3, 99];

fn moves(value: &Value) -> Vec<Move> {
    value
        .as_array()
        .expect("move list")
        .iter()
        .map(common::mv)
        .collect()
}

fn stone_of(value: &Value) -> Stone {
    Stone::from_code(value.as_u64().expect("stone")).expect("stone code")
}

/// A fixture move `[stone, row, col]`.
fn played(m: &Value) -> (Stone, Move) {
    let coord = |i: usize| u8::try_from(common::num(&m[i])).expect("coordinate");
    (stone_of(&m[0]), Move::new(coord(1), coord(2)))
}

fn board_of(size: usize, list: &Value) -> Board {
    list.as_array()
        .expect("moves")
        .iter()
        .fold(Board::new(size).expect("valid size"), |b, m| {
            let (s, at) = played(m);
            b.place_stone(at, s).expect("legal fixture move")
        })
}

fn to_move(list: &Value) -> Stone {
    if list.as_array().expect("moves").len().is_multiple_of(2) {
        Stone::Black
    } else {
        Stone::White
    }
}

/// Every scan of one stone and `split` against the expected values.
fn check_scans(id: &str, view: &dyn BoardView, stone: Stone, split: bool, expected: &Value) {
    let what = format!("{id} {stone:?} split={split}");
    let fours: Vec<Value> = find_four_threats(view, stone, split)
        .into_iter()
        .map(|(a, d)| {
            let d = d.map_or(Value::Null, |d| serde_json::json!([d.row, d.col]));
            serde_json::json!([a.row, a.col, d])
        })
        .collect();
    assert_eq!(&Value::from(fours), &expected["fours"], "{what} fours");
    let threes: Vec<Value> = find_three_threats(view, stone, split)
        .into_iter()
        .map(|(a, d)| {
            let d: Vec<Value> = d
                .iter()
                .map(|m| serde_json::json!([m.row, m.col]))
                .collect();
            serde_json::json!([a.row, a.col, d])
        })
        .collect();
    assert_eq!(&Value::from(threes), &expected["threes"], "{what} threes");
    assert_eq!(
        Value::Bool(has_any_four_threat(view, stone, split)),
        expected["has_four"],
        "{what} has_four"
    );
    assert_eq!(
        Value::Bool(has_unblockable_four(view, stone, split)),
        expected["has_unblockable"],
        "{what} has_unblockable"
    );
    let distinct: Vec<usize> = CAPS
        .iter()
        .map(|&cap| count_distinct_three_cells(view, stone, cap, split))
        .collect();
    let want: Vec<usize> = expected["distinct_threes"]
        .as_array()
        .expect("counts")
        .iter()
        .map(common::num)
        .collect();
    assert_eq!(distinct, want, "{what} distinct_threes");
    assert_eq!(
        find_fork_cells(view, stone, split),
        moves(&expected["forks"]),
        "{what} forks"
    );
}

fn check_immediate(id: &str, view: &dyn BoardView, stone: Stone, expected: &Value) {
    let got = probe_immediate(view, stone).map(|found| {
        let (tag, mv) = match found {
            Immediate::Win(mv) => ("instant_win", mv),
            Immediate::Block(mv) => ("instant_block", mv),
        };
        serde_json::json!([tag, mv.row, mv.col])
    });
    assert_eq!(
        got.unwrap_or(Value::Null),
        *expected,
        "{id} {stone:?} immediate"
    );
}

fn check_line_cells(id: &str, view: &dyn BoardView, expected: &[Value]) {
    for row in expected {
        let at = (common::num(&row[0]), common::num(&row[1]));
        let dir = DIRECTIONS[common::num(&row[2])];
        let stone = stone_of(&row[3]);
        let (count, open, ends) = line_cells(view, at, dir, stone);
        let ends: Vec<Value> = ends
            .iter()
            .map(|&(r, c)| serde_json::json!([r, c]))
            .collect();
        assert_eq!(
            serde_json::json!([count, open, ends]),
            serde_json::json!([row[4], row[5], row[6]]),
            "{id} line_cells {row}"
        );
    }
}

/// Fork cells after extra moves on the state, compared as sets: Rust walks
/// the stones row-major, Python in the order placed (#28, option B).
fn check_forks_after(id: &str, state: &mut SearchState, expected: &[Value]) {
    let mut made = 0;
    for case in expected {
        let extra = case["extra"].as_array().expect("extra moves");
        while made < extra.len() {
            let (s, at) = played(&extra[made]);
            state.make(at, s).expect("empty extra move");
            made += 1;
        }
        let stone = stone_of(&case["stone"]);
        let split = case["split"].as_bool().expect("split");
        let got: BTreeSet<Move> = find_fork_cells(&*state, stone, split).into_iter().collect();
        let want: BTreeSet<Move> = moves(&case["cells"]).into_iter().collect();
        assert_eq!(
            got, want,
            "{id} forks after {extra:?} {stone:?} split={split}"
        );
    }
    for _ in 0..made {
        state.unmake().expect("a move to undo");
    }
}

#[test]
fn threat_scans_match_python() {
    let fixture = common::load("threats.json");
    let rows = common::rows(&fixture, "positions");
    assert!(rows.len() >= 500, "{} positions", rows.len());
    let (mut lines, mut after) = (0, 0);
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let board = board_of(common::num(&row["board_size"]), &row["moves"]);
        let mut state = SearchState::from_board(&board, to_move(&row["moves"]));
        let hash = state.zobrist();
        for stone in [Stone::Black, Stone::White] {
            let expected = &row["sides"][stone.code().to_string()];
            for (key, split) in [("straight", false), ("split", true)] {
                check_scans(id, &board, stone, split, &expected[key]);
                check_scans(id, &state, stone, split, &expected[key]);
            }
            check_immediate(id, &board, stone, &expected["immediate"]);
            check_immediate(id, &state, stone, &expected["immediate"]);
        }
        if let Some(expected) = row.get("line_cells") {
            let expected = expected.as_array().expect("line cells");
            check_line_cells(id, &board, expected);
            lines += expected.len();
        }
        if let Some(expected) = row.get("forks_after") {
            let expected = expected.as_array().expect("fork cases");
            check_forks_after(id, &mut state, expected);
            after += expected.len();
        }
        assert_eq!(state.zobrist(), hash, "{id}: state restored");
        assert_eq!(state.to_board(), board, "{id}: state restored");
    }
    assert!(lines > 1_000, "{lines} line_cells cases");
    assert!(after > 500, "{after} forks_after cases");
}

/// `ThreatSpace` as Python's `dataclasses.fields` order and `asdict`.
/// Destructured without `..`, so a new Rust field fails to compile here.
fn space_fields(space: &ThreatSpace) -> Vec<(&'static str, bool)> {
    let ThreatSpace {
        fours,
        split_fours,
        threes,
        split_threes,
        block_fours,
        block_threes,
        counter_fours,
        split_counter_fours,
        counter_threes,
        split_counter_threes,
        unblockable_four_defences,
    } = *space;
    vec![
        ("fours", fours),
        ("split_fours", split_fours),
        ("threes", threes),
        ("split_threes", split_threes),
        ("block_fours", block_fours),
        ("block_threes", block_threes),
        ("counter_fours", counter_fours),
        ("split_counter_fours", split_counter_fours),
        ("counter_threes", counter_threes),
        ("split_counter_threes", split_counter_threes),
        ("unblockable_four_defences", unblockable_four_defences),
    ]
}

#[test]
fn threat_spaces_match_python() {
    let fixture = common::load("threats.json");
    let expected = &fixture["threat_spaces"];
    let names: Vec<&str> = space_fields(&ThreatSpace::default())
        .iter()
        .map(|&(name, _)| name)
        .collect();
    let want: Vec<&str> = expected["fields"]
        .as_array()
        .expect("field names")
        .iter()
        .map(|v| v.as_str().expect("name"))
        .collect();
    assert_eq!(names, want, "fields and their order");
    for (key, space) in [
        ("default", ThreatSpace::default()),
        ("DEFAULT_THREAT_SPACE", DEFAULT_THREAT_SPACE),
        ("RUNS_ONLY_THREAT_SPACE", RUNS_ONLY_THREAT_SPACE),
    ] {
        let object = expected[key].as_object().expect("a threat space");
        assert_eq!(object.len(), names.len(), "{key}: field count");
        for (name, value) in space_fields(&space) {
            assert_eq!(object[name], Value::Bool(value), "{key}.{name}");
        }
    }
}

//! `alphabeta` on a constrained root and on a caller's budget against
//! Python's `search_defence` and `choose_move(parent_budget=...)`
//! (`alphabeta_defence.json`, #39): moves with an unlimited budget, and on
//! a counting clock moves or timeouts, node counts and clock reads.

mod common;

use std::cell::Cell;

use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::{AlphaBetaBrain, AlphaBetaSettings, BrainError};
use gomoku_core::{Board, Move, Stone};
use serde_json::{Value, json};

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// Parts the positions are split into, run in parallel by the test harness.
const PARTS: usize = 4;

/// Cases per part, from the fixture (1,024 defence and 3,031 clock cases).
const PART_CASES: [usize; PARTS] = [1_007, 1_020, 1_012, 1_016];

fn stone_of(value: &Value) -> Stone {
    Stone::from_code(value.as_u64().expect("stone")).expect("stone code")
}

fn board_of(size: usize, list: &Value) -> Board {
    list.as_array()
        .expect("moves")
        .iter()
        .fold(Board::new(size).expect("valid size"), |b, m| {
            let coord = |i: usize| u8::try_from(common::num(&m[i])).expect("coordinate");
            b.place_stone(Move::new(coord(1), coord(2)), stone_of(&m[0]))
                .expect("legal fixture move")
        })
}

fn to_move(list: &Value) -> Stone {
    if list.as_array().expect("moves").len().is_multiple_of(2) {
        Stone::Black
    } else {
        Stone::White
    }
}

fn moves(list: &Value) -> Vec<Move> {
    list.as_array()
        .expect("moves")
        .iter()
        .map(common::mv)
        .collect()
}

fn cell(mv: Move) -> Value {
    json!([mv.row, mv.col])
}

/// Seconds of `ticks` clock reads.
fn seconds(ticks: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // ticks <= 10^9 are exact in f64.
    let ticks = ticks as f64;
    ticks * TICK_S
}

/// One position's cases; returns how many were checked.
fn check_position(row: &Value) -> usize {
    let id = row["id"].as_str().expect("id");
    let board = board_of(common::num(&row["board_size"]), &row["moves"]);
    let side = to_move(&row["moves"]);
    let lists: Vec<Vec<Move>> = row["lists"]
        .as_array()
        .expect("lists")
        .iter()
        .map(moves)
        .collect();
    let mut checked = 0;

    for case in row["defence"].as_array().expect("defence") {
        let brain = AlphaBetaBrain::new(common::alphabeta_settings(&case[0]));
        for (list, expected) in lists.iter().zip(case[1].as_array().expect("moves")) {
            let found = brain
                .search_defence(&board, side, list, SearchBudget::UNLIMITED)
                .expect("a non-empty list of empty cells");
            assert_eq!(cell(found), *expected, "{id}: {} on {list:?}", case[0]);
            checked += 1;
        }
    }

    for case in row["clock"].as_array().expect("clock") {
        let kind = case[0].as_str().expect("kind");
        let limit_ticks = case[1].as_u64().expect("limit ticks");
        let ticks = case[2].as_u64().expect("ticks");
        let brain = AlphaBetaBrain::new(AlphaBetaSettings {
            depth: 3,
            time_limit_s: seconds(limit_ticks),
            ..AlphaBetaSettings::default()
        });
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get()) * TICK_S
        };
        let budget = SearchBudget::start(seconds(ticks), &clock);
        let (found, nodes) = if kind == "defence" {
            let found = brain
                .search_defence(&board, side, &lists[0], budget)
                .expect("a non-empty list of empty cells");
            (cell(found), Value::Null)
        } else {
            match brain.search_on_budget(&board, side, budget) {
                Ok(outcome) => (cell(outcome.best_move), json!(outcome.nodes)),
                Err(BrainError::Timeout) => (json!("timeout"), Value::Null),
                Err(other) => panic!("{id}: unexpected error {other}"),
            }
        };
        // Python's node count is recorded after a timeout too; Rust's error
        // carries none, so only completed parent searches compare nodes.
        let expected_nodes = if found == json!("timeout") {
            Value::Null
        } else {
            case[4].clone()
        };
        assert_eq!(
            json!([found, nodes, reads.get()]),
            json!([case[3], expected_nodes, case[5]]),
            "{id}: {kind} limit {limit_ticks} on {ticks} ticks"
        );
        checked += 1;
    }
    checked
}

/// Checks the positions whose index is `part` modulo [`PARTS`]; returns the
/// number of cases.
fn check_part(part: usize) -> usize {
    let fixture = common::load("alphabeta_defence.json");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 128, "positions");
    rows.iter()
        .skip(part)
        .step_by(PARTS)
        .map(check_position)
        .sum()
}

#[test]
fn the_parts_cover_every_case() {
    assert_eq!(PART_CASES.iter().sum::<usize>(), 4_055);
}

#[test]
fn alphabeta_defence_matches_python_part_0() {
    assert_eq!(check_part(0), PART_CASES[0]);
}

#[test]
fn alphabeta_defence_matches_python_part_1() {
    assert_eq!(check_part(1), PART_CASES[1]);
}

#[test]
fn alphabeta_defence_matches_python_part_2() {
    assert_eq!(check_part(2), PART_CASES[2]);
}

#[test]
fn alphabeta_defence_matches_python_part_3() {
    assert_eq!(check_part(3), PART_CASES[3]);
}

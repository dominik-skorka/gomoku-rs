//! Proof-number search against Python's `pns.py` (`pns.json`, #30): status
//! and move at several node limits and in several threat spaces, the root
//! counter-attack check, attack and defence cells, and on a counting clock
//! the same clock reads and results.

mod common;

use std::cell::Cell;
use std::collections::HashMap;

use gomoku_brain::SearchState;
use gomoku_brain::pns::{
    PnsLimits, PnsStatus, attack_cells, pns_defence_cells, pns_threat_status,
    unblockable_four_defences,
};
use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_core::{Board, Move, Stone};
use serde_json::{Value, json};

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// The generator's far deadline in clock reads.
const FAR_TICKS: u64 = 1_000_000_000;

/// Parts the positions are split into, run in parallel by the test harness.
/// Coprime with the fixture's sampling steps (2, 3, 6).
const PARTS: usize = 5;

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

fn cells(moves: &[Move]) -> Value {
    moves.iter().map(|m| json!([m.row, m.col])).collect()
}

fn result(status: PnsStatus) -> Value {
    match status {
        PnsStatus::Proved(mv) => json!(["proved", [mv.row, mv.col]]),
        PnsStatus::Disproved => json!(["disproved"]),
        PnsStatus::Unknown => json!(["unknown"]),
    }
}

/// Seconds of `ticks` clock reads.
fn seconds(ticks: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // ticks <= 10^9 are exact in f64.
    let ticks = ticks as f64;
    ticks * TICK_S
}

fn limits(nodes: u64) -> PnsLimits {
    PnsLimits {
        max_nodes: usize::try_from(nodes).expect("node limit fits usize"),
        max_time_s: seconds(FAR_TICKS),
        ..PnsLimits::default()
    }
}

/// The named spaces of the fixture, built from Python's field values.
fn spaces(fixture: &Value) -> HashMap<String, ThreatSpace> {
    let flag = |object: &Value, name: &str| object[name].as_bool().expect(name);
    fixture["spaces"]
        .as_object()
        .expect("spaces")
        .iter()
        .map(|(name, f)| {
            assert_eq!(
                f.as_object().expect("fields").len(),
                11,
                "{name}: field count"
            );
            let space = ThreatSpace {
                fours: flag(f, "fours"),
                split_fours: flag(f, "split_fours"),
                threes: flag(f, "threes"),
                split_threes: flag(f, "split_threes"),
                block_fours: flag(f, "block_fours"),
                block_threes: flag(f, "block_threes"),
                counter_fours: flag(f, "counter_fours"),
                split_counter_fours: flag(f, "split_counter_fours"),
                counter_threes: flag(f, "counter_threes"),
                split_counter_threes: flag(f, "split_counter_threes"),
                unblockable_four_defences: flag(f, "unblockable_four_defences"),
            };
            (name.clone(), space)
        })
        .collect()
}

/// One position's cases; returns how many were checked.
fn check_position(row: &Value, spaces: &HashMap<String, ThreatSpace>) -> usize {
    let id = row["id"].as_str().expect("id");
    let board_size = common::num(&row["board_size"]);
    let board = board_of(board_size, &row["moves"]);
    let side = to_move(&row["moves"]);
    let mut state = SearchState::from_board(&board, side);
    let before = state.clone();
    let default = spaces["default"];
    let mut checked = 0;

    for case in row["status"].as_array().expect("status") {
        let stone = stone_of(&case[0]);
        let name = case[1].as_str().expect("space");
        let nodes = case[2].as_u64().expect("nodes");
        let found = pns_threat_status(
            &mut state,
            stone,
            &limits(nodes),
            &spaces[name],
            SearchBudget::UNLIMITED,
        );
        assert_eq!(
            result(found),
            case[3],
            "{id}: {stone:?} {name} {nodes} nodes"
        );
        assert_eq!(state, before, "{id}: state restored after {case}");
        checked += 1;
    }

    if let Some(cases) = row.get("counter") {
        for case in cases.as_array().expect("counter") {
            let vcf_depth = u32::try_from(common::num(&case[0])).expect("depth");
            let limits = PnsLimits {
                vcf_depth,
                check_root_counterattacks: true,
                ..limits(1_000)
            };
            let found =
                pns_threat_status(&mut state, side, &limits, &default, SearchBudget::UNLIMITED);
            assert_eq!(result(found), case[1], "{id}: counter-attack {vcf_depth}");
            assert_eq!(state, before, "{id}: state restored after {case}");
            checked += 1;
        }
    }

    if let Some(cases) = row.get("cells") {
        for case in cases.as_array().expect("cells") {
            let stone = stone_of(&case[0]);
            let name = case[1].as_str().expect("space");
            let got = if let Some(split) = name.strip_prefix("unblockable split=") {
                let split = split == "True";
                json!([
                    cells(&unblockable_four_defences(&mut state, stone, split)),
                    []
                ])
            } else {
                let space = &spaces[name];
                let defences =
                    pns_defence_cells(&mut state, stone, space, &SearchBudget::UNLIMITED)
                        .expect("an unlimited budget does not run out");
                json!([cells(&attack_cells(&state, stone, space)), cells(&defences)])
            };
            assert_eq!(
                got,
                json!([case[2], case[3]]),
                "{id}: cells {stone:?} {name}"
            );
            assert_eq!(state, before, "{id}: state restored after {case}");
            checked += 1;
        }
    }

    if let Some(cases) = row.get("clock") {
        for case in cases.as_array().expect("clock") {
            let counter = case[0].as_bool().expect("counter");
            let ticks = case[1].as_u64().expect("ticks");
            let time_ticks = case[2].as_u64().expect("time ticks");
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get()) * TICK_S
            };
            let budget = SearchBudget::start(seconds(ticks), &clock);
            let limits = PnsLimits {
                max_nodes: 1_000,
                max_time_s: seconds(time_ticks),
                vcf_depth: 20,
                check_root_counterattacks: counter,
            };
            let found = pns_threat_status(&mut state, side, &limits, &default, budget);
            assert_eq!(
                json!([result(found), reads.get()]),
                json!([case[3], case[4]]),
                "{id}: clock counter {counter} ticks {ticks} max_time {time_ticks}"
            );
            assert_eq!(state, before, "{id}: state restored after {case}");
            checked += 1;
        }
    }
    checked
}

/// Checks the positions whose index is `part` modulo [`PARTS`]; returns the
/// number of cases.
fn check_part(part: usize) -> usize {
    let fixture = common::load("pns.json");
    let spaces = spaces(&fixture);
    assert_eq!(spaces.len(), 7, "named spaces");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 523, "positions");
    rows.iter()
        .skip(part)
        .step_by(PARTS)
        .map(|row| check_position(row, &spaces))
        .sum()
}

#[test]
fn pns_matches_python_part_0() {
    assert!(check_part(0) > 2_300);
}

#[test]
fn pns_matches_python_part_1() {
    assert!(check_part(1) > 2_300);
}

#[test]
fn pns_matches_python_part_2() {
    assert!(check_part(2) > 2_300);
}

#[test]
fn pns_matches_python_part_3() {
    assert!(check_part(3) > 2_300);
}

#[test]
fn pns_matches_python_part_4() {
    assert!(check_part(4) > 2_300);
}

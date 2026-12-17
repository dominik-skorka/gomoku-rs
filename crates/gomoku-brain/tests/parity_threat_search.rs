//! VCF, VCT, VCT defences and VCF breakers against Python's
//! `threat_search.py` (`threat_search.json`, #29): results, order, and on a
//! counting clock the same clock reads and timeout points.

mod common;

use std::cell::Cell;
use std::collections::HashMap;

use gomoku_brain::SearchState;
use gomoku_brain::search_budget::{SearchBudget, SearchTimeout};
use gomoku_brain::threat_search::{BreakerTimeout, ThreatSearch};
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_core::{Board, BoardView, Move, Stone};
use serde_json::{Value, json};

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

fn stone_of(value: &Value) -> Stone {
    Stone::from_code(value.as_u64().expect("stone")).expect("stone code")
}

fn depth_of(value: &Value) -> u32 {
    u32::try_from(common::num(value)).expect("depth fits u32")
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

fn cell(mv: Option<Move>) -> Value {
    mv.map_or(Value::Null, |m| json!([m.row, m.col]))
}

fn cells(moves: &[Move]) -> Value {
    moves.iter().map(|m| json!([m.row, m.col])).collect()
}

fn moves_of(value: &Value) -> Vec<Move> {
    value
        .as_array()
        .expect("moves")
        .iter()
        .map(common::mv)
        .collect()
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

fn unlimited() -> ThreatSearch<'static> {
    ThreatSearch::new(SearchBudget::UNLIMITED)
}

/// One position's cases; returns how many were checked.
#[allow(clippy::too_many_lines)] // One block per kind of case, as in the fixture.
fn check_position(row: &Value, spaces: &HashMap<String, ThreatSpace>) -> usize {
    let id = row["id"].as_str().expect("id");
    let board = board_of(common::num(&row["board_size"]), &row["moves"]);
    let side = to_move(&row["moves"]);
    let opp = side.opponent().expect("a player");
    let mut state = SearchState::from_board(&board, side);
    let before = state.clone();
    let space = |name: &Value| spaces[name.as_str().expect("space name")];
    let default = spaces["default"];
    let mut checked = 0;

    for case in row["vcf"].as_array().expect("vcf") {
        let (stone, depth) = (stone_of(&case[0]), depth_of(&case[2]));
        let got = unlimited()
            .vcf(&mut state, stone, depth, &space(&case[1]))
            .expect("no time limit");
        assert_eq!(cell(got), case[3], "{id} vcf {case}");
        checked += 1;
    }
    for case in row["vct"].as_array().expect("vct") {
        let (stone, depth) = (stone_of(&case[0]), depth_of(&case[2]));
        let got = unlimited()
            .vct(&mut state, stone, depth, &space(&case[1]))
            .expect("no time limit");
        assert_eq!(cell(got), case[3], "{id} vct {case}");
        checked += 1;
    }
    assert_eq!(state, before, "{id}: state restored");

    if let Some(sequence) = row.get("shared") {
        let mut search = unlimited();
        for step in sequence.as_array().expect("shared") {
            let (stone, depth) = (stone_of(&step[1]), depth_of(&step[2]));
            let got = match step[0].as_str() {
                Some("vcf") => search.vcf(&mut state, stone, depth, &default),
                Some("vct") => search.vct(&mut state, stone, depth, &default),
                other => panic!("{id}: unknown shared step {other:?}"),
            }
            .expect("no time limit");
            assert_eq!(cell(got), step[3], "{id} shared {step}");
            checked += 1;
        }
    }

    let candidates = gomoku_brain::candidates::radius(&board, 2);
    if let Some(cases) = row.get("breakers") {
        for case in cases.as_array().expect("breakers") {
            let found = unlimited()
                .classify_vcf_breakers(&mut state, &candidates, side, 20, &space(&case[0]))
                .expect("no time limit");
            assert_eq!(
                json!([case[0], cells(&found.durable), cells(&found.all)]),
                *case,
                "{id} breakers"
            );
            checked += 1;
        }
    }

    if let Some(cases) = row.get("defences") {
        for case in cases.as_array().expect("defences") {
            let stone = stone_of(&case[0]);
            let coord = |v: &Value| u8::try_from(common::num(v)).expect("coordinate");
            let attack = Move::new(coord(&case[1]), coord(&case[2]));
            let got = unlimited()
                .vct_defence_moves(&mut state, attack, stone, &space(&case[3]))
                .expect("no time limit");
            assert_eq!(got, moves_of(&case[4]), "{id} defences {case}");
            checked += 1;
        }
    }
    assert_eq!(state, before, "{id}: state restored");

    if let Some(cases) = row.get("clock") {
        for case in cases.as_array().expect("clock") {
            let depth = depth_of(&case[1]);
            let ticks = case[2].as_u64().expect("ticks");
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get()) * TICK_S
            };
            #[allow(clippy::cast_precision_loss)] // ticks <= 10^9 are exact in f64.
            let budget = SearchBudget::start(ticks as f64 * TICK_S, &clock);
            let mut search = ThreatSearch::new(budget);
            let timeout = || json!(["timeout"]);
            let result = match case[0].as_str() {
                Some("vcf") => search
                    .vcf(&mut state, side, depth, &default)
                    .map_or_else(|SearchTimeout| timeout(), cell),
                Some("vct") => search
                    .vct(&mut state, side, depth, &default)
                    .map_or_else(|SearchTimeout| timeout(), cell),
                Some("breakers") => {
                    match search.classify_vcf_breakers(
                        &mut state,
                        &candidates,
                        side,
                        depth,
                        &default,
                    ) {
                        Ok(found) => json!([cells(&found.durable), cells(&found.all)]),
                        Err(BreakerTimeout { confirmed }) => json!(["timeout", cell(confirmed)]),
                    }
                }
                other => panic!("{id}: unknown clock op {other:?}"),
            };
            assert_eq!(
                json!([result, reads.get()]),
                json!([case[3], case[4]]),
                "{id} clock {} depth {depth} ticks {ticks}",
                case[0]
            );
            assert_eq!(state, before, "{id}: state restored after {case}");
            checked += 1;
        }
    }
    // The opponent's VCF decides whether breakers were exported.
    let opp_vcf = unlimited()
        .vcf(&mut state, opp, 20, &default)
        .expect("no time limit");
    assert_eq!(
        opp_vcf.is_some(),
        row.get("breakers").is_some(),
        "{id}: breakers exported"
    );
    assert_eq!(state.stone_count(), board.stone_count(), "{id}");
    checked
}

/// Parts the positions are split into, run in parallel by the test harness.
/// Coprime with the fixture's sampling steps (2, 3, 4, 5, 6, 8), so the
/// deep searches spread over the parts.
const PARTS: usize = 5;

/// Checks the positions whose index is `part` modulo [`PARTS`]; returns the
/// number of cases.
fn check_part(part: usize) -> usize {
    let fixture = common::load("threat_search.json");
    let spaces = spaces(&fixture);
    assert_eq!(spaces.len(), 8, "named spaces");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 523, "positions");
    let checked: usize = rows
        .iter()
        .skip(part)
        .step_by(PARTS)
        .map(|row| check_position(row, &spaces))
        .sum();
    checked
}

#[test]
fn threat_searches_match_python_part_0() {
    assert!(check_part(0) > 3_500);
}

#[test]
fn threat_searches_match_python_part_1() {
    assert!(check_part(1) > 3_500);
}

#[test]
fn threat_searches_match_python_part_2() {
    assert!(check_part(2) > 3_500);
}

#[test]
fn threat_searches_match_python_part_3() {
    assert!(check_part(3) > 3_500);
}

#[test]
fn threat_searches_match_python_part_4() {
    assert!(check_part(4) > 3_500);
}

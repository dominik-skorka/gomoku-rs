//! Defence probes against Python's `probe.py`, `defence.py` and
//! `_scored_moves` (`defence.json`, #31): scored candidates, probes in
//! order and the breaker comparison, on a counting clock with the same
//! clock reads and results.

mod common;

use std::cell::{Cell, RefCell};

use gomoku_brain::alphabeta_ordering::scored_moves;
use gomoku_brain::defence::{DefenceLimits, compare_breakers};
use gomoku_brain::pns::{PnsLimits, pns_threat_status};
use gomoku_brain::probe::{ProbeResult, Verdict, probe_in_order};
use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::threat_search::{Breakers, ThreatSearch};
use gomoku_brain::threat_space::DEFAULT_THREAT_SPACE;
use gomoku_brain::{DefencePolicy, SearchState};
use gomoku_core::{Board, Move, Stone};
use serde_json::{Value, json};

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// Parts the positions are split into, run in parallel by the test harness.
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

fn moves(list: &Value) -> Vec<Move> {
    list.as_array()
        .expect("moves")
        .iter()
        .map(common::mv)
        .collect()
}

fn cell(mv: Option<Move>) -> Value {
    mv.map_or(Value::Null, |m| json!([m.row, m.col]))
}

fn cells(moves: &[Move]) -> Value {
    moves.iter().map(|m| json!([m.row, m.col])).collect()
}

/// Seconds of `ticks` clock reads.
fn seconds(ticks: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // ticks <= 10^9 are exact in f64.
    let ticks = ticks as f64;
    ticks * TICK_S
}

/// A counting clock: the n-th read returns `n * TICK_S`.
fn counting(reads: &Cell<u32>) -> impl Fn() -> f64 + '_ {
    || {
        reads.set(reads.get() + 1);
        f64::from(reads.get()) * TICK_S
    }
}

/// The probe result as the fixture writes it (`lost` as a sorted set).
fn probe_json(result: &ProbeResult) -> Value {
    let mut lost = result.lost.clone();
    lost.sort_unstable_by_key(|m| (m.row, m.col));
    json!({
        "lost": cells(&lost),
        "no_win_in_scope": cell(result.no_win_in_scope),
        "unproven": cell(result.unproven),
        "probed": result.probed,
        "timed_out": result.timed_out,
    })
}

/// One position's cases; returns how many were checked.
#[allow(clippy::too_many_lines)] // One block per case kind, as in the generator.
fn check_position(row: &Value) -> usize {
    let id = row["id"].as_str().expect("id");
    let board = board_of(common::num(&row["board_size"]), &row["moves"]);
    let side = to_move(&row["moves"]);
    let opp = side.opponent().expect("a player is to move");
    let mut state = SearchState::from_board(&board, side);
    let before = state.clone();
    let space = DEFAULT_THREAT_SPACE;
    let candidates = moves(&row["candidates"]);
    let mut checked = 0;

    // The breakers this fixture uses (checked in `threat_search.json`).
    let breakers = ThreatSearch::new(SearchBudget::UNLIMITED)
        .classify_vcf_breakers(&mut state, &candidates, side, 20, &space)
        .expect("an unlimited budget does not run out");
    assert_eq!(
        json!([cells(&breakers.durable), cells(&breakers.all)]),
        json!([row["durable"], row["breakers"]]),
        "{id}: breakers"
    );

    // Scored candidates.
    let scored = scored_moves(&mut state, &candidates, side, SearchBudget::UNLIMITED)
        .expect("an unlimited budget does not run out");
    let got: Value = scored
        .iter()
        .map(|(score, m)| json!([score, [m.row, m.col]]))
        .collect();
    assert_eq!(got, row["scored"], "{id}: scored moves");
    assert_eq!(state, before, "{id}: state restored after scoring");
    checked += 1;
    let ordered: Vec<Move> = scored.iter().map(|&(_, m)| m).collect();

    for case in row["scored_clock"].as_array().expect("scored_clock") {
        let ticks = case[0].as_u64().expect("ticks");
        let reads = Cell::new(0_u32);
        let clock = counting(&reads);
        let budget = SearchBudget::start(seconds(ticks), &clock);
        let best = match scored_moves(&mut state, &candidates, side, budget) {
            Ok(_) => json!("complete"),
            Err(timeout) => cell(timeout.best),
        };
        assert_eq!(
            json!([best, reads.get()]),
            json!([case[1], case[2]]),
            "{id}: scored on {ticks} ticks"
        );
        assert_eq!(state, before, "{id}: state restored after {case}");
        checked += 1;
    }

    for case in row["probe"].as_array().expect("probe") {
        let ticks = case[0].as_u64().expect("ticks");
        let reads = Cell::new(0_u32);
        let clock = counting(&reads);
        let budget = SearchBudget::start(seconds(ticks), &clock);
        let result = probe_in_order(&mut state, side, &ordered, budget, |after| {
            if ThreatSearch::new(budget)
                .vcf(after, opp, 20, &space)?
                .is_some()
            {
                return Ok(Verdict::Lost);
            }
            budget.checkpoint()?;
            let limits = PnsLimits {
                max_nodes: 1_000,
                max_time_s: budget.remaining(),
                ..PnsLimits::default()
            };
            Ok(Verdict::from_pns(pns_threat_status(
                after, opp, &limits, &space, budget,
            )))
        });
        assert_eq!(
            json!([probe_json(&result), reads.get()]),
            json!([case[1], case[2]]),
            "{id}: probe on {ticks} ticks"
        );
        assert_eq!(state, before, "{id}: state restored after {case}");
        checked += 1;
    }

    if let Some(cases) = row.get("compare") {
        let breakers = Breakers {
            durable: moves(&row["durable"]),
            all: moves(&row["breakers"]),
        };
        for case in cases.as_array().expect("compare") {
            let name = case[0].as_str().expect("policy");
            let policy = DefencePolicy::from_name(name).expect("a policy name");
            let nodes = common::num(&case[1]);
            let counterattacks = case[2].as_bool().expect("counterattacks");
            let ticks = case[3].as_u64().expect("ticks");
            let reads = Cell::new(0_u32);
            let clock = counting(&reads);
            let budget = SearchBudget::start(seconds(ticks), &clock);
            let calls = RefCell::new(Vec::new());
            let limits = DefenceLimits {
                counterattacks,
                ..DefenceLimits::new(nodes)
            };
            let choice = compare_breakers(
                &mut state,
                side,
                &breakers,
                budget,
                policy,
                &limits,
                |unknown, _| {
                    calls.borrow_mut().push(cells(unknown));
                    *unknown.last().expect("rank gets more than one move")
                },
            );
            assert_eq!(
                json!([cell(choice), calls.into_inner(), reads.get()]),
                json!([case[4], case[5], case[6]]),
                "{id}: compare {name} {nodes} nodes counter {counterattacks} on {ticks} ticks"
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
    let fixture = common::load("defence.json");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 128, "positions");
    rows.iter()
        .skip(part)
        .step_by(PARTS)
        .map(check_position)
        .sum()
}

/// Cases per part, from the fixture (3,305 in all).
const PART_CASES: [usize; PARTS] = [710, 685, 637, 650, 623];

#[test]
fn the_parts_cover_every_case() {
    assert_eq!(PART_CASES.iter().sum::<usize>(), 3_305);
}

#[test]
fn defence_matches_python_part_0() {
    assert_eq!(check_part(0), PART_CASES[0]);
}

#[test]
fn defence_matches_python_part_1() {
    assert_eq!(check_part(1), PART_CASES[1]);
}

#[test]
fn defence_matches_python_part_2() {
    assert_eq!(check_part(2), PART_CASES[2]);
}

#[test]
fn defence_matches_python_part_3() {
    assert_eq!(check_part(3), PART_CASES[3]);
}

#[test]
fn defence_matches_python_part_4() {
    assert_eq!(check_part(4), PART_CASES[4]);
}

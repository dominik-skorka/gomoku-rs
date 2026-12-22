//! After a tactical timeout the `threat` brain checks the opponent's VCF
//! before its unrestricted fallback (#66, Python gomoku#220).

use std::cell::Cell;

use gomoku_brain::decision_path::Choice;
use gomoku_brain::{DecisionPath, ThreatBrain, ThreatSettings};
use gomoku_core::{Board, Move, Stone};

/// The first 35 moves of Python's benchmark position 39 (`row * 15 + col`).
const PREFIX: [u8; 35] = [
    109, 70, 130, 143, 141, 142, 69, 158, 127, 157, 113, 99, 129, 128, 156, 173, 188, 172, 174,
    186, 144, 200, 214, 159, 187, 160, 161, 145, 131, 171, 170, 201, 185, 202, 199,
];

/// The replies Python's test accepts: all others lose to a replayed fork.
const REPLIES: [&str; 13] = [
    "E12", "F11", "I15", "K12", "K13", "K14", "L15", "L7", "L8", "M11", "M9", "N10", "N9",
];

const LIMIT_S: f64 = 2.0;

fn position(exchange: bool) -> (Board, Stone) {
    let middle: &[u8] = if exchange { &[204, 203] } else { &[] };
    let mut stone = Stone::Black;
    let mut board = Board::new(15).expect("a valid size");
    for &cell in PREFIX.iter().chain(middle).chain(&[189, 146, 176]) {
        let mv = Move::new(cell / 15, cell % 15);
        board = board.place_stone(mv, stone).expect("a free cell");
        stone = stone.opponent().expect("a side to move");
    }
    (board, stone)
}

fn name(mv: Move) -> String {
    format!("{}{}", char::from(b'A' + mv.col), mv.row + 1)
}

/// The choice under a 2 s limit (tactical steps: 1.8 s) on a clock that
/// starts at 0 and moves only at the given reads: `(read, seconds)`, in
/// order.
fn decide(board: &Board, stone: Stone, vcf_depth: u32, steps: &[(u32, f64)]) -> Choice {
    let reads = Cell::new(0_u32);
    let clock = || {
        reads.set(reads.get() + 1);
        steps
            .iter()
            .rev()
            .find(|&&(read, _)| reads.get() >= read)
            .map_or(0.0, |&(_, seconds)| seconds)
    };
    ThreatBrain::new(ThreatSettings {
        time_limit_s: LIMIT_S,
        pns_time_s: LIMIT_S,
        vcf_depth,
        ..ThreatSettings::default()
    })
    .decide_with_clock(board, stone, &clock)
    .expect("a move")
}

/// A read during our own proof-number search, before the opponent's VCF
/// is checked.
const IN_OWN_PNS: u32 = 2_000;

/// Past the tactical deadline (1.8 s), before the move's (2 s).
const INTERRUPTED: f64 = 1.85;

#[test]
fn an_interrupted_move_still_breaks_the_opponents_vcf() {
    for exchange in [false, true] {
        let (board, stone) = position(exchange);
        let choice = decide(&board, stone, 20, &[(IN_OWN_PNS, INTERRUPTED)]);
        let accepted = REPLIES.contains(&name(choice.mv).as_str())
            || !exchange && ["I14", "J14"].contains(&name(choice.mv).as_str());
        assert!(accepted, "exchange {exchange}: {}", name(choice.mv));
        assert_eq!(choice.path, Some(DecisionPath::VcfAwareSearch));
    }
}

/// The check gets half of the remaining 0.15 s. When that runs out before
/// a breaker is known, the fallback decides on the time left.
#[test]
fn an_unfinished_check_leaves_the_move_to_the_fallback() {
    for exchange in [false, true] {
        let (board, stone) = position(exchange);
        let steps = [(IN_OWN_PNS, INTERRUPTED), (IN_OWN_PNS + 8, 1.93)];
        let choice = decide(&board, stone, 20, &steps);
        assert_eq!(choice.path, Some(DecisionPath::ThreatReservedFallback));
        assert!(board.is_valid_move(choice.mv));
    }
}

/// Without a VCF search there is no check.
#[test]
fn no_check_when_vcf_is_off() {
    let (board, stone) = position(false);
    let choice = decide(&board, stone, 0, &[(IN_OWN_PNS, INTERRUPTED)]);
    assert_eq!(choice.path, Some(DecisionPath::ThreatReservedFallback));
}

/// An opponent without a VCF leaves the move to the fallback, which plays
/// the move it plays with the check off.
#[test]
fn an_opponent_without_a_vcf_leaves_the_move_to_the_fallback() {
    let mut board = Board::new(15).expect("a valid size");
    for (row, col, stone) in [
        (7, 7, Stone::Black),
        (7, 8, Stone::White),
        (8, 8, Stone::Black),
        (6, 6, Stone::White),
        (8, 7, Stone::Black),
        (8, 6, Stone::White),
    ] {
        board = board
            .place_stone(Move::new(row, col), stone)
            .expect("a free cell");
    }
    let steps = [(20, INTERRUPTED)];
    let checked = decide(&board, Stone::Black, 20, &steps);
    assert_eq!(checked.path, Some(DecisionPath::ThreatReservedFallback));
    assert_eq!(checked, decide(&board, Stone::Black, 0, &steps));
}

/// B1 comes first and stops the opponent's VCF, but the opponent can force
/// it back. C1 is durable, so it is the one played. The stones are those of
/// `walk seed13 s9 #0 n30` in `defence.json` (`row * 9 + col`).
#[test]
fn a_durable_breaker_is_preferred_to_the_first_one() {
    let black: [u8; 15] = [40, 26, 52, 19, 25, 4, 66, 60, 3, 11, 61, 0, 77, 9, 79];
    let white: [u8; 15] = [33, 29, 15, 47, 8, 43, 35, 49, 37, 73, 55, 24, 14, 76, 80];
    let mut board = Board::new(9).expect("a valid size");
    for (cells, stone) in [(&black, Stone::Black), (&white, Stone::White)] {
        for &cell in cells {
            board = board
                .place_stone(Move::new(cell / 9, cell % 9), stone)
                .expect("a free cell");
        }
    }
    let choice = decide(&board, Stone::Black, 20, &[(20, INTERRUPTED)]);
    assert_eq!(name(choice.mv), "C1");
    assert_eq!(choice.path, Some(DecisionPath::VcfAwareSearch));
}

//! A search ends soon after its `cancel` flag is set, whatever brain runs
//! it and with or without a time limit (#164).

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gomoku_brain::{Choice, resolve_brain};
use gomoku_core::{Board, Move, Stone};

/// When the flag is set.
const AFTER: Duration = Duration::from_millis(200);

/// Far more than the distance of two checkpoints in a debug build, on a busy
/// machine too. Without the flag the searches below take at least a minute.
const SOON: Duration = Duration::from_secs(5);

fn board(size: usize) -> Board {
    let stones = [
        (7, 7, Stone::Black),
        (7, 8, Stone::White),
        (8, 6, Stone::Black),
        (6, 8, Stone::White),
        (9, 9, Stone::Black),
    ];
    stones
        .into_iter()
        .fold(Board::new(size).unwrap(), |board, (row, col, stone)| {
            board.place_stone(Move::new(row, col), stone).unwrap()
        })
}

fn choose(brain: &str, board: &Board, cancel: &AtomicBool) -> Option<Choice> {
    let brains = format!("[it]\n{brain}\n").parse().unwrap();
    resolve_brain("it", &brains, None)
        .unwrap()
        .decide_unless_cancelled(board, Stone::White, cancel)
}

/// Runs a search that is cancelled while it runs.
fn cancelled(brain: &str, size: usize) {
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let choice = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(AFTER);
            cancel.store(true, Ordering::Relaxed);
        });
        choose(brain, &board(size), &cancel)
    });
    let took = start.elapsed();
    assert_eq!(choice, None, "{brain}");
    assert!(took >= AFTER, "{brain} ended by itself after {took:?}");
    assert!(took < AFTER + SOON, "{brain} took {took:?}");
}

#[test]
fn full_width_searches_end() {
    for brain in ["minimax", "negamax"] {
        for limit in [0, 60] {
            let brain = format!("type = \"{brain}\"\ndepth = 10\ntime_limit_s = {limit}");
            cancelled(&brain, 25);
        }
    }
}

#[test]
fn alphabeta_ends() {
    for limit in [0, 60] {
        let brain = "type = \"alphabeta\"\ndepth = 10\nmax_candidates = 60";
        cancelled(&format!("{brain}\ntime_limit_s = {limit}"), 15);
    }
}

/// In the fallback search, which the tactics leave the move to.
#[test]
fn threat_ends_in_its_fallback() {
    for limit in [0, 60] {
        let brain = format!(
            "type = \"threat\"\ntime_limit_s = {limit}\n\
             [it.fallback]\ndepth = 10\nmax_candidates = 60\ntime_limit_s = 0"
        );
        cancelled(&brain, 15);
    }
}

#[test]
fn a_flag_that_is_set_from_the_start_gives_no_move() {
    let cancel = AtomicBool::new(true);
    for brain in [
        "random",
        "minimax",
        "negamax",
        "alphabeta_basic",
        "alphabeta",
        "threat",
    ] {
        let brain = format!("type = \"{brain}\"");
        assert_eq!(choose(&brain, &board(15), &cancel), None, "{brain}");
    }
}

#[test]
fn a_flag_that_stays_false_changes_nothing() {
    let cancel = AtomicBool::new(false);
    for brain in [
        "minimax",
        "negamax",
        "alphabeta_basic",
        "alphabeta",
        "threat",
    ] {
        // No time limit, so that a slow machine plays the same.
        let limit = if brain == "alphabeta_basic" {
            ""
        } else {
            "time_limit_s = 0\n"
        };
        let brain = format!("type = \"{brain}\"\n{limit}depth = 2");
        let brains = format!("[it]\n{brain}\n").parse().unwrap();
        let mut plain = resolve_brain("it", &brains, None).unwrap();
        let expected = plain.decide(&board(15), Stone::White);
        assert_eq!(
            choose(&brain, &board(15), &cancel),
            Some(expected),
            "{brain}"
        );
    }
}

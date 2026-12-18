//! Games on worker threads (Python's `play_schedule`).
//!
//! `jobs` threads share one queue of games, as Python's
//! `ThreadPoolExecutor` does: each thread starts its own pair of engines
//! on its first game and keeps it for every later one. Finished games
//! reach the calling thread in the order they finish (for the progress
//! lines) and are returned in schedule order.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::thread;

use gomoku_core::Move;

use super::game::{GameRecord, GameRules, MoveSource, play_game};
use crate::engine::client::EngineError;

/// Play both colours of every opening in `pairs` (indices into
/// `openings`), A as Black first, on `jobs` threads. `start` makes a
/// thread's pair of engines (A, B); `on_game` sees each finished game.
///
/// The first error stops the queue: games already running finish, no new
/// game starts, and the error is returned. Engines are dropped (their
/// processes killed) when their thread ends.
///
/// # Errors
///
/// An engine failed to start or during a game, or a game panicked.
pub fn play_schedule<S, F>(
    start: F,
    openings: &[Vec<Move>],
    pairs: Range<usize>,
    rules: GameRules,
    jobs: usize,
    mut on_game: impl FnMut(&GameRecord),
) -> Result<Vec<GameRecord>, EngineError>
where
    S: MoveSource,
    F: Fn() -> Result<(S, S), EngineError> + Sync,
{
    let schedule: Vec<(usize, bool)> = pairs.flat_map(|i| [(i, true), (i, false)]).collect();
    if let Some(&(missing, _)) = schedule.iter().find(|(i, _)| *i >= openings.len()) {
        return Err(EngineError(format!("No opening {missing}")));
    }
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let mut slots: Vec<Option<GameRecord>> = vec![None; schedule.len()];
    let mut first_error: Option<EngineError> = None;

    thread::scope(|scope| {
        let (sender, results) = channel::<(usize, Result<GameRecord, EngineError>)>();
        for _ in 0..jobs.clamp(1, schedule.len().max(1)) {
            let sender = sender.clone();
            let (start, schedule, next, stop) = (&start, &schedule, &next, &stop);
            scope.spawn(move || {
                let mut engines: Option<(S, S)> = None;
                while !stop.load(Ordering::SeqCst) {
                    let slot = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(opening, a_is_black)) = schedule.get(slot) else {
                        break;
                    };
                    let result = match engines.as_mut() {
                        Some(pair) => Ok(pair),
                        None => start().map(|pair| engines.insert(pair)),
                    }
                    .and_then(|(a, b)| {
                        catch_unwind(AssertUnwindSafe(|| {
                            play_game(a, b, &openings[opening], opening, a_is_black, rules)
                        }))
                        .unwrap_or_else(|_| {
                            Err(EngineError(format!(
                                "Game {slot} (opening {opening}) failed: a worker thread panicked"
                            )))
                        })
                    });
                    let failed = result.is_err();
                    if sender.send((slot, result)).is_err() || failed {
                        break;
                    }
                }
            });
        }
        drop(sender);
        for (slot, result) in results {
            match result {
                Ok(record) => {
                    on_game(&record);
                    slots[slot] = Some(record);
                }
                Err(error) => {
                    stop.store(true, Ordering::SeqCst);
                    first_error.get_or_insert(error);
                }
            }
        }
    });

    if let Some(error) = first_error {
        return Err(error);
    }
    slots
        .into_iter()
        .enumerate()
        .map(|(slot, record)| {
            record.ok_or_else(|| EngineError(format!("Game {slot} was not played")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::match_cmd::game::Side;

    /// Plays the first empty cell of row `row`, or fails after
    /// `fail_after` moves.
    struct Rower {
        row: u8,
        fail_after: Option<usize>,
        played: usize,
    }

    impl MoveSource for Rower {
        fn think(&mut self, moves: &[Move]) -> Result<(Move, f64), EngineError> {
            if self.fail_after == Some(self.played) {
                return Err(EngineError("Engine rower exited (code 1)".to_owned()));
            }
            self.played += 1;
            let col = (0..15u8)
                .find(|&c| !moves.contains(&Move::new(self.row, c)))
                .expect("a free cell");
            Ok((Move::new(self.row, col), 0.5))
        }
    }

    const RULES: GameRules = GameRules {
        size: 15,
        max_moves: 150,
    };

    fn openings() -> Vec<Vec<Move>> {
        (0..6u8).map(|i| vec![Move::new(7, 2 * i)]).collect()
    }

    #[test]
    fn results_come_back_in_schedule_order_for_any_job_count() {
        let starts = Mutex::new(0);
        let start = || {
            *starts.lock().unwrap() += 1;
            Ok((
                Rower {
                    row: 0,
                    fail_after: None,
                    played: 0,
                },
                Rower {
                    row: 14,
                    fail_after: None,
                    played: 0,
                },
            ))
        };
        let mut seen = Vec::new();
        let one =
            play_schedule(start, &openings(), 1..4, RULES, 1, |r| seen.push(r.opening)).unwrap();
        assert_eq!(*starts.lock().unwrap(), 1, "one engine pair per thread");
        assert_eq!(seen.len(), 6);
        let order: Vec<(usize, bool)> = one.iter().map(|r| (r.opening, r.a_is_black)).collect();
        assert_eq!(
            order,
            vec![
                (1, true),
                (1, false),
                (2, true),
                (2, false),
                (3, true),
                (3, false)
            ]
        );
        // The engine to move first after a one-stone opening is White and
        // reaches five first.
        assert!(
            one.iter()
                .all(|r| r.winner == Some(if r.a_is_black { Side::B } else { Side::A }))
        );
        for jobs in [2, 3, 64] {
            let many = play_schedule(start, &openings(), 1..4, RULES, jobs, |_| {}).unwrap();
            assert_eq!(many, one, "jobs {jobs}");
        }
    }

    #[test]
    fn the_first_error_stops_the_match() {
        let start = || {
            Ok((
                Rower {
                    row: 0,
                    fail_after: Some(7),
                    played: 0,
                },
                Rower {
                    row: 14,
                    fail_after: None,
                    played: 0,
                },
            ))
        };
        let mut finished = 0;
        let err = play_schedule(start, &openings(), 0..6, RULES, 1, |_| finished += 1).unwrap_err();
        assert_eq!(err.0, "Engine rower exited (code 1)");
        assert_eq!(finished, 1, "A (4 moves in game 1) fails in game 2");

        let failing_start = || -> Result<(Rower, Rower), EngineError> {
            Err(EngineError("Engine x: Unknown brain".into()))
        };
        let err = play_schedule(failing_start, &openings(), 0..6, RULES, 3, |_| {}).unwrap_err();
        assert_eq!(err.0, "Engine x: Unknown brain");
    }

    #[test]
    fn a_panicking_game_becomes_an_error() {
        struct Panicker;
        impl MoveSource for Panicker {
            fn think(&mut self, _moves: &[Move]) -> Result<(Move, f64), EngineError> {
                panic!("bug in a move source");
            }
        }
        let err = play_schedule(
            || Ok((Panicker, Panicker)),
            &openings(),
            2..3,
            RULES,
            2,
            |_| {},
        )
        .unwrap_err();
        assert!(
            err.0.contains("opening 2") && err.0.contains("panicked"),
            "{}",
            err.0
        );
    }
}

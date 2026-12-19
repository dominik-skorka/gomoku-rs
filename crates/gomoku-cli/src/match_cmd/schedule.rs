//! Games on worker threads (Python's `play_schedule`, and the thread
//! pool of `run_review`).
//!
//! `jobs` threads share one queue of games, as Python's
//! `ThreadPoolExecutor` does: each thread makes its own resources (a pair
//! of engines for `match`; engines and an oracle for `review`) on its
//! first game and keeps them for every later one. Finished games reach
//! the calling thread in the order they finish (for the progress lines)
//! and are returned in schedule order.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::thread;

use gomoku_core::Move;

use super::game::{GameRecord, GameRules, MoveSource, play_game};
use crate::engine::client::EngineError;

/// Both colours of every opening in `pairs`, A as Black first: the games
/// of a match or a review, as `(opening, a_is_black)`.
///
/// # Errors
///
/// An index in `pairs` has no opening.
pub fn schedule(pairs: Range<usize>, openings: usize) -> Result<Vec<(usize, bool)>, EngineError> {
    let schedule: Vec<(usize, bool)> = pairs.flat_map(|i| [(i, true), (i, false)]).collect();
    if let Some(&(missing, _)) = schedule.iter().find(|(i, _)| *i >= openings) {
        return Err(EngineError::MissingOpening(missing));
    }
    Ok(schedule)
}

/// Run `job` on every item of `items` on `jobs` threads. `start` makes a
/// thread's resources on its first item; `job` gets them, the item's
/// index and the item. `on_done` sees each result as it finishes, on the
/// calling thread. `name` names an item (by index and item) in the error
/// of a job that panicked.
///
/// The first error stops the queue: items already running finish, no new
/// item starts, and the error is returned. Resources are dropped (engine
/// processes killed) when their thread ends.
///
/// # Errors
///
/// `start` or a `job` failed, or a job panicked.
pub fn run_schedule<I, R, T>(
    start: impl Fn() -> Result<R, EngineError> + Sync,
    items: &[I],
    jobs: usize,
    job: impl Fn(&mut R, usize, &I) -> Result<T, EngineError> + Sync,
    name: impl Fn(usize, &I) -> String + Sync,
    mut on_done: impl FnMut(&T),
) -> Result<Vec<T>, EngineError>
where
    I: Sync,
    T: Send,
{
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let mut slots: Vec<Option<T>> = items.iter().map(|_| None).collect();
    let mut first_error: Option<EngineError> = None;

    thread::scope(|scope| {
        let (sender, results) = channel::<(usize, Result<T, EngineError>)>();
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            let sender = sender.clone();
            let (start, job, name, next, stop) = (&start, &job, &name, &next, &stop);
            scope.spawn(move || {
                let mut resources: Option<R> = None;
                while !stop.load(Ordering::SeqCst) {
                    let slot = next.fetch_add(1, Ordering::SeqCst);
                    let Some(item) = items.get(slot) else {
                        break;
                    };
                    let result = match resources.as_mut() {
                        Some(made) => Ok(made),
                        None => start().map(|made| resources.insert(made)),
                    }
                    .and_then(|made| {
                        catch_unwind(AssertUnwindSafe(|| job(made, slot, item))).unwrap_or_else(
                            |_| {
                                Err(EngineError::Panicked {
                                    game: name(slot, item),
                                })
                            },
                        )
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
                Ok(done) => {
                    on_done(&done);
                    slots[slot] = Some(done);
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
        .map(|(slot, done)| done.ok_or(EngineError::NotPlayed(slot)))
        .collect()
}

/// `Game N (opening K)`: a scheduled game in error messages.
#[must_use]
pub fn game_name(slot: usize, &(opening, _): &(usize, bool)) -> String {
    format!("Game {slot} (opening {opening})")
}

/// Play both colours of every opening in `pairs` (indices into
/// `openings`), A as Black first, on `jobs` threads (Python's
/// `play_schedule`). `start` makes a thread's pair of engines (A, B);
/// `on_game` sees each finished game. Errors as [`run_schedule`].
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
    on_game: impl FnMut(&GameRecord),
) -> Result<Vec<GameRecord>, EngineError>
where
    S: MoveSource,
    F: Fn() -> Result<(S, S), EngineError> + Sync,
{
    let games = schedule(pairs, openings.len())?;
    run_schedule(
        start,
        &games,
        jobs,
        |(a, b): &mut (S, S), _, &(opening, a_is_black)| {
            play_game(a, b, &openings[opening], opening, a_is_black, rules, false)
        },
        game_name,
        on_game,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::engine::client::Thought;
    use crate::match_cmd::game::Side;

    /// Plays the first empty cell of row `row`, or fails after
    /// `fail_after` moves.
    struct Rower {
        row: u8,
        fail_after: Option<usize>,
        played: usize,
    }

    impl MoveSource for Rower {
        fn think(&mut self, moves: &[Move], _diagnostics: bool) -> Result<Thought, EngineError> {
            if self.fail_after == Some(self.played) {
                return Err(EngineError::Exited {
                    label: "rower".to_owned(),
                    code: Some(1),
                });
            }
            self.played += 1;
            let col = (0..15u8)
                .find(|&c| !moves.contains(&Move::new(self.row, c)))
                .expect("a free cell");
            Ok(Thought {
                mv: Move::new(self.row, col),
                ms: 0.5,
                path: None,
            })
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
        assert_eq!(err.to_string(), "Engine rower exited (code 1)");
        assert_eq!(finished, 1, "A (4 moves in game 1) fails in game 2");

        let failing_start = || -> Result<(Rower, Rower), EngineError> {
            Err(EngineError::Reply {
                label: "x".to_owned(),
                message: "Unknown brain".to_owned(),
            })
        };
        let err = play_schedule(failing_start, &openings(), 0..6, RULES, 3, |_| {}).unwrap_err();
        assert_eq!(err.to_string(), "Engine x: Unknown brain");
    }

    #[test]
    fn a_panicking_game_becomes_an_error() {
        struct Panicker;
        impl MoveSource for Panicker {
            fn think(&mut self, _moves: &[Move], _: bool) -> Result<Thought, EngineError> {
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
            err.to_string().contains("opening 2") && err.to_string().contains("panicked"),
            "{}",
            err.to_string()
        );
    }

    #[test]
    fn a_missing_opening_is_an_error() {
        let err = schedule(0..3, 2).unwrap_err();
        assert_eq!(err.to_string(), "No opening 2");
        assert_eq!(schedule(1..2, 2).unwrap(), vec![(1, true), (1, false)]);
    }

    #[test]
    fn run_schedule_keeps_per_thread_resources_and_schedule_order() {
        let items: Vec<usize> = (0..10).collect();
        let starts = AtomicUsize::new(0);
        for jobs in [1, 3] {
            starts.store(0, Ordering::SeqCst);
            let mut seen = 0;
            let done = run_schedule(
                || {
                    starts.fetch_add(1, Ordering::SeqCst);
                    Ok(0_usize)
                },
                &items,
                jobs,
                |count: &mut usize, slot, &item| {
                    *count += 1;
                    Ok((slot, item * 2))
                },
                |slot, _| format!("item {slot}"),
                |_| seen += 1,
            )
            .unwrap();
            assert_eq!(seen, 10);
            assert!(starts.load(Ordering::SeqCst) <= jobs);
            assert_eq!(done, (0..10).map(|i| (i, 2 * i)).collect::<Vec<_>>());
        }
    }
}

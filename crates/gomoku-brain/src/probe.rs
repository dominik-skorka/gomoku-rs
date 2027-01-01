//! Probing candidate moves for the opponent's forced win.
//!
//! Port of `gomoku_brain/probe.py` at Python `57bead3`.
//!
//! Both brains end their forced-win defence the same way: candidate
//! replies, best first, are each checked with a threat search for the
//! opponent, and the first one after which the opponent has no forced win
//! in the searched threat space is played. That is a scoped negative, not
//! a proof of safety: a quiet reply outside the threat space can still
//! win. [`probe_in_order`] runs that loop.
//!
//! [`probe_in_parallel`] (#68) runs it on several threads, each with its own
//! copy of the position. It picks the candidate the serial loop would pick
//! from the same probe results: the first one with no forced win, not the
//! first to finish. More threads change the move only through time, when a
//! deadline cuts the probes off.

use std::panic::resume_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use gomoku_core::{Move, SearchBoard, Stone};

use crate::pns::PnsStatus;
use crate::search_budget::{SearchBudget, SearchTimeout, Stop, monotonic_clock};
use crate::search_state::SearchState;

/// What a probe found out about the opponent's forced win after a
/// candidate (Python's `Verdict`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// No forced win in the searched threat space (Python's
    /// `NO_WIN_IN_SCOPE`, alias `SAFE`): play this candidate. Scoped, not a
    /// proof of safety.
    NoWinInScope,
    /// The opponent has a forced win: skip this candidate.
    Lost,
    /// The probe ran out of budget: it proves nothing.
    Unproven,
}

impl Verdict {
    /// The verdict for the defending move from the opponent's proof-number
    /// search: a proof is [`Lost`](Self::Lost), a disproof
    /// [`NoWinInScope`](Self::NoWinInScope), anything else
    /// [`Unproven`](Self::Unproven).
    #[must_use]
    pub fn from_pns(status: PnsStatus) -> Self {
        match status {
            PnsStatus::Proved(_) => Self::Lost,
            PnsStatus::Disproved => Self::NoWinInScope,
            PnsStatus::Unknown => Self::Unproven,
        }
    }
}

/// The outcome of [`probe_in_order`] and [`probe_in_parallel`] (Python's
/// `ProbeResult`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProbeResult {
    /// Candidates after which the opponent has a forced win, in probe order
    /// and without repeats (Python keeps a set of cells).
    pub lost: Vec<Move>,
    /// The first candidate with no forced win in scope, if any.
    pub no_win_in_scope: Option<Move>,
    /// The first unproven candidate (before
    /// [`no_win_in_scope`](Self::no_win_in_scope), if that is set).
    pub unproven: Option<Move>,
    /// Candidates whose probe started; in parallel, only those up to
    /// [`no_win_in_scope`](Self::no_win_in_scope) count.
    pub probed: usize,
    /// Without a candidate with no win in scope: the deadline had passed
    /// when the loop ended (it may have stopped the loop before a probe).
    pub timed_out: bool,
}

impl ProbeResult {
    /// Adds the verdict of the next candidate in order; true when it is the
    /// one to play.
    fn record(&mut self, mv: Move, verdict: Verdict) -> bool {
        self.probed += 1;
        match verdict {
            Verdict::Lost => {
                if !self.lost.contains(&mv) {
                    self.lost.push(mv);
                }
            }
            Verdict::NoWinInScope => self.no_win_in_scope = Some(mv),
            Verdict::Unproven => self.unproven = self.unproven.or(Some(mv)),
        }
        verdict == Verdict::NoWinInScope
    }
}

/// Probe `candidates` (best first) for `stone` (Python's serial
/// `probe_in_order`).
///
/// Each candidate is played on `state` for `stone` and handed to `probe`,
/// then taken back. The loop stops at the first
/// [`Verdict::NoWinInScope`], or when `budget` has expired before a probe
/// starts. Without a candidate with no win in scope, `timed_out` is
/// whether the budget has expired at the end. On a budget with a deadline
/// that is one clock read per candidate checked and one more at the end,
/// also when the deadline stopped the loop, as in Python. A probe that returns
/// [`SearchTimeout`] counts as [`Verdict::Unproven`]. `state` is left as
/// it was.
///
/// Python's candidates are `(score, move)` pairs whose score it ignores;
/// here they are the moves. A candidate that cannot be played (off the
/// board or occupied, or `stone` is [`Stone::Empty`]) is skipped and not
/// counted in [`ProbeResult::probed`]; Python's callers never pass one.
///
/// # Examples
///
/// ```
/// use gomoku_brain::SearchState;
/// use gomoku_brain::probe::{Verdict, probe_in_order};
/// use gomoku_brain::search_budget::SearchBudget;
/// use gomoku_core::{Board, BoardView, Move, Stone};
///
/// let board = Board::new(15).unwrap();
/// let mut state = SearchState::from_board(&board, Stone::Black);
/// let candidates = [Move::new(0, 0), Move::new(7, 7), Move::new(3, 3)];
/// // A probe that finds a forced win after every move but the centre.
/// let result = probe_in_order(&mut state, Stone::Black, &candidates, SearchBudget::UNLIMITED, |after| {
///     Ok(if after.get(7, 7) == Some(Stone::Black) {
///         Verdict::NoWinInScope
///     } else {
///         Verdict::Lost
///     })
/// });
/// assert_eq!(result.no_win_in_scope, Some(Move::new(7, 7)));
/// assert_eq!(result.lost, vec![Move::new(0, 0)]);
/// assert_eq!(result.probed, 2);
/// ```
pub fn probe_in_order(
    state: &mut SearchState,
    stone: Stone,
    candidates: &[Move],
    budget: SearchBudget<'_>,
    mut probe: impl FnMut(&mut SearchState) -> Result<Verdict, SearchTimeout>,
) -> ProbeResult {
    let mut result = ProbeResult::default();
    for &mv in candidates {
        if budget.expired() {
            // Python breaks here and then reads the clock once more below.
            break;
        }
        if state.make(mv, stone).is_err() {
            continue;
        }
        let verdict = probe(state).unwrap_or(Verdict::Unproven);
        let undone = state.unmake();
        debug_assert_eq!(undone, Some((mv, stone)), "the candidate is taken back");
        if result.record(mv, verdict) {
            return result;
        }
    }
    result.timed_out = budget.expired();
    result
}

/// [`probe_in_order`] on up to `threads` threads (Python's `_parallel`).
///
/// `new_probe` is called once on each thread and gives the probe that
/// thread uses, with whatever it keeps between candidates (caches). The
/// threads take the candidates in order. A candidate with no forced win in
/// scope stops the probes of the candidates after it; those before it are
/// finished, because one of them may still be preferred. Python stops the
/// later probes only once every earlier verdict is known, with the same
/// result.
///
/// A probe must work on the budget it is given, which is how it is stopped.
/// That budget has the time `budget` has left, measured on the real clock:
/// the clock of `budget` cannot be shared between threads and is read only
/// before the probes and, without a candidate with no win in scope, after
/// them.
///
/// # Panics
///
/// When a probe panics, after the other threads have finished, or when the
/// system cannot start a thread.
///
/// # Examples
///
/// ```
/// use gomoku_brain::SearchState;
/// use gomoku_brain::probe::{Verdict, probe_in_parallel};
/// use gomoku_brain::search_budget::SearchBudget;
/// use gomoku_core::{Board, BoardView, Move, Stone};
///
/// let state = SearchState::from_board(&Board::new(15).unwrap(), Stone::Black);
/// let candidates = [Move::new(0, 0), Move::new(7, 7), Move::new(3, 3)];
/// // A probe that finds a forced win only after the first candidate.
/// let result = probe_in_parallel(
///     &state,
///     Stone::Black,
///     &candidates,
///     SearchBudget::UNLIMITED,
///     2,
///     || {
///         |after: &mut SearchState, _: SearchBudget<'_>| {
///             Ok(if after.get(0, 0) == Some(Stone::Black) {
///                 Verdict::Lost
///             } else {
///                 Verdict::NoWinInScope
///             })
///         }
///     },
/// );
/// assert_eq!(result.no_win_in_scope, Some(Move::new(7, 7)));
/// assert_eq!(result.lost, vec![Move::new(0, 0)]);
/// ```
pub fn probe_in_parallel<P>(
    state: &SearchState,
    stone: Stone,
    candidates: &[Move],
    budget: SearchBudget<'_>,
    threads: usize,
    new_probe: impl Fn() -> P + Sync,
) -> ProbeResult
where
    P: FnMut(&mut SearchState, SearchBudget<'_>) -> Result<Verdict, SearchTimeout>,
{
    // The clock starts after the read, so once a probe runs out of time,
    // `budget` has expired too.
    let seconds = budget.remaining();
    let cancel = budget.cancel();
    let clock = monotonic_clock();
    let next = AtomicUsize::new(0);
    let first_safe = AtomicUsize::new(usize::MAX);

    let work = || {
        let mut state = state.clone();
        let mut probe = new_probe();
        let mut verdicts = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(&mv) = candidates.get(index) else {
                break;
            };
            let stop = Stop {
                first_safe: &first_safe,
                index,
            };
            let budget = SearchBudget::for_probe(seconds, &clock, stop).cancelled_by(cancel);
            if budget.expired() {
                break;
            }
            if state.make(mv, stone).is_err() {
                continue;
            }
            let verdict = probe(&mut state, budget).unwrap_or(Verdict::Unproven);
            let undone = state.unmake();
            debug_assert_eq!(undone, Some((mv, stone)), "the candidate is taken back");
            if verdict == Verdict::NoWinInScope {
                first_safe.fetch_min(index, Ordering::Relaxed);
            }
            verdicts.push((index, verdict));
        }
        verdicts
    };
    let mut verdicts: Vec<(usize, Verdict)> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.clamp(1, candidates.len().max(1)))
            .map(|_| scope.spawn(work))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect()
    });
    verdicts.sort_unstable_by_key(|&(index, _)| index);

    let mut result = ProbeResult::default();
    for (index, verdict) in verdicts {
        if result.record(candidates[index], verdict) {
            return result;
        }
    }
    result.timed_out = budget.expired();
    result
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use gomoku_core::{Board, BoardView};

    use crate::rng::SplitMix64;

    use super::*;

    fn empty_state() -> SearchState {
        SearchState::from_board(&Board::new(15).expect("15 is a valid size"), Stone::Black)
    }

    const A: Move = Move { row: 1, col: 1 };
    const B: Move = Move { row: 2, col: 2 };
    const C: Move = Move { row: 3, col: 3 };
    const D: Move = Move { row: 4, col: 4 };

    /// A probe giving each candidate a fixed answer, by the cell played.
    fn verdicts(
        answers: &[(Move, Result<Verdict, SearchTimeout>)],
    ) -> impl FnMut(&mut SearchState) -> Result<Verdict, SearchTimeout> + '_ {
        |after| {
            let (mv, _) = after.last_move().expect("a candidate was played");
            answers
                .iter()
                .find(|(cell, _)| *cell == mv)
                .map_or(Ok(Verdict::Unproven), |(_, answer)| *answer)
        }
    }

    #[test]
    fn from_pns_maps_each_status() {
        assert_eq!(Verdict::from_pns(PnsStatus::Proved(A)), Verdict::Lost);
        assert_eq!(
            Verdict::from_pns(PnsStatus::Disproved),
            Verdict::NoWinInScope
        );
        assert_eq!(Verdict::from_pns(PnsStatus::Unknown), Verdict::Unproven);
    }

    #[test]
    fn stops_at_the_first_no_win_and_records_what_came_before() {
        let mut state = empty_state();
        let before = state.zobrist();
        let answers = [
            (A, Ok(Verdict::Lost)),
            (B, Err(SearchTimeout)),
            (C, Ok(Verdict::Unproven)),
            (D, Ok(Verdict::NoWinInScope)),
        ];
        let result = probe_in_order(
            &mut state,
            Stone::White,
            &[A, B, C, D, Move::new(5, 5)],
            SearchBudget::UNLIMITED,
            verdicts(&answers),
        );
        assert_eq!(
            result,
            ProbeResult {
                lost: vec![A],
                no_win_in_scope: Some(D),
                unproven: Some(B), // a probe timeout counts as unproven
                probed: 4,
                timed_out: false,
            }
        );
        assert_eq!(state.zobrist(), before);
        assert_eq!(state.ply(), 0);
    }

    #[test]
    fn without_a_no_win_every_candidate_is_probed() {
        let mut state = empty_state();
        let answers = [(A, Ok(Verdict::Lost)), (B, Ok(Verdict::Lost))];
        let result = probe_in_order(
            &mut state,
            Stone::Black,
            &[A, B, A],
            SearchBudget::UNLIMITED,
            verdicts(&answers),
        );
        assert_eq!(result.lost, vec![A, B], "repeats are recorded once");
        assert_eq!((result.no_win_in_scope, result.unproven), (None, None));
        assert_eq!((result.probed, result.timed_out), (3, false));
    }

    #[test]
    fn the_deadline_stops_the_loop_before_a_probe() {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        // Read 1 starts the budget: deadline 3, reached on read 3, which is
        // the check before the second candidate.
        let budget = SearchBudget::start(2.0, &clock);
        let mut state = empty_state();
        let result = probe_in_order(&mut state, Stone::Black, &[A, B, C], budget, |_| {
            Ok(Verdict::Unproven)
        });
        assert_eq!(result.probed, 1);
        assert_eq!(result.unproven, Some(A));
        assert!(result.timed_out);
        assert_eq!(reads.get(), 4, "one more read after the loop, as Python");
        assert_eq!(state.ply(), 0);
    }

    #[test]
    fn the_last_check_sets_timed_out_after_the_loop() {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        // Deadline 4: the two checks before the probes (reads 2, 3) pass,
        // the final check (read 4) finds it expired.
        let budget = SearchBudget::start(3.0, &clock);
        let mut state = empty_state();
        let result = probe_in_order(&mut state, Stone::Black, &[A, B], budget, |_| {
            Ok(Verdict::Lost)
        });
        assert_eq!((result.probed, result.timed_out), (2, true));
        assert_eq!(reads.get(), 4);
    }

    /// The probes have a clock of their own, but the flag reaches them.
    #[test]
    fn cancelling_stops_the_probes_of_every_thread() {
        let cancel = AtomicBool::new(false);
        let clock = || 0.0;
        let budget = SearchBudget::start(0.0, &clock).cancelled_by(Some(&cancel));
        let started = Barrier::new(2);
        let result = probe_in_parallel(&empty_state(), Stone::Black, &[A, B], budget, 2, || {
            |_: &mut SearchState, budget: SearchBudget<'_>| {
                // Both probes run; then the first one cancels the search.
                if started.wait().is_leader() {
                    cancel.store(true, Ordering::Relaxed);
                }
                loop {
                    budget.checkpoint()?;
                    thread::yield_now();
                }
            }
        });
        assert_eq!((result.probed, result.unproven), (2, Some(A)));
        assert!(result.timed_out);
    }

    #[test]
    fn unplayable_candidates_are_skipped() {
        let board = Board::new(15)
            .expect("15 is a valid size")
            .place_stone(A, Stone::White)
            .expect("an empty cell on the board");
        let mut state = SearchState::from_board(&board, Stone::Black);
        let result = probe_in_order(
            &mut state,
            Stone::Black,
            &[A, Move::new(20, 0), B],
            SearchBudget::UNLIMITED,
            |after| {
                assert_eq!(after.get(2, 2), Some(Stone::Black));
                Ok(Verdict::NoWinInScope)
            },
        );
        assert_eq!((result.no_win_in_scope, result.probed), (Some(B), 1));
        assert_eq!(state.ply(), 0);
        assert!(
            probe_in_order(
                &mut state,
                Stone::Empty,
                &[B],
                SearchBudget::UNLIMITED,
                |_| { Ok(Verdict::NoWinInScope) }
            )
            .no_win_in_scope
            .is_none()
        );
    }

    /// Waits for `done`; fails the test instead of hanging it.
    fn wait_until(done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(30), "nothing came");
            thread::yield_now();
        }
    }

    fn played(after: &SearchState) -> Move {
        after.last_move().expect("a candidate was played").0
    }

    #[test]
    fn threads_give_the_serial_result() {
        let mut rng = SplitMix64::new(68);
        let board = Board::new(15)
            .expect("15 is a valid size")
            .place_stone(D, Stone::White)
            .expect("an empty cell on the board");
        let mut state = SearchState::from_board(&board, Stone::Black);
        for round in 0..300 {
            // Up to 11 candidates, some of them repeated or occupied.
            let answers: Vec<_> = (0..rng.below(12))
                .map(|_| {
                    let mv = match rng.below(10) {
                        0 => D,
                        n => Move::new(8, u8::try_from(n).expect("small")),
                    };
                    let answer = match rng.below(8) {
                        0 => Ok(Verdict::NoWinInScope),
                        1 | 2 => Ok(Verdict::Unproven),
                        3 => Err(SearchTimeout),
                        _ => Ok(Verdict::Lost),
                    };
                    (mv, answer)
                })
                .collect();
            let candidates: Vec<Move> = answers.iter().map(|&(mv, _)| mv).collect();
            let serial = probe_in_order(
                &mut state,
                Stone::Black,
                &candidates,
                SearchBudget::UNLIMITED,
                verdicts(&answers),
            );
            for threads in [0, 1, 2, 4, 64] {
                let parallel = probe_in_parallel(
                    &state,
                    Stone::Black,
                    &candidates,
                    SearchBudget::UNLIMITED,
                    threads,
                    || {
                        let mut probe = verdicts(&answers);
                        move |after: &mut SearchState, _: SearchBudget<'_>| probe(after)
                    },
                );
                assert_eq!(parallel, serial, "round {round}, {threads} threads");
            }
        }
    }

    #[test]
    fn a_no_win_stops_the_probes_after_it() {
        let both_started = Barrier::new(2);
        let result = probe_in_parallel(
            &empty_state(),
            Stone::Black,
            &[A, B, C, D],
            SearchBudget::UNLIMITED,
            2,
            || {
                |after: &mut SearchState, budget: SearchBudget<'_>| match played(after) {
                    A => {
                        both_started.wait();
                        Ok(Verdict::NoWinInScope)
                    }
                    B => {
                        both_started.wait();
                        wait_until(|| budget.expired());
                        budget.checkpoint().map(|()| Verdict::NoWinInScope)
                    }
                    other => panic!("{other:?} came after the preferred candidate"),
                }
            },
        );
        assert_eq!(
            result,
            ProbeResult {
                no_win_in_scope: Some(A),
                probed: 1,
                ..ProbeResult::default()
            }
        );
    }

    #[test]
    fn a_no_win_leaves_the_probes_before_it_running() {
        for (first, expected) in [
            (Verdict::NoWinInScope, Some(A)),
            (Verdict::Lost, Some(B)),
            (Verdict::Unproven, Some(B)),
        ] {
            let later_done = AtomicBool::new(false);
            let result = probe_in_parallel(
                &empty_state(),
                Stone::Black,
                &[A, B],
                SearchBudget::UNLIMITED,
                2,
                || {
                    |after: &mut SearchState, budget: SearchBudget<'_>| {
                        if played(after) == B {
                            later_done.store(true, Ordering::Relaxed);
                            return Ok(Verdict::NoWinInScope);
                        }
                        wait_until(|| later_done.load(Ordering::Relaxed));
                        // Time for the other thread to store its result.
                        thread::sleep(Duration::from_millis(20));
                        budget.checkpoint().expect("a better candidate goes on");
                        Ok(first)
                    }
                },
            );
            assert_eq!(result.no_win_in_scope, expected);
            assert_eq!(
                result.unproven,
                (first == Verdict::Unproven).then_some(A),
                "the unproven candidate before the preferred one"
            );
        }
    }

    #[test]
    fn a_spent_budget_starts_no_parallel_probe() {
        let clock = || 10.0;
        let spent = SearchBudget::start(1.0, &clock).shortened(2.0);
        let result = probe_in_parallel(&empty_state(), Stone::Black, &[A, B], spent, 2, || {
            |_: &mut SearchState, _: SearchBudget<'_>| panic!("no probe may start")
        });
        assert_eq!(
            result,
            ProbeResult {
                timed_out: true,
                ..ProbeResult::default()
            }
        );
    }

    #[test]
    fn the_deadline_ends_parallel_probes() {
        let clock = monotonic_clock();
        let result = probe_in_parallel(
            &empty_state(),
            Stone::Black,
            &[A, B, C],
            SearchBudget::start(0.05, &clock),
            2,
            || {
                |_: &mut SearchState, budget: SearchBudget<'_>| {
                    wait_until(|| budget.expired());
                    budget.checkpoint().map(|()| Verdict::NoWinInScope)
                }
            },
        );
        assert_eq!((result.no_win_in_scope, result.timed_out), (None, true));
        assert!(result.lost.is_empty() && result.probed <= 2);
    }

    #[test]
    fn parallel_probes_read_the_callers_clock_only_around_them() {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let budget = SearchBudget::start(1_000.0, &clock); // read 1
        let result = probe_in_parallel(&empty_state(), Stone::Black, &[A, B, C], budget, 2, || {
            |_: &mut SearchState, budget: SearchBudget<'_>| {
                assert!(budget.deadline().is_some(), "the probes keep the deadline");
                budget.checkpoint().map(|()| Verdict::Lost)
            }
        });
        assert_eq!((result.probed, result.timed_out), (3, false));
        assert_eq!(reads.get(), 3);
    }

    #[test]
    #[should_panic(expected = "a broken probe")]
    fn a_panic_in_a_probe_reaches_the_caller() {
        probe_in_parallel(
            &empty_state(),
            Stone::Black,
            &[A, B],
            SearchBudget::UNLIMITED,
            2,
            || |_: &mut SearchState, _: SearchBudget<'_>| panic!("a broken probe"),
        );
    }
}

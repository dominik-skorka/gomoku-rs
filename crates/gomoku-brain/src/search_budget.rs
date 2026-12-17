//! Cooperative wall-clock limit for one move.
//!
//! Port of `gomoku_brain/search_budget.py` at Python `57bead3`, without the
//! parts only VCF, the `threat` brain and `probe_threads` use (child
//! budgets and stop events). The search calls [`SearchBudget::checkpoint`]
//! at fixed places; once the deadline has passed, it returns
//! [`SearchTimeout`] and the search unwinds with `?`.
//!
//! The clock is a function returning seconds, injected like Python's
//! `clock` argument: [`monotonic_clock`] in play, a counting clock in the
//! parity tests, where it makes timeouts reproducible move for move.

use std::fmt;
use std::time::Instant;

/// The search ran out of time (Python's `SearchTimeout`): the interrupted
/// work has no score and no move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchTimeout;

impl fmt::Display for SearchTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the search ran out of time")
    }
}

impl std::error::Error for SearchTimeout {}

/// A clock: the current time in seconds, never decreasing.
pub type Clock<'c> = &'c dyn Fn() -> f64;

/// The clock of an unlimited budget, which never reads it.
fn unread_clock() -> f64 {
    0.0
}

/// A deadline on a clock (Python's `SearchBudget`).
#[derive(Clone, Copy)]
pub struct SearchBudget<'c> {
    /// `None` is Python's `inf`: no deadline, and the clock is never read.
    deadline: Option<f64>,
    clock: Clock<'c>,
}

impl fmt::Debug for SearchBudget<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchBudget")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

impl SearchBudget<'static> {
    /// No deadline (Python's `UNLIMITED`).
    pub const UNLIMITED: Self = Self {
        deadline: None,
        clock: &unread_clock,
    };
}

impl<'c> SearchBudget<'c> {
    /// A budget of `seconds` from now on `clock` (Python's
    /// `SearchBudget.start`): the deadline is `clock() + seconds`. A limit
    /// of 0 means no deadline and does not read the clock.
    #[must_use]
    pub fn start(seconds: f64, clock: Clock<'c>) -> Self {
        let deadline = (seconds != 0.0).then(|| clock() + seconds);
        Self { deadline, clock }
    }

    /// Whether the deadline has passed (`clock() >= deadline`). Reads the
    /// clock once if there is a deadline, never otherwise.
    #[must_use]
    pub fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| (self.clock)() >= deadline)
    }

    /// `Err(SearchTimeout)` once the deadline has passed (Python's
    /// `checkpoint`).
    ///
    /// # Errors
    ///
    /// [`SearchTimeout`] when [`expired`](Self::expired).
    pub fn checkpoint(&self) -> Result<(), SearchTimeout> {
        if self.expired() {
            Err(SearchTimeout)
        } else {
            Ok(())
        }
    }
}

/// A monotonic clock in seconds since this call, for play.
pub fn monotonic_clock() -> impl Fn() -> f64 {
    let start = Instant::now();
    move || start.elapsed().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A clock whose n-th read returns `n` (and counts the reads).
    fn counting(reads: &Cell<u32>) -> impl Fn() -> f64 + '_ {
        || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        }
    }

    #[test]
    fn no_limit_never_reads_the_clock() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        let budget = SearchBudget::start(0.0, &clock);
        for _ in 0..10 {
            assert_eq!(budget.checkpoint(), Ok(()));
        }
        assert_eq!(reads.get(), 0);
        assert!(!SearchBudget::UNLIMITED.expired());
    }

    #[test]
    fn the_deadline_passes_on_a_fixed_read() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        // Read 1 starts the budget: deadline 1 + 3 = 4, reached on read 4.
        let budget = SearchBudget::start(3.0, &clock);
        assert_eq!(budget.checkpoint(), Ok(()));
        assert_eq!(budget.checkpoint(), Ok(()));
        assert_eq!(budget.checkpoint(), Err(SearchTimeout));
        assert!(budget.expired());
        assert_eq!(reads.get(), 5);
    }

    #[test]
    fn the_monotonic_clock_starts_near_zero_and_never_decreases() {
        let clock = monotonic_clock();
        let (a, b) = (clock(), clock());
        assert!((0.0..1.0).contains(&a) && b >= a);
    }
}

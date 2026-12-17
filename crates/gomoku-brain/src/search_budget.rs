//! Cooperative wall-clock limit for one move.
//!
//! Port of `gomoku_brain/search_budget.py` at Python `57bead3`, without the
//! parts only parallel probes use (stop events, decision 2A in #27). The
//! search calls [`SearchBudget::checkpoint`]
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

/// The clock of an unlimited budget: it never moves, so the budget never
/// expires.
fn unread_clock() -> f64 {
    0.0
}

/// A deadline on a clock (Python's `SearchBudget`).
#[derive(Clone, Copy)]
pub struct SearchBudget<'c> {
    /// `None` is Python's `inf`: no deadline. Only [`SearchBudget::child`]
    /// and [`SearchBudget::remaining`] read the clock then.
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

    /// A budget of at most `seconds` from now within this one (Python's
    /// `child`): the deadline is `min(deadline, clock() + seconds)`.
    ///
    /// Reads the clock once, also on a budget without a deadline. A child
    /// of [`UNLIMITED`](Self::UNLIMITED) reads its clock, which always
    /// returns 0, so it never expires for a positive `seconds`. An infinite
    /// or NaN `clock() + seconds` keeps the parent's deadline, as Python's
    /// `min` does.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::cell::Cell;
    ///
    /// use gomoku_brain::search_budget::SearchBudget;
    ///
    /// let reads = Cell::new(0_u32);
    /// let clock = || {
    ///     reads.set(reads.get() + 1);
    ///     f64::from(reads.get())
    /// };
    /// let parent = SearchBudget::start(100.0, &clock); // read 1: deadline 101
    /// let child = parent.child(2.0); // read 2: deadline 4
    /// assert!(!child.expired()); // read 3
    /// assert!(child.expired()); // read 4
    /// assert!(!parent.expired()); // read 5
    /// ```
    #[must_use]
    pub fn child(&self, seconds: f64) -> Self {
        let candidate = (self.clock)() + seconds;
        let deadline = match self.deadline {
            Some(deadline) if candidate < deadline => Some(candidate),
            None if candidate < f64::INFINITY => Some(candidate),
            other => other,
        };
        Self {
            deadline,
            clock: self.clock,
        }
    }

    /// The same budget with its deadline `seconds` earlier, without reading
    /// the clock (Python's `replace(budget, deadline=budget.deadline -
    /// seconds)`, used by the `threat` brain to keep time for its
    /// fallback). A budget without a deadline is returned unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::search_budget::SearchBudget;
    ///
    /// let clock = || 10.0;
    /// let budget = SearchBudget::start(5.0, &clock); // deadline 15
    /// assert_eq!(budget.shortened(0.5).deadline(), Some(14.5));
    /// assert_eq!(SearchBudget::start(0.0, &clock).shortened(0.5).deadline(), None);
    /// ```
    #[must_use]
    pub fn shortened(&self, seconds: f64) -> Self {
        Self {
            deadline: self.deadline.map(|deadline| deadline - seconds),
            clock: self.clock,
        }
    }

    /// Whether the deadline has passed (`clock() >= deadline`). Reads the
    /// clock once if there is a deadline, never otherwise.
    #[must_use]
    pub fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| (self.clock)() >= deadline)
    }

    /// The deadline on the clock, `None` without one (Python's `inf`).
    #[must_use]
    pub fn deadline(&self) -> Option<f64> {
        self.deadline
    }

    /// Seconds left before the deadline, never negative (Python's
    /// `remaining`: `max(0, deadline - clock())`); infinite without a
    /// deadline.
    ///
    /// Reads the clock once, also on a budget without a deadline, as Python
    /// does.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::cell::Cell;
    ///
    /// use gomoku_brain::search_budget::SearchBudget;
    ///
    /// let reads = Cell::new(0_u32);
    /// let clock = || {
    ///     reads.set(reads.get() + 1);
    ///     f64::from(reads.get())
    /// };
    /// let budget = SearchBudget::start(3.0, &clock); // read 1: deadline 4
    /// assert_eq!(budget.remaining(), 2.0); // read 2
    /// assert_eq!(budget.remaining(), 1.0); // read 3
    /// assert_eq!(budget.remaining(), 0.0); // read 4
    /// assert_eq!(budget.remaining(), 0.0); // read 5: past, not negative
    /// assert_eq!(SearchBudget::start(0.0, &clock).remaining(), f64::INFINITY); // read 6
    /// assert_eq!(reads.get(), 6);
    /// ```
    #[must_use]
    pub fn remaining(&self) -> f64 {
        let now = (self.clock)();
        match self.deadline {
            Some(deadline) if deadline - now > 0.0 => deadline - now,
            Some(_) => 0.0,
            None => f64::INFINITY,
        }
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
    fn a_child_takes_the_earlier_deadline() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        let parent = SearchBudget::start(10.0, &clock); // deadline 11
        let short = parent.child(3.0); // read 2: deadline 5
        assert_eq!(short.deadline, Some(5.0));
        let long = parent.child(100.0); // read 3: keeps 11
        assert_eq!(long.deadline, Some(11.0));
        assert_eq!(parent.child(f64::NAN).deadline, Some(11.0));
        assert_eq!(reads.get(), 4);
    }

    #[test]
    fn a_child_of_no_deadline_reads_the_clock() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        let parent = SearchBudget::start(0.0, &clock);
        assert_eq!(parent.child(2.0).deadline, Some(3.0));
        assert_eq!(parent.child(f64::INFINITY).deadline, None);
        assert_eq!(reads.get(), 2);
        assert_eq!(SearchBudget::UNLIMITED.child(5.0).deadline, Some(5.0));
        assert!(!SearchBudget::UNLIMITED.child(5.0).expired());
    }

    #[test]
    fn remaining_reads_the_clock_with_and_without_a_deadline() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        let budget = SearchBudget::start(10.0, &clock); // deadline 11
        assert_eq!(budget.remaining(), 9.0); // read 2
        assert_eq!(reads.get(), 2);
        let open = SearchBudget::start(0.0, &clock);
        assert_eq!(open.remaining(), f64::INFINITY); // read 3
        assert_eq!(reads.get(), 3);
        let short = SearchBudget::start(1.0, &clock); // read 4: deadline 5
        assert_eq!(short.remaining(), 0.0); // read 5
        assert_eq!(short.remaining(), 0.0); // read 6: never negative
        assert_eq!(reads.get(), 6);
        assert_eq!(SearchBudget::UNLIMITED.remaining(), f64::INFINITY);
    }

    #[test]
    fn the_monotonic_clock_starts_near_zero_and_never_decreases() {
        let clock = monotonic_clock();
        let (a, b) = (clock(), clock());
        assert!((0.0..1.0).contains(&a) && b >= a);
    }
}

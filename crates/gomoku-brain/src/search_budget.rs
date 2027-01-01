//! Cooperative wall-clock limit for one move.
//!
//! Port of `gomoku_brain/search_budget.py` at Python `57bead3`. The search
//! calls [`SearchBudget::checkpoint`] at fixed places; once the deadline has
//! passed, it returns [`SearchTimeout`] and the search unwinds with `?`.
//!
//! A parallel probe (#68) can also be stopped before its deadline, when an
//! earlier candidate makes its result useless (in place of Python's
//! stop events), and any search when its result is no longer wanted
//! ([`Decide::decide_unless_cancelled`](crate::Decide::decide_unless_cancelled)).
//!
//! The clock is a function returning seconds, injected like Python's
//! `clock` argument: [`monotonic_clock`] in play, a counting clock in the
//! parity tests, where it makes timeouts reproducible move for move.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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

/// Stops the probe of the candidate at `index` as soon as `first_safe`, the
/// lowest index found with no forced win in scope, is below it. Probes of
/// better candidates go on: one of them may still be preferred.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stop<'c> {
    pub(crate) first_safe: &'c AtomicUsize,
    pub(crate) index: usize,
}

impl Stop<'_> {
    fn is_set(self) -> bool {
        // The index guards no other data, so no ordering is needed.
        self.first_safe.load(Ordering::Relaxed) < self.index
    }
}

/// A deadline on a clock (Python's `SearchBudget`).
#[derive(Clone, Copy)]
pub struct SearchBudget<'c> {
    /// `None` is Python's `inf`: no deadline. Only [`SearchBudget::child`]
    /// and [`SearchBudget::remaining`] read the clock then.
    deadline: Option<f64>,
    clock: Clock<'c>,
    /// Set only for parallel probes; children inherit it.
    stop: Option<Stop<'c>>,
    /// Ends the whole search once it is true; children inherit it.
    cancel: Option<&'c AtomicBool>,
}

impl fmt::Debug for SearchBudget<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchBudget")
            .field("deadline", &self.deadline)
            .field("stop", &self.stop)
            .field("cancel", &self.cancel)
            .finish_non_exhaustive()
    }
}

impl SearchBudget<'static> {
    /// No deadline (Python's `UNLIMITED`).
    pub const UNLIMITED: Self = Self {
        deadline: None,
        clock: &unread_clock,
        stop: None,
        cancel: None,
    };
}

impl<'c> SearchBudget<'c> {
    /// A budget of `seconds` from now on `clock` (Python's
    /// `SearchBudget.start`): the deadline is `clock() + seconds`. A limit
    /// of 0 means no deadline and does not read the clock.
    #[must_use]
    pub fn start(seconds: f64, clock: Clock<'c>) -> Self {
        let deadline = (seconds != 0.0).then(|| clock() + seconds);
        Self {
            deadline,
            clock,
            stop: None,
            cancel: None,
        }
    }

    /// A budget for a parallel probe: until `clock` shows `deadline`
    /// (infinite means no deadline) or `stop` is set. Does not read the
    /// clock.
    pub(crate) fn for_probe(deadline: f64, clock: Clock<'c>, stop: Stop<'c>) -> Self {
        Self {
            deadline: (deadline < f64::INFINITY).then_some(deadline),
            clock,
            stop: Some(stop),
            cancel: None,
        }
    }

    /// The same budget, which also ends once `cancel` is true.
    pub(crate) fn cancelled_by(self, cancel: Option<&'c AtomicBool>) -> Self {
        Self { cancel, ..self }
    }

    /// What [`cancelled_by`](Self::cancelled_by) set.
    pub(crate) fn cancel(&self) -> Option<&'c AtomicBool> {
        self.cancel
    }

    fn stopped(&self) -> bool {
        // The flag guards no other data, so no ordering is needed.
        self.cancel
            .is_some_and(|cancel| cancel.load(Ordering::Relaxed))
            || self.stop.is_some_and(Stop::is_set)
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
        Self { deadline, ..*self }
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
            ..*self
        }
    }

    /// Whether the deadline has passed (`clock() >= deadline`), or the search
    /// or parallel probe this budget belongs to has been stopped. Reads the
    /// clock once if there is a deadline, never otherwise or once stopped.
    #[must_use]
    pub fn expired(&self) -> bool {
        self.stopped()
            || self
                .deadline
                .is_some_and(|deadline| (self.clock)() >= deadline)
    }

    /// The deadline on the clock, `None` without one (Python's `inf`).
    #[must_use]
    pub fn deadline(&self) -> Option<f64> {
        self.deadline
    }

    /// Seconds left before the deadline, never negative (Python's
    /// `remaining`: `max(0, deadline - clock())`); infinite without a
    /// deadline; 0 once the search or a parallel probe has been stopped.
    ///
    /// Reads the clock once, also on a budget without a deadline, as Python
    /// does; a stopped budget does not read it.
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
        if self.stopped() {
            return 0.0;
        }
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

/// The result of `search` at `depth`, or at the last depth it finished within
/// `budget` (Python's `deepen`).
///
/// Depth 1 gets no deadline, so there is always a result unless the search is
/// cancelled. Without a deadline only `depth` itself is searched.
///
/// # Errors
///
/// [`SearchTimeout`] when the search was cancelled before it had a result.
pub(crate) fn deepen<T>(
    depth: u8,
    budget: SearchBudget<'_>,
    mut search: impl FnMut(u8, SearchBudget<'_>) -> Result<T, SearchTimeout>,
) -> Result<T, SearchTimeout> {
    let first = if budget.deadline.is_none() { depth } else { 1 };
    let endless = SearchBudget {
        deadline: None,
        ..budget
    };
    let mut result = search(first, endless)?;
    for deeper in first + 1..=depth {
        match search(deeper, budget) {
            Ok(finished) => result = finished,
            Err(SearchTimeout) => break,
        }
    }
    Ok(result)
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
    fn a_stopped_probe_has_no_time_left_and_reads_no_clock() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        let first_safe = AtomicUsize::new(usize::MAX);
        let budget = |index| {
            let first_safe = &first_safe;
            SearchBudget::for_probe(f64::INFINITY, &clock, Stop { first_safe, index })
        };
        let (earlier, same, later) = (budget(1), budget(2), budget(3));
        let child = later.child(100.0); // read 1
        assert!(!later.expired() && !child.shortened(1.0).expired()); // read 2
        first_safe.store(2, Ordering::Relaxed);
        for stopped in [later, child, child.shortened(1.0)] {
            assert_eq!(stopped.checkpoint(), Err(SearchTimeout));
            assert_eq!(stopped.remaining(), 0.0);
        }
        assert_eq!(reads.get(), 2);
        assert!(!earlier.expired() && !same.expired());
        assert_eq!(earlier.remaining(), f64::INFINITY);
    }

    #[test]
    fn a_cancelled_budget_has_no_time_left_and_reads_no_clock() {
        let reads = Cell::new(0);
        let clock = counting(&reads);
        let cancel = AtomicBool::new(false);
        let open = SearchBudget::start(0.0, &clock).cancelled_by(Some(&cancel));
        let timed = SearchBudget::start(100.0, &clock).cancelled_by(Some(&cancel)); // read 1
        let budgets = [open, timed, timed.child(50.0), timed.shortened(1.0)]; // read 2
        assert!(budgets.iter().all(|budget| !budget.expired())); // reads 3-5
        cancel.store(true, Ordering::Relaxed);
        for budget in budgets {
            assert_eq!(budget.checkpoint(), Err(SearchTimeout));
            assert_eq!(budget.remaining(), 0.0);
        }
        assert_eq!(reads.get(), 5);
    }

    /// The clock is a function and cannot be shown.
    #[test]
    fn debug_shows_what_ends_a_budget() {
        let clock = || 1.0;
        let cancel = AtomicBool::new(true);
        let budget = SearchBudget::start(2.0, &clock).cancelled_by(Some(&cancel));
        assert_eq!(
            format!("{budget:?}"),
            "SearchBudget { deadline: Some(3.0), stop: None, cancel: Some(true), .. }"
        );
    }

    #[test]
    fn deepening_ends_without_a_result_only_when_cancelled() {
        let clock = || 0.0;
        let cancel = AtomicBool::new(false);
        for seconds in [0.0, 5.0] {
            let budget = SearchBudget::start(seconds, &clock).cancelled_by(Some(&cancel));
            let run = || {
                deepen(3, budget, |depth, budget| {
                    budget.checkpoint().map(|()| depth)
                })
            };
            cancel.store(false, Ordering::Relaxed);
            assert_eq!(run(), Ok(3), "{seconds}");
            cancel.store(true, Ordering::Relaxed);
            assert_eq!(run(), Err(SearchTimeout), "{seconds}");
        }
    }

    #[test]
    fn a_probe_budget_ends_at_its_deadline() {
        let first_safe = AtomicUsize::new(usize::MAX);
        let stop = Stop {
            first_safe: &first_safe,
            index: 0,
        };
        let clock = || 5.0;
        assert_eq!(SearchBudget::for_probe(7.0, &clock, stop).remaining(), 2.0);
        assert!(SearchBudget::for_probe(5.0, &clock, stop).expired());
        assert!(SearchBudget::for_probe(0.0, &clock, stop).expired());
    }

    #[test]
    fn the_monotonic_clock_starts_near_zero_and_never_decreases() {
        let clock = monotonic_clock();
        let (a, b) = (clock(), clock());
        assert!((0.0..1.0).contains(&a) && b >= a);
    }
}

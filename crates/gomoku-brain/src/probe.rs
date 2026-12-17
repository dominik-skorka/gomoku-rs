//! Probing candidate moves for the opponent's forced win.
//!
//! Port of `gomoku_brain/probe.py` at Python `57bead3`, serial path only:
//! parallel probes (`threads > 1`) are not available (decision 2A in #27).
//!
//! Both brains end their forced-win defence the same way: candidate
//! replies, best first, are each checked with a threat search for the
//! opponent, and the first one after which the opponent has no forced win
//! in the searched threat space is played. That is a scoped negative, not
//! a proof of safety: a quiet reply outside the threat space can still
//! win. [`probe_in_order`] runs that loop.

use gomoku_core::{Move, SearchBoard, Stone};

use crate::pns::PnsStatus;
use crate::search_budget::{SearchBudget, SearchTimeout};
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

/// The outcome of [`probe_in_order`] (Python's `ProbeResult`).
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
    /// Candidates whose probe started.
    pub probed: usize,
    /// Without a candidate with no win in scope: the deadline had passed
    /// when the loop ended (it may have stopped the loop before a probe).
    pub timed_out: bool,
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
        result.probed += 1;
        let verdict = probe(state).unwrap_or(Verdict::Unproven);
        let undone = state.unmake();
        debug_assert_eq!(undone, Some((mv, stone)), "the candidate is taken back");
        match verdict {
            Verdict::Lost => {
                if !result.lost.contains(&mv) {
                    result.lost.push(mv);
                }
            }
            Verdict::NoWinInScope => {
                result.no_win_in_scope = Some(mv);
                return result;
            }
            Verdict::Unproven => {
                result.unproven = result.unproven.or(Some(mv));
            }
        }
    }
    result.timed_out = budget.expired();
    result
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gomoku_core::{Board, BoardView};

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
}

//! Decision paths: which stage of a brain chose a move.
//!
//! Port of Python's `MoveDiagnostics.decision_path` at `57bead3`, the tag
//! that `gomoku review` reads to find claimed wins (`vcf_win`, `pns_win`,
//! `vct_win`). The `alphabeta` and `threat` brains report one; the other
//! brains report none (`None`, Python's empty string).
//!
//! Python keeps one mutable slot per move, shared by nested searches (the
//! `threat` brain's fallback `alphabeta` writes into it), and writes it
//! two ways: `path = X` and `path = path or X`. The crate keeps that slot
//! as the crate-internal `PathSlot` and threads it through the stages that
//! write it, so an earlier value survives where Python keeps it.

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};

use gomoku_core::{Board, Move, Player, Stone};

use crate::error::BrainError;

/// The stage that chose a move, with Python's names ([`Self::as_str`]).
///
/// The file opening book's `instant_win` / `instant_block` override is not
/// ported yet (issue #34), so `instant_block` has no variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecisionPath {
    /// `alphabeta`: the built-in opening book.
    OpeningBook,
    /// `alphabeta`: a cell that makes five (root VCF pre-check).
    InstantWin,
    /// Our forced win by fours (`alphabeta` root pre-check, `threat`).
    VcfWin,
    /// `alphabeta`: a breaker of the opponent's VCF.
    VcfBreaker,
    /// `alphabeta`: no breaker; the opponent's winning cell or VCF start.
    VcfBlockNoBreaker,
    /// `alphabeta`: the breaker classification ran out of time without a
    /// confirmed breaker; the known threat is blocked.
    VcfPrecheck,
    /// Our win proved by proof-number search (`alphabeta` selective PNS,
    /// `threat`).
    PnsWin,
    /// `alphabeta`: the main search, or its emergency move.
    Alphabeta,
    /// `threat`: a cell that makes five.
    ImmediateWin,
    /// `threat`: the block of the opponent's five.
    BlockImmediateWin,
    /// `threat`: our forced win by fours and threes.
    VctWin,
    /// `threat`: the reply to the opponent's VCF.
    VcfAwareSearch,
    /// `threat`: the reply to the opponent's PNS or VCT win.
    VctAwareSearch,
    /// `threat`: the block of the opponent's fork cell.
    BlockFork,
    /// `threat`: the move's time ran out before the fallback.
    ThreatTimeout,
    /// `threat`: the fallback search ran out of time.
    ThreatFallbackTimeout,
    /// `threat`: the fallback after an interrupted tactical stage.
    ThreatReservedFallback,
}

impl DecisionPath {
    /// Every path, in declaration order.
    pub const ALL: [Self; 17] = [
        Self::OpeningBook,
        Self::InstantWin,
        Self::VcfWin,
        Self::VcfBreaker,
        Self::VcfBlockNoBreaker,
        Self::VcfPrecheck,
        Self::PnsWin,
        Self::Alphabeta,
        Self::ImmediateWin,
        Self::BlockImmediateWin,
        Self::VctWin,
        Self::VcfAwareSearch,
        Self::VctAwareSearch,
        Self::BlockFork,
        Self::ThreatTimeout,
        Self::ThreatFallbackTimeout,
        Self::ThreatReservedFallback,
    ];

    /// Python's name of the path.
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::DecisionPath;
    ///
    /// assert_eq!(DecisionPath::VcfWin.as_str(), "vcf_win");
    /// assert_eq!("block_fork".parse(), Ok(DecisionPath::BlockFork));
    /// ```
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpeningBook => "opening_book",
            Self::InstantWin => "instant_win",
            Self::VcfWin => "vcf_win",
            Self::VcfBreaker => "vcf_breaker",
            Self::VcfBlockNoBreaker => "vcf_block_no_breaker",
            Self::VcfPrecheck => "vcf_precheck",
            Self::PnsWin => "pns_win",
            Self::Alphabeta => "alphabeta",
            Self::ImmediateWin => "immediate_win",
            Self::BlockImmediateWin => "block_immediate_win",
            Self::VctWin => "vct_win",
            Self::VcfAwareSearch => "vcf_aware_search",
            Self::VctAwareSearch => "vct_aware_search",
            Self::BlockFork => "block_fork",
            Self::ThreatTimeout => "threat_timeout",
            Self::ThreatFallbackTimeout => "threat_fallback_timeout",
            Self::ThreatReservedFallback => "threat_reserved_fallback",
        }
    }
}

impl fmt::Display for DecisionPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A name that is not a [`DecisionPath`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown decision path: {0:?}")]
pub struct UnknownPath(pub String);

impl FromStr for DecisionPath {
    type Err = UnknownPath;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|path| path.as_str() == name)
            .ok_or_else(|| UnknownPath(name.to_owned()))
    }
}

/// A move with the stage that chose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    /// The move.
    pub mv: Move,
    /// The stage that chose it; `None` for brains without paths.
    pub path: Option<DecisionPath>,
}

/// A [`Player`] that also tells which stage chose its move (Python's
/// per-move `decision_path`).
///
/// The default [`decide`](Self::decide) reports no path, which is right
/// for every brain but `alphabeta` and `threat`.
pub trait Decide: Player {
    /// The move for `stone` on `board`, which is not full, and its path.
    fn decide(&mut self, board: &Board, stone: Stone) -> Choice {
        Choice {
            mv: self.get_move(board, stone),
            path: None,
        }
    }

    /// [`decide`](Self::decide), which another thread can stop by setting
    /// `cancel`: `None` once it is true, soon after it was set. While it
    /// stays false, the choice is that of `decide`.
    ///
    /// The default looks at `cancel` only when the move is found, which is
    /// right for a brain that takes no time (`random`). `alphabeta_basic`,
    /// kept to compare searches, does so too.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::atomic::AtomicBool;
    ///
    /// use gomoku_brain::resolve_brain;
    /// use gomoku_core::{Board, Stone};
    ///
    /// let mut brain = resolve_brain("negamax", &toml::Table::new(), None).unwrap();
    /// let board = Board::new(15).unwrap();
    /// let mut choose = |cancel| {
    ///     brain.decide_unless_cancelled(&board, Stone::Black, &AtomicBool::new(cancel))
    /// };
    /// assert!(choose(false).is_some());
    /// assert!(choose(true).is_none());
    /// ```
    fn decide_unless_cancelled(
        &mut self,
        board: &Board,
        stone: Stone,
        cancel: &AtomicBool,
    ) -> Option<Choice> {
        let choice = self.decide(board, stone);
        (!cancel.load(Ordering::Relaxed)).then_some(choice)
    }
}

/// The reply of [`Decide::decide_unless_cancelled`] after a search by `brain`
/// that ended with `result`. A cancelled search may end with any result.
///
/// # Panics
///
/// When the search failed although it was not cancelled: the brain was called
/// outside its contract.
pub(crate) fn unless_cancelled(
    brain: &str,
    cancel: &AtomicBool,
    result: Result<Choice, BrainError>,
) -> Option<Choice> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    match result {
        Ok(choice) => Some(choice),
        Err(err) => panic!("{brain} called outside its contract: {err}"),
    }
}

/// Python's per-move `decision_path` slot: one value per move, written by
/// every stage on the way, nested searches included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PathSlot(Option<DecisionPath>);

impl PathSlot {
    /// `decision_path = path`.
    pub(crate) fn set(&mut self, path: DecisionPath) {
        self.0 = Some(path);
    }

    /// `decision_path = decision_path or path`: an earlier value stays.
    pub(crate) fn set_if_empty(&mut self, path: DecisionPath) {
        self.0.get_or_insert(path);
    }

    /// The value now.
    pub(crate) fn get(self) -> Option<DecisionPath> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_round_trip_and_are_distinct() {
        let mut names: Vec<&str> = DecisionPath::ALL.iter().map(|p| p.as_str()).collect();
        for path in DecisionPath::ALL {
            assert_eq!(path.as_str().parse(), Ok(path));
            assert_eq!(path.to_string(), path.as_str());
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), DecisionPath::ALL.len());
        assert_eq!(
            "instant_block".parse::<DecisionPath>(),
            Err(UnknownPath("instant_block".to_owned()))
        );
    }

    #[test]
    fn set_replaces_and_set_if_empty_keeps_an_earlier_value() {
        let mut slot = PathSlot::default();
        assert_eq!(slot.get(), None);
        slot.set_if_empty(DecisionPath::Alphabeta);
        assert_eq!(slot.get(), Some(DecisionPath::Alphabeta));
        slot.set_if_empty(DecisionPath::VcfAwareSearch);
        assert_eq!(slot.get(), Some(DecisionPath::Alphabeta));
        slot.set(DecisionPath::ThreatReservedFallback);
        assert_eq!(slot.get(), Some(DecisionPath::ThreatReservedFallback));
    }
}

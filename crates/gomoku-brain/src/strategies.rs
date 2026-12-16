//! The strategy interfaces of the searches and their phase 1 implementations.
//!
//! [`Evaluator`] and [`MoveGenerator`] mirror the protocols of the same names
//! in Python's `gomoku/interfaces.py`: a search depends only on these traits
//! (ADR 0005). [`PatternEvaluator`] and [`RadiusGenerator`] are the phase 1
//! implementations. [`EvaluatorName`] and [`MoveGeneratorName`] are Python's
//! names for them (`pattern`, `pattern_open3`, `radius`), as written in
//! `gomoku.toml`, on the command line and in recordings; Python registers
//! them in `gomoku.strategies`, which is open to plug-ins, while here the
//! set of names is closed.

use std::fmt;
use std::str::FromStr;

use gomoku_core::{BoardView, Move, Stone};

use crate::candidates::{self, DEFAULT_RADIUS};
use crate::error::BrainError;
use crate::evaluate::{self, PatternWeights};

/// Static score of a position (Python's `Evaluator` protocol).
///
/// Contract, as in Python:
/// - higher is better for `stone`;
/// - the score stays inside the search's win and loss scores
///   (`±100_000`): `|score| <= 99_000`;
/// - a search calls it at every leaf, so it should be fast and must not
///   depend on earlier calls (stateless). Python also requires it to be
///   thread-safe for its multi-threaded probes; nothing is threaded in
///   phase 1, so no `Send + Sync` bound is required yet.
///
/// Scores are `i64` where Python returns integer-valued floats (ADR 0003).
/// The board is any [`BoardView`], as Python's protocol takes one: a
/// [`Board`](gomoku_core::Board) or a search board (ADR 0006).
pub trait Evaluator {
    /// Score of `board` from `stone`'s side.
    fn evaluate(&self, board: &dyn BoardView, stone: Stone) -> i64;
}

/// The candidate moves a search tries (Python's `MoveGenerator` protocol).
///
/// Contract, as in Python: called on a board that is not full, it returns
/// at least one empty cell. The order is the order of the search, which
/// keeps the first of equally scored moves, so it decides ties. The same
/// statelessness rule as [`Evaluator`] applies.
pub trait MoveGenerator {
    /// Candidate moves for `stone` on `board`, in search order.
    fn candidates(&self, board: &dyn BoardView, stone: Stone) -> Vec<Move>;
}

impl<T: Evaluator + ?Sized> Evaluator for &T {
    fn evaluate(&self, board: &dyn BoardView, stone: Stone) -> i64 {
        (**self).evaluate(board, stone)
    }
}

impl<T: Evaluator + ?Sized> Evaluator for Box<T> {
    fn evaluate(&self, board: &dyn BoardView, stone: Stone) -> i64 {
        (**self).evaluate(board, stone)
    }
}

impl<T: MoveGenerator + ?Sized> MoveGenerator for &T {
    fn candidates(&self, board: &dyn BoardView, stone: Stone) -> Vec<Move> {
        (**self).candidates(board, stone)
    }
}

impl<T: MoveGenerator + ?Sized> MoveGenerator for Box<T> {
    fn candidates(&self, board: &dyn BoardView, stone: Stone) -> Vec<Move> {
        (**self).candidates(board, stone)
    }
}

/// The pattern evaluation of [`evaluate::evaluate`] with fixed weights:
/// Python's `pattern` and `pattern_open3` evaluators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternEvaluator {
    weights: PatternWeights,
}

impl PatternEvaluator {
    /// An evaluator with `weights`.
    #[must_use]
    pub fn new(weights: PatternWeights) -> Self {
        Self { weights }
    }

    /// Python's `pattern`: the default weights.
    #[must_use]
    pub fn pattern() -> Self {
        Self::new(PatternWeights::default())
    }

    /// Python's `pattern_open3`: open-three bonus 3 000.
    #[must_use]
    pub fn pattern_open3() -> Self {
        Self::new(PatternWeights::open_three())
    }

    /// The weights in use.
    #[must_use]
    pub fn weights(&self) -> &PatternWeights {
        &self.weights
    }
}

impl Default for PatternEvaluator {
    fn default() -> Self {
        Self::pattern()
    }
}

impl Evaluator for PatternEvaluator {
    fn evaluate(&self, board: &dyn BoardView, stone: Stone) -> i64 {
        evaluate::evaluate(board, stone, &self.weights)
    }
}

/// Empty cells near stones: Python's `radius` move generator
/// ([`candidates::radius`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadiusGenerator {
    radius: usize,
}

impl RadiusGenerator {
    /// Empty cells within Chebyshev distance `radius` of a stone.
    #[must_use]
    pub fn new(radius: usize) -> Self {
        Self { radius }
    }

    /// The distance in use.
    #[must_use]
    pub fn radius(&self) -> usize {
        self.radius
    }
}

impl Default for RadiusGenerator {
    /// Python's registered `radius` generator: distance 2.
    fn default() -> Self {
        Self::new(DEFAULT_RADIUS)
    }
}

impl MoveGenerator for RadiusGenerator {
    /// `stone` is not used, as in Python.
    fn candidates(&self, board: &dyn BoardView, _stone: Stone) -> Vec<Move> {
        candidates::radius(board, self.radius)
    }
}

/// An evaluator by Python's registered name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EvaluatorName {
    /// `pattern`: [`PatternEvaluator::pattern`].
    #[default]
    Pattern,
    /// `pattern_open3`: [`PatternEvaluator::pattern_open3`].
    PatternOpen3,
}

impl EvaluatorName {
    /// Every name, in Python's registration order.
    pub const ALL: [Self; 2] = [Self::Pattern, Self::PatternOpen3];

    /// Python's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pattern => "pattern",
            Self::PatternOpen3 => "pattern_open3",
        }
    }

    /// The evaluator this name stands for.
    #[must_use]
    pub fn evaluator(self) -> PatternEvaluator {
        match self {
            Self::Pattern => PatternEvaluator::pattern(),
            Self::PatternOpen3 => PatternEvaluator::pattern_open3(),
        }
    }
}

impl FromStr for EvaluatorName {
    type Err = BrainError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|e| e.name() == name)
            .ok_or_else(|| BrainError::UnknownEvaluator {
                name: name.to_owned(),
                registered: Self::ALL.map(Self::name).join(", "),
            })
    }
}

impl fmt::Display for EvaluatorName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A move generator by Python's registered name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveGeneratorName {
    /// `radius`: [`RadiusGenerator::default`].
    #[default]
    Radius,
}

impl MoveGeneratorName {
    /// Every name, in Python's registration order.
    pub const ALL: [Self; 1] = [Self::Radius];

    /// Python's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Radius => "radius",
        }
    }

    /// The move generator this name stands for.
    #[must_use]
    pub fn generator(self) -> RadiusGenerator {
        match self {
            Self::Radius => RadiusGenerator::default(),
        }
    }
}

impl FromStr for MoveGeneratorName {
    type Err = BrainError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|g| g.name() == name)
            .ok_or_else(|| BrainError::UnknownMoveGenerator {
                name: name.to_owned(),
                registered: Self::ALL.map(Self::name).join(", "),
            })
    }
}

impl fmt::Display for MoveGeneratorName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for e in EvaluatorName::ALL {
            assert_eq!(e.name().parse::<EvaluatorName>(), Ok(e));
        }
        assert_eq!(
            "radius".parse::<MoveGeneratorName>(),
            Ok(MoveGeneratorName::Radius)
        );
    }

    #[test]
    fn unknown_names_list_registered_ones() {
        let err = "patern".parse::<EvaluatorName>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "unknown evaluator \"patern\"; registered: pattern, pattern_open3"
        );
        assert!(matches!(
            "spiral".parse::<MoveGeneratorName>(),
            Err(BrainError::UnknownMoveGenerator { .. })
        ));
    }

    #[test]
    fn names_select_the_phase_1_implementations() {
        assert_eq!(
            EvaluatorName::Pattern.evaluator().weights(),
            &PatternWeights::default()
        );
        assert_eq!(
            EvaluatorName::PatternOpen3.evaluator().weights(),
            &PatternWeights::open_three()
        );
        assert_eq!(MoveGeneratorName::Radius.generator().radius(), 2);
    }
}

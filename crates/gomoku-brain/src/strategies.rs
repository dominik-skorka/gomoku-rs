//! Evaluators and move generators by name.
//!
//! Python registers them in `gomoku.strategies` (open to plug-ins); phase 1
//! of the Rust port has a closed set (ADR 0003), with Python's names.

use std::fmt;
use std::str::FromStr;

use gomoku_core::{Board, Move, Stone};

use crate::candidates::{self, DEFAULT_RADIUS};
use crate::error::BrainError;
use crate::evaluate::{self, PatternWeights};

/// A static evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Evaluator {
    /// `"pattern"`: the built-in pattern weights.
    #[default]
    Pattern,
    /// `"pattern_open3"`: the pattern evaluation with open-three bonus 3 000.
    PatternOpen3,
}

impl Evaluator {
    /// Every evaluator, in registration order.
    pub const ALL: [Self; 2] = [Self::Pattern, Self::PatternOpen3];

    /// The registered name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pattern => "pattern",
            Self::PatternOpen3 => "pattern_open3",
        }
    }

    /// The weights this evaluator uses.
    #[must_use]
    pub fn weights(self) -> PatternWeights {
        match self {
            Self::Pattern => PatternWeights::default(),
            Self::PatternOpen3 => PatternWeights::open_three(),
        }
    }

    /// Evaluation of `board` from `stone`'s point of view.
    #[must_use]
    pub fn evaluate(self, board: &Board, stone: Stone) -> i64 {
        evaluate::evaluate(board, stone, &self.weights())
    }
}

impl FromStr for Evaluator {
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

impl fmt::Display for Evaluator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A candidate move generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveGenerator {
    /// `"radius"`: empty cells within distance 2 of a stone.
    #[default]
    Radius,
}

impl MoveGenerator {
    /// Every move generator, in registration order.
    pub const ALL: [Self; 1] = [Self::Radius];

    /// The registered name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Radius => "radius",
        }
    }

    /// Candidate moves on `board`; the side to move does not matter here.
    #[must_use]
    pub fn candidates(self, board: &Board) -> Vec<Move> {
        match self {
            Self::Radius => candidates::radius(board, DEFAULT_RADIUS),
        }
    }
}

impl FromStr for MoveGenerator {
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

impl fmt::Display for MoveGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for e in Evaluator::ALL {
            assert_eq!(e.name().parse::<Evaluator>(), Ok(e));
        }
        assert_eq!("radius".parse::<MoveGenerator>(), Ok(MoveGenerator::Radius));
    }

    #[test]
    fn unknown_names_list_registered_ones() {
        let err = "patern".parse::<Evaluator>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "unknown evaluator \"patern\"; registered: pattern, pattern_open3"
        );
        assert!(matches!(
            "spiral".parse::<MoveGenerator>(),
            Err(BrainError::UnknownMoveGenerator { .. })
        ));
    }
}

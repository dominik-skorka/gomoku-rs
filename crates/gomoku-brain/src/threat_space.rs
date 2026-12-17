//! Which threats the forced-win searches play and answer.
//!
//! Port of `gomoku_brain/threat_space.py` at Python `57bead3`. The VCF,
//! VCT and PNS searches of the `threat` phase take a [`ThreatSpace`]; the
//! `[brains.<alias>.threats.*]` settings tables are turned into one by the
//! `threat` brain.

/// The attacker's threats and the defender's replies a forced-win search
/// considers.
///
/// Fewer attack threats only make a search less complete (fewer wins
/// found, never false ones). Turning a defence off makes proofs unsound:
/// the search can prove wins that kind of reply refutes.
///
/// [`Default`] is Python's default space, the configuration measured as
/// strongest ([`DEFAULT_THREAT_SPACE`]).
///
/// # Examples
///
/// ```
/// use gomoku_brain::threat_space::{ThreatSpace, DEFAULT_THREAT_SPACE, RUNS_ONLY_THREAT_SPACE};
///
/// assert_eq!(ThreatSpace::default(), DEFAULT_THREAT_SPACE);
/// assert!(!RUNS_ONLY_THREAT_SPACE.split_fours);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)] // Eleven independent switches, as in Python.
pub struct ThreatSpace {
    /// Attack: fours (one cell then completes five). Off: VCF finds nothing
    /// and PNS / VCT attack with threes only.
    pub fours: bool,
    /// Attack: split fours (`XXX_X`, `XX_XX`) count as fours. Off: only
    /// unbroken runs.
    pub split_fours: bool,
    /// Attack: threes (one more stone makes a live four). Off: PNS / VCT
    /// only use fours.
    pub threes: bool,
    /// Attack: split threes (`_XX_X_`) count as threes, defended at the gap
    /// or either end. Widens the search a lot.
    pub split_threes: bool,
    /// Defence: block the attacker's four. Off: every four is treated as
    /// winning.
    pub block_fours: bool,
    /// Defence: block the attacker's three (its ends, or gap and ends).
    pub block_threes: bool,
    /// Defence: the defender's own fours as replies.
    pub counter_fours: bool,
    /// Defence: split fours count as the defender's counter-fours.
    pub split_counter_fours: bool,
    /// Defence: the defender's own threes as replies (PNS).
    pub counter_threes: bool,
    /// Defence: split threes count as counter-threes.
    pub split_counter_threes: bool,
    /// Defence: every cell that defuses an attacker's threat to make an
    /// unblockable four next move (PNS).
    pub unblockable_four_defences: bool,
}

/// The brain's default: every switch on except the split threes.
pub const DEFAULT_THREAT_SPACE: ThreatSpace = ThreatSpace {
    fours: true,
    split_fours: true,
    threes: true,
    split_threes: false,
    block_fours: true,
    block_threes: true,
    counter_fours: true,
    split_counter_fours: true,
    counter_threes: true,
    split_counter_threes: false,
    unblockable_four_defences: true,
};

/// Detection as it was before split fours were seen (unbroken runs only).
pub const RUNS_ONLY_THREAT_SPACE: ThreatSpace = ThreatSpace {
    split_fours: false,
    split_counter_fours: false,
    ..DEFAULT_THREAT_SPACE
};

impl Default for ThreatSpace {
    fn default() -> Self {
        DEFAULT_THREAT_SPACE
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn runs_only_differs_from_the_default_in_the_split_fours_only() {
        let expected = ThreatSpace {
            split_fours: false,
            split_counter_fours: false,
            ..ThreatSpace::default()
        };
        assert_eq!(RUNS_ONLY_THREAT_SPACE, expected);
        assert_ne!(RUNS_ONLY_THREAT_SPACE, DEFAULT_THREAT_SPACE);
    }

    #[test]
    fn equal_spaces_hash_equal() {
        let set: HashSet<ThreatSpace> = [DEFAULT_THREAT_SPACE, ThreatSpace::default()]
            .into_iter()
            .collect();
        assert_eq!(set.len(), 1);
    }
}

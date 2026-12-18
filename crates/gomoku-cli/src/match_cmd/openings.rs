//! Generated openings (Python's `generate_openings`).
//!
//! The draw differs from Python's on purpose (decision 2B in #43): cells
//! come from a partial Fisher-Yates shuffle on `SplitMix64` rather than
//! Python's Mersenne Twister `random.sample`, so one seed gives other
//! openings than in Python. The rules an opening must pass are Python's.

use std::collections::HashSet;

use gomoku_brain::SearchState;
use gomoku_brain::pns::{PnsLimits, PnsStatus, pns_threat_status};
use gomoku_brain::rng::SplitMix64;
use gomoku_brain::search_budget::{SearchBudget, monotonic_clock};
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_core::{Board, Move, Stone, check_winner};

/// PNS nodes per colour for the quiet filter (Python's `_opening_status`).
const QUIET_NODES: usize = 3_000;
/// Seconds per colour for the quiet filter.
const QUIET_TIME_S: f64 = 5.0;

/// How openings are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningRules {
    /// Board size.
    pub size: usize,
    /// Stones per opening, Black first.
    pub stones: usize,
    /// Cells are drawn from the `(2 * spread + 1)` square around the centre.
    pub spread: usize,
    /// Drop openings in which PNS proves a win for either colour.
    pub quiet: bool,
}

/// `count` distinct openings of `rules.stones` alternating moves.
///
/// # Errors
///
/// More stones than cells in the square, a square that does not fit the
/// board, or fewer than `count` acceptable openings within `count * 1000`
/// attempts (Python's messages for the first and the last).
pub fn generate_openings(
    count: usize,
    seed: u64,
    rules: OpeningRules,
) -> Result<Vec<Vec<Move>>, OpeningsError> {
    let side = 2 * rules.spread + 1;
    let centre = rules.size / 2;
    if rules.stones > side * side {
        return Err(OpeningsError::TooManyStones {
            stones: rules.stones,
            side,
        });
    }
    let low = centre
        .checked_sub(rules.spread)
        .filter(|low| low + side <= rules.size)
        .and_then(|low| u8::try_from(low + side).ok().map(|_| low))
        .ok_or(OpeningsError::AreaOffBoard {
            side,
            size: rules.size,
        })?;
    let mut cells: Vec<Move> = (low..low + side)
        .flat_map(|r| (low..low + side).map(move |c| (r, c)))
        .map(|(r, c)| Move::new(cell(r), cell(c)))
        .collect();

    let mut rng = SplitMix64::new(seed);
    let mut openings: Vec<Vec<Move>> = Vec::with_capacity(count);
    let mut drawn: HashSet<Vec<Move>> = HashSet::new();
    let mut attempts = 0_usize;
    while openings.len() < count {
        attempts += 1;
        if attempts > count.saturating_mul(1000) {
            return Err(OpeningsError::TooFew(count));
        }
        let opening = sample(&mut rng, &mut cells, rules.stones);
        if drawn.contains(&opening)
            || has_winner(&opening, rules.size)
            || (rules.quiet && is_tactical(&opening, rules.size))
        {
            continue;
        }
        drawn.insert(opening.clone());
        openings.push(opening);
    }
    Ok(openings)
}

/// Why the openings could not be generated (Python's messages for the
/// first and the last).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpeningsError {
    /// More stones than cells in the opening area.
    #[error("Cannot place {stones} stones in a {side}x{side} area")]
    TooManyStones {
        /// Stones per opening.
        stones: usize,
        /// The side of the square area.
        side: usize,
    },
    /// The area does not fit the board.
    #[error(
        "A {side}x{side} opening area does not fit a {size}x{size} board; lower --opening-spread"
    )]
    AreaOffBoard {
        /// The side of the square area.
        side: usize,
        /// The board size.
        size: usize,
    },
    /// Not enough acceptable openings within `count * 1000` attempts.
    #[error("Could not generate {0} distinct openings; raise --opening-spread")]
    TooFew(usize),
}

/// A coordinate already checked to fit in `u8`.
fn cell(index: usize) -> u8 {
    u8::try_from(index).expect("the opening area was checked to fit in u8")
}

/// `k` distinct cells in draw order: the first `k` steps of a
/// Fisher-Yates shuffle of `cells` (which it reorders).
fn sample(rng: &mut SplitMix64, cells: &mut [Move], k: usize) -> Vec<Move> {
    for i in 0..k {
        let j = i + rng.below(cells.len() - i);
        cells.swap(i, j);
    }
    cells[..k].to_vec()
}

/// The board after `moves`, Black first; `None` if a move is illegal.
fn board_after(moves: &[Move], size: usize) -> Option<(Board, Stone)> {
    let mut board = Board::new(size).ok()?;
    let mut stone = Stone::Black;
    for &mv in moves {
        board = board.place_stone(mv, stone).ok()?;
        stone = stone.opponent()?;
    }
    Some((board, stone))
}

/// Whether some prefix of `moves` already has five in a row.
fn has_winner(moves: &[Move], size: usize) -> bool {
    (1..=moves.len()).any(|n| {
        board_after(&moves[..n], size)
            .is_some_and(|(board, _)| check_winner(&board, moves[n - 1], 5).is_some())
    })
}

/// Whether PNS proves a win for either colour (Python's `_is_tactical`):
/// only a proof excludes an opening, an unresolved search does not.
fn is_tactical(moves: &[Move], size: usize) -> bool {
    let Some((board, _)) = board_after(moves, size) else {
        return false;
    };
    let limits = PnsLimits {
        max_nodes: QUIET_NODES,
        max_time_s: QUIET_TIME_S,
        ..PnsLimits::default()
    };
    let space = ThreatSpace::default();
    let clock = monotonic_clock();
    [Stone::Black, Stone::White].into_iter().any(|stone| {
        let mut state = SearchState::from_board(&board, stone);
        let budget = SearchBudget::start(0.0, &clock);
        matches!(
            pns_threat_status(&mut state, stone, &limits, &space, budget),
            PnsStatus::Proved(_)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: OpeningRules = OpeningRules {
        size: 15,
        stones: 7,
        spread: 3,
        quiet: true,
    };

    #[test]
    fn openings_are_deterministic_distinct_and_inside_the_square() {
        let openings = generate_openings(30, 1, DEFAULT).unwrap();
        assert_eq!(openings, generate_openings(30, 1, DEFAULT).unwrap());
        assert_ne!(openings, generate_openings(30, 2, DEFAULT).unwrap());
        assert_eq!(openings.len(), 30);
        let distinct: HashSet<&Vec<Move>> = openings.iter().collect();
        assert_eq!(distinct.len(), 30);
        for opening in &openings {
            assert_eq!(opening.len(), 7);
            let cells: HashSet<&Move> = opening.iter().collect();
            assert_eq!(cells.len(), 7, "distinct cells");
            assert!(
                opening
                    .iter()
                    .all(|m| (4..=10).contains(&m.row) && (4..=10).contains(&m.col))
            );
        }
    }

    /// Five in a row along a line, checked without the engine's rules.
    fn has_five(moves: &[Move]) -> bool {
        moves.iter().enumerate().any(|(i, start)| {
            let own: HashSet<(i32, i32)> = moves
                .iter()
                .skip(i % 2)
                .step_by(2)
                .map(|m| (i32::from(m.row), i32::from(m.col)))
                .collect();
            let (r, c) = (i32::from(start.row), i32::from(start.col));
            [(0, 1), (1, 0), (1, 1), (1, -1)]
                .iter()
                .any(|&(dr, dc)| (0..5).all(|k| own.contains(&(r + k * dr, c + k * dc))))
        })
    }

    #[test]
    fn openings_have_no_five_even_when_crowded() {
        // Twelve stones in a 5x5 square often make a five; none survives.
        let crowded = OpeningRules {
            stones: 12,
            spread: 2,
            quiet: false,
            ..DEFAULT
        };
        for opening in generate_openings(50, 7, crowded).unwrap() {
            assert!(!has_five(&opening), "{opening:?}");
        }
    }

    #[test]
    fn quiet_openings_have_no_proved_win_without_a_time_limit() {
        let openings = generate_openings(12, 3, DEFAULT).unwrap();
        let limits = PnsLimits {
            max_nodes: QUIET_NODES,
            ..PnsLimits::default()
        };
        for opening in &openings {
            let (board, _) = board_after(opening, 15).unwrap();
            for stone in [Stone::Black, Stone::White] {
                let mut state = SearchState::from_board(&board, stone);
                let status = pns_threat_status(
                    &mut state,
                    stone,
                    &limits,
                    &ThreatSpace::default(),
                    SearchBudget::UNLIMITED,
                );
                assert!(!matches!(status, PnsStatus::Proved(_)), "{opening:?}");
            }
        }
        // And the filter does drop some openings.
        let any = OpeningRules {
            quiet: false,
            ..DEFAULT
        };
        assert_ne!(generate_openings(12, 3, any).unwrap(), openings);
    }

    #[test]
    fn errors_use_python_messages() {
        let too_many = OpeningRules {
            stones: 10,
            spread: 1,
            ..DEFAULT
        };
        assert_eq!(
            generate_openings(1, 1, too_many).unwrap_err().to_string(),
            "Cannot place 10 stones in a 3x3 area"
        );
        let empty = OpeningRules {
            stones: 0,
            ..DEFAULT
        };
        assert_eq!(generate_openings(1, 1, empty).unwrap(), vec![Vec::new()]);
        assert_eq!(
            generate_openings(2, 1, empty).unwrap_err().to_string(),
            "Could not generate 2 distinct openings; raise --opening-spread"
        );
        let off_board = OpeningRules {
            size: 5,
            spread: 3,
            ..DEFAULT
        };
        assert!(
            generate_openings(1, 1, off_board)
                .unwrap_err()
                .to_string()
                .contains("does not fit")
        );
    }
}

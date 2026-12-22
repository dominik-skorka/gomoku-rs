//! The proof-number search keeps the result of a solved leaf that a stale
//! path selects again (#66, Python issue gomoku#221). The expected values
//! come from the game itself: Black has a reply that refutes each "win".

use gomoku_brain::SearchState;
use gomoku_brain::pns::{PnsLimits, PnsStatus, pns_threat_status};
use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_core::{Board, Move, Stone, check_winner};

const PREFIX: &str = "H6 K9 K6 H7 E8 H10 I9 J10 L8 I10 K10 H11 H9 J9 G12 I11 I6";

/// Two orders of the same four moves.
const TAILS: [&str; 2] = ["H12 G13 G10 F10", "G10 F10 H12 G13"];

/// The board after the first `plies` of `cells` (column letter, row
/// number), Black first; every earlier position is without a five.
fn replay(cells: &str, plies: usize) -> (Board, Option<Stone>) {
    let mut board = Board::new(15).expect("a valid size");
    let mut stone = Stone::Black;
    let mut winner = None;
    for cell in cells.split_whitespace().take(plies) {
        assert_eq!(winner, None, "the game ended before {cell}");
        let (col, row) = cell.split_at(1);
        let mv = Move::new(
            row.parse::<u8>().expect("a row number") - 1,
            col.as_bytes()[0] - b'A',
        );
        board = board.place_stone(mv, stone).expect("a free cell");
        winner = check_winner(&board, mv, 5).map(|_| stone);
        stone = stone.opponent().expect("a side to move");
    }
    (board, winner)
}

fn white_status(cells: &str, plies: usize, max_nodes: usize) -> PnsStatus {
    let (board, winner) = replay(cells, plies);
    assert_eq!(winner, None);
    let mut state = SearchState::from_board(&board, Stone::White);
    let limits = PnsLimits {
        max_nodes,
        ..PnsLimits::default()
    };
    pns_threat_status(
        &mut state,
        Stone::White,
        &limits,
        &ThreatSpace::default(),
        SearchBudget::UNLIMITED,
    )
}

/// Before the fix White "won" with G10 and H12.
#[test]
fn white_has_no_forced_win_before_the_exchange() {
    for tail in TAILS {
        let cells = format!("{PREFIX} {tail}");
        // 120,000 was the limit of the repository's gomoku.toml when the
        // bug was found, 480,000 is the limit since #69.
        for max_nodes in [120_000, 200_000, 480_000] {
            assert_eq!(
                white_status(&cells, 19, max_nodes),
                PnsStatus::Disproved,
                "{tail}, {max_nodes} nodes"
            );
        }
    }
}

/// The only reply to the claimed first move already refuted it.
#[test]
fn white_has_no_forced_win_after_the_only_reply() {
    for tail in TAILS {
        let cells = format!("{PREFIX} {tail}");
        assert_eq!(white_status(&cells, 21, 200_000), PnsStatus::Disproved);
    }
}

/// The line the wrong proof counted as won: Black makes five.
#[test]
fn black_wins_the_line_of_the_wrong_proof() {
    for tail in TAILS {
        let cells = format!("{PREFIX} {tail} L7 K8 H13 H14 J11 J6 G6 L6");
        assert_eq!(replay(&cells, usize::MAX).1, Some(Stone::Black));
    }
}

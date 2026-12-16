//! Win detection and game status.
//!
//! Port of `gomoku/rules.py` (freestyle: a line of `win_length` or more wins).

use crate::board::Board;
use crate::models::{GameResult, Move, Stone};

/// The four line directions `(row step, column step)`, in Python's order:
/// horizontal, vertical, diagonal down, diagonal up. The rules check them in
/// this order, and the first direction with a long enough line decides
/// `winning_moves`; the brains scan lines in the same order.
pub const DIRECTIONS: [(isize, isize); 4] = [(0, 1), (1, 0), (1, 1), (1, -1)];

/// The result if `last_move` completed a line of `win_length` or more.
///
/// `winning_moves` holds the whole line through `last_move` (an overline
/// included) sorted by (row, col). Returns `None` when `last_move` is off
/// the board or empty.
#[must_use]
pub fn check_winner(board: &Board, last_move: Move, win_length: usize) -> Option<GameResult> {
    let stone = board.at(last_move).filter(|&s| s != Stone::Empty)?;
    let (row, col) = (usize::from(last_move.row), usize::from(last_move.col));

    for (dr, dc) in DIRECTIONS {
        let mut line = vec![last_move];
        for sign in [1, -1] {
            let (mut r, mut c) = (row, col);
            while let (Some(nr), Some(nc)) = (
                r.checked_add_signed(dr * sign),
                c.checked_add_signed(dc * sign),
            ) {
                if board.get(nr, nc) != Some(stone) {
                    break;
                }
                line.push(board_move(nr, nc));
                (r, c) = (nr, nc);
            }
        }
        if line.len() >= win_length {
            line.sort_unstable();
            return Some(GameResult {
                winner: Some(stone),
                winning_moves: Some(line),
            });
        }
    }
    None
}

fn board_move(row: usize, col: usize) -> Move {
    let to_u8 = |v: usize| u8::try_from(v).expect("cells read from the board are below 25");
    Move::new(to_u8(row), to_u8(col))
}

/// The result if the game is over after `last_move`: a win, or a draw on a
/// full board; `None` while the game goes on.
#[must_use]
pub fn game_status(board: &Board, last_move: Move, win_length: usize) -> Option<GameResult> {
    check_winner(board, last_move, win_length).or_else(|| board.is_full().then(GameResult::default))
}

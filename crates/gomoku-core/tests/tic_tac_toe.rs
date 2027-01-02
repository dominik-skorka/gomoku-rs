//! Three in a row on a 3x3 board, which Python does not have.

use gomoku_core::{Board, GameConfig, GameResult, Move, Stone, game_status};

/// The result after `cells`, played in turn from Black; the game must not end
/// before the last one.
fn played(cells: &[(u8, u8)]) -> Option<GameResult> {
    let config = GameConfig::new(3, 3).unwrap();
    let mut board = Board::new(config.board_size()).unwrap();
    let mut stone = Stone::Black;
    let mut result = None;
    for &(row, col) in cells {
        assert_eq!(result, None, "{cells:?} goes on after the end");
        let mv = Move::new(row, col);
        board = board.place_stone(mv, stone).unwrap();
        result = game_status(&board, mv, config.win_length());
        stone = stone.opponent().unwrap();
    }
    result
}

#[test]
fn each_of_the_8_lines_wins() {
    let lines = [
        [(0, 0), (0, 1), (0, 2)],
        [(1, 0), (1, 1), (1, 2)],
        [(2, 0), (2, 1), (2, 2)],
        [(0, 0), (1, 0), (2, 0)],
        [(0, 1), (1, 1), (2, 1)],
        [(0, 2), (1, 2), (2, 2)],
        [(0, 0), (1, 1), (2, 2)],
        [(0, 2), (1, 1), (2, 0)],
    ];
    for line in lines {
        let cells = (0..3).flat_map(|row| (0..3).map(move |col| (row, col)));
        let others: Vec<_> = cells.filter(|cell| !line.contains(cell)).collect();
        let result = played(&[line[0], others[0], line[1], others[1], line[2]]).unwrap();
        assert_eq!(result.winner, Some(Stone::Black), "{line:?}");
        let mut won: Vec<_> = result.winning_moves.unwrap();
        won.sort_unstable_by_key(|mv| (mv.row, mv.col));
        let mut line = line.map(|(row, col)| Move::new(row, col));
        line.sort_unstable_by_key(|mv| (mv.row, mv.col));
        assert_eq!(won, line);
    }
}

#[test]
fn a_full_board_without_a_line_is_a_draw() {
    let cells = [
        (0, 0),
        (1, 1),
        (0, 1),
        (0, 2),
        (2, 0),
        (1, 0),
        (1, 2),
        (2, 1),
        (2, 2),
    ];
    assert_eq!(played(&cells), Some(GameResult::default()));
}

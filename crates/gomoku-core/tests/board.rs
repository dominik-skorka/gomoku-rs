//! The queries of [`Board`] and of a [`BoardView`] on a small position.

use gomoku_core::{Board, BoardView, Move, Stone, check_winner};

const SIZE: usize = 5;
const STONES: [(u8, u8, Stone); 3] = [
    (0, 3, Stone::Black),
    (2, 1, Stone::White),
    (4, 4, Stone::Black),
];

fn board() -> Board {
    let empty = Board::new(SIZE).unwrap();
    STONES.iter().fold(empty, |board, &(row, col, stone)| {
        board.place_stone(Move::new(row, col), stone).unwrap()
    })
}

fn stone_at(row: usize, col: usize) -> Stone {
    STONES
        .iter()
        .find(|&&(r, c, _)| (usize::from(r), usize::from(c)) == (row, col))
        .map_or(Stone::Empty, |&(_, _, stone)| stone)
}

/// Every cell of the board, row by row.
fn every_cell() -> impl Iterator<Item = Move> {
    (0..5).flat_map(|row| (0..5).map(move |col| Move::new(row, col)))
}

fn stones() -> Vec<Move> {
    STONES.map(|(row, col, _)| Move::new(row, col)).to_vec()
}

/// Cells next to the board: `row * size + col` of the first is a real cell.
const OFF_THE_BOARD: [(usize, usize); 4] = [(0, SIZE), (SIZE, 0), (SIZE, SIZE), (1, 7)];

#[test]
fn a_board_answers_for_every_cell() {
    let board = board();
    assert_eq!((board.size(), board.stone_count()), (SIZE, 3));
    for mv in every_cell() {
        let (row, col) = (usize::from(mv.row), usize::from(mv.col));
        assert_eq!(board.get(row, col), Some(stone_at(row, col)), "{mv:?}");
        assert_eq!(board.is_valid_move(mv), !stones().contains(&mv), "{mv:?}");
    }
    for (row, col) in OFF_THE_BOARD {
        assert_eq!(board.get(row, col), None, "({row}, {col})");
    }
    assert!(!board.is_valid_move(Move::new(0, 5)));
}

#[test]
fn a_board_lists_its_cells_row_by_row() {
    let board = board();
    assert_eq!(board.occupied(), stones());
    let empty: Vec<Move> = every_cell().filter(|mv| !stones().contains(mv)).collect();
    assert_eq!(board.valid_moves(), empty);
}

#[test]
fn the_view_of_a_board_answers_like_the_board() {
    let board = board();
    let view: &dyn BoardView = &board;
    assert_eq!((view.size(), view.stone_count()), (SIZE, 3));
    assert_eq!(view.cells().len(), SIZE * SIZE);
    assert_eq!(view.occupied(), stones());
    for mv in every_cell() {
        let (row, col) = (usize::from(mv.row), usize::from(mv.col));
        assert_eq!(view.get(row, col), Some(stone_at(row, col)), "{mv:?}");
        assert_eq!(view.at(mv), board.at(mv), "{mv:?}");
        assert_eq!(view.is_valid_move(mv), board.is_valid_move(mv), "{mv:?}");
    }
    for (row, col) in OFF_THE_BOARD {
        assert_eq!(view.get(row, col), None, "({row}, {col})");
    }
}

#[test]
fn only_a_board_without_empty_cells_is_full() {
    let full = every_cell().fold(Board::new(SIZE).unwrap(), |board, mv| {
        assert!(!board.is_full() && !BoardView::is_full(&board));
        board.place_stone(mv, Stone::Black).unwrap()
    });
    assert!(full.is_full() && BoardView::is_full(&full));
}

#[test]
fn a_line_is_found_from_any_of_its_stones() {
    // One line in each direction, away from the other lines and the centre.
    let lines = [
        [(1, 0), (1, 1), (1, 2)],
        [(1, 0), (2, 0), (3, 0)],
        [(2, 1), (3, 2), (4, 3)],
        [(1, 4), (2, 3), (3, 2)],
    ];
    for line in lines {
        let line = line.map(|(row, col)| Move::new(row, col));
        let board = line.iter().fold(Board::new(SIZE).unwrap(), |board, &mv| {
            board.place_stone(mv, Stone::White).unwrap()
        });
        for mv in line {
            let result = check_winner(&board, mv, 3).expect("three in a line");
            assert_eq!(result.winner, Some(Stone::White));
            assert_eq!(result.winning_moves.as_deref(), Some(&line[..]));
            assert_eq!(check_winner(&board, mv, 4), None);
        }
    }
}

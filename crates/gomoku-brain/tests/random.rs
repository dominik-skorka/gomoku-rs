//! The `random` brain: radius candidates only, repeatable with a seed.

use gomoku_brain::RandomBrain;
use gomoku_brain::candidates::{DEFAULT_RADIUS, radius};
use gomoku_core::{Board, Game, GameConfig, Move, Stone};

#[test]
fn empty_board_gives_the_centre() {
    let board = Board::new(9).unwrap();
    assert_eq!(
        RandomBrain::with_seed(1).choose(&board, Stone::Black),
        Ok(Move::new(4, 4))
    );
}

#[test]
fn moves_are_radius_candidates() {
    let mut brain = RandomBrain::with_seed(42);
    let mut board = Board::new(15).unwrap();
    let mut stone = Stone::Black;
    for _ in 0..60 {
        let mv = brain.choose(&board, stone).unwrap();
        assert!(radius(&board, DEFAULT_RADIUS).contains(&mv), "{mv:?}");
        board = board.place_stone(mv, stone).unwrap();
        stone = stone.opponent().unwrap();
    }
}

fn seeded_game(seed: u64) -> Vec<(Stone, Move)> {
    let mut black = RandomBrain::with_seed(seed);
    let mut white = RandomBrain::with_seed(seed + 1);
    let mut game = Game::new(
        GameConfig::new(9, 5).unwrap(),
        &mut black,
        &mut white,
        Vec::new(),
    );
    game.play().unwrap();
    game.history().to_vec()
}

#[test]
fn same_seed_same_game() {
    assert_eq!(seeded_game(7), seeded_game(7));
    assert_ne!(seeded_game(7), seeded_game(8));
}

#[test]
fn full_board_or_empty_side_is_an_error() {
    let mut board = Board::new(5).unwrap();
    let mut stone = Stone::Black;
    // A full 5x5 board without five in a row is not needed: the brain only checks fullness.
    for row in 0..5u8 {
        for col in 0..5u8 {
            board = board.place_stone(Move::new(row, col), stone).unwrap();
            stone = stone.opponent().unwrap();
        }
    }
    assert!(
        RandomBrain::with_seed(1)
            .choose(&board, Stone::Black)
            .is_err()
    );
    let empty = Board::new(5).unwrap();
    assert!(
        RandomBrain::with_seed(1)
            .choose(&empty, Stone::Empty)
            .is_err()
    );
}

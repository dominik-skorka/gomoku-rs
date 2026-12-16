//! `SearchState` on the parity positions: the incremental hash equals the
//! hash computed from scratch, make/unmake restore every position, and the
//! strategies read a search state exactly like the equal `Board`.

mod common;

use gomoku_brain::rng::SplitMix64;
use gomoku_brain::zobrist::hash_board;
use gomoku_brain::{EvaluatorName, MoveGeneratorName, SearchState};
use gomoku_core::{Board, BoardView, SearchBoard, Stone};

fn other(stone: Stone) -> Stone {
    stone.opponent().expect("a player")
}

#[test]
fn replaying_a_position_matches_the_board_and_its_hash() {
    let positions = common::positions();
    assert!(positions.len() > 100);
    for (id, pos) in &positions {
        // Make every stone from an empty board, Black first as in the fixture.
        let empty = Board::new(pos.board.size()).unwrap();
        let mut state = SearchState::from_board(&empty, Stone::Black);
        let root = state.clone();
        let stones = pos.board.occupied();
        let blacks: Vec<_> = stones
            .iter()
            .filter(|&&m| pos.board.at(m) == Some(Stone::Black))
            .collect();
        let whites: Vec<_> = stones
            .iter()
            .filter(|&&m| pos.board.at(m) == Some(Stone::White))
            .collect();
        for i in 0..blacks.len().max(whites.len()) {
            if let Some(&&m) = blacks.get(i) {
                state.make(m, Stone::Black).unwrap();
            }
            if let Some(&&m) = whites.get(i) {
                state.make(m, Stone::White).unwrap();
            }
        }
        assert_eq!(state.cells(), pos.board.cells(), "{id}");
        assert_eq!(state.stone_count(), pos.board.stone_count(), "{id}");
        // An even number of moves leaves Black to move, an odd one White.
        let side = if state.ply().is_multiple_of(2) {
            Stone::Black
        } else {
            Stone::White
        };
        assert_eq!(state.zobrist(), hash_board(&pos.board, side), "{id}");
        // The strategies read the state reached by `make` like the board.
        let evaluator = EvaluatorName::Pattern.evaluator();
        assert_eq!(
            gomoku_brain::Evaluator::evaluate(&evaluator, &state, pos.to_move),
            gomoku_brain::Evaluator::evaluate(&evaluator, &pos.board, pos.to_move),
            "{id}"
        );
        if !pos.board.is_full() {
            let generator = MoveGeneratorName::default().generator();
            assert_eq!(
                gomoku_brain::MoveGenerator::candidates(&generator, &state, pos.to_move),
                gomoku_brain::MoveGenerator::candidates(&generator, &pos.board, pos.to_move),
                "{id}"
            );
        }

        while state.unmake().is_some() {}
        assert_eq!(state, root, "{id}");
    }
}

#[test]
fn strategies_read_a_search_state_like_a_board() {
    for (id, pos) in &common::positions() {
        let state = SearchState::from_board(&pos.board, pos.to_move);
        for name in EvaluatorName::ALL {
            let evaluator = name.evaluator();
            for stone in [Stone::Black, Stone::White] {
                assert_eq!(
                    gomoku_brain::Evaluator::evaluate(&evaluator, &state, stone),
                    gomoku_brain::Evaluator::evaluate(&evaluator, &pos.board, stone),
                    "{id} {name} {stone:?}"
                );
            }
        }
        if !pos.board.is_full() {
            let generator = MoveGeneratorName::default().generator();
            assert_eq!(
                gomoku_brain::MoveGenerator::candidates(&generator, &state, pos.to_move),
                gomoku_brain::MoveGenerator::candidates(&generator, &pos.board, pos.to_move),
                "{id}"
            );
        }
    }
}

#[test]
fn random_walks_keep_the_hash_consistent() {
    let mut rng = SplitMix64::new(15);
    for size in [5, 9, 15, 25] {
        let board = Board::new(size).unwrap();
        let mut state = SearchState::from_board(&board, Stone::Black);
        let mut side = Stone::Black;
        for _ in 0..400 {
            // Mostly make, sometimes unmake, until the board fills up.
            if state.ply() > 0 && rng.below(4) == 0 {
                let (_, stone) = state.unmake().unwrap();
                side = stone;
            } else if !state.is_full() {
                let free: Vec<_> = (0..size * size)
                    .filter(|&i| state.cells()[i] == Stone::Empty)
                    .collect();
                let i = free[rng.below(free.len())];
                let mv = gomoku_core::Move::new(
                    u8::try_from(i / size).unwrap(),
                    u8::try_from(i % size).unwrap(),
                );
                state.make(mv, side).unwrap();
                side = other(side);
            }
            let board = state.to_board();
            assert_eq!(state.zobrist(), hash_board(&board, side), "size {size}");
            assert_eq!(state.stone_count(), board.stone_count());
        }
    }
}

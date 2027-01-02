//! The `tictactoe` brain over every position of the game. The lines and the
//! results are found here by the rules of `gomoku-core`, not by the brain.

use std::collections::HashSet;

use gomoku_brain::{
    BrainError, BrainSpec, TicTacToeBrain, TicTacToeSettings, TicTacToeStrength, resolve_spec,
};
use gomoku_core::{Board, Move, Stone, game_status};

fn cells() -> impl Iterator<Item = Move> {
    (0..9).map(|cell| Move::new(cell / 3, cell % 3))
}

fn free(board: &Board) -> impl Iterator<Item = Move> {
    cells().filter(|&mv| board.at(mv) == Some(Stone::Empty))
}

fn wins(board: &Board, mv: Move, stone: Stone) -> bool {
    let after = board.place_stone(mv, stone).unwrap();
    game_status(&after, mv, 3).is_some_and(|result| result.winner.is_some())
}

fn key(board: &Board) -> Vec<Option<Stone>> {
    cells().map(|mv| board.at(mv)).collect()
}

fn brain(strength: TicTacToeStrength, seed: u64) -> TicTacToeBrain {
    TicTacToeBrain::with_seed(TicTacToeSettings { strength }, seed)
}

/// Every position that a game can reach and that is not over, with the side to
/// move.
fn positions() -> Vec<(Board, Stone)> {
    fn visit(
        board: &Board,
        stone: Stone,
        seen: &mut HashSet<Vec<Option<Stone>>>,
        found: &mut Vec<(Board, Stone)>,
    ) {
        if board.is_full() || !seen.insert(key(board)) {
            return;
        }
        found.push((board.clone(), stone));
        for mv in free(board).filter(|&mv| !wins(board, mv, stone)) {
            let after = board.place_stone(mv, stone).unwrap();
            visit(&after, stone.opponent().unwrap(), seen, found);
        }
    }
    let mut found = Vec::new();
    visit(
        &Board::new(3).unwrap(),
        Stone::Black,
        &mut HashSet::new(),
        &mut found,
    );
    found
}

#[test]
fn every_level_plays_a_free_cell_in_every_position() {
    let positions = positions();
    // 5,478 positions, of which 958 are over.
    assert_eq!(positions.len(), 4520);
    for level in [
        TicTacToeStrength::Easy,
        TicTacToeStrength::Medium,
        TicTacToeStrength::Hard,
    ] {
        let mut brain = brain(level, 1);
        for (board, stone) in &positions {
            let mv = brain.choose(board, *stone).unwrap();
            assert_eq!(board.at(mv), Some(Stone::Empty), "{level:?} {board:?}");
        }
    }
}

#[test]
fn medium_and_hard_win_at_once_or_else_block() {
    for level in [TicTacToeStrength::Medium, TicTacToeStrength::Hard] {
        let mut brain = brain(level, 2);
        for (board, stone) in positions() {
            let mv = brain.choose(&board, stone).unwrap();
            let opponent = stone.opponent().unwrap();
            if free(&board).any(|mv| wins(&board, mv, stone)) {
                assert!(wins(&board, mv, stone), "{level:?} {stone:?} {board:?}");
            } else if free(&board).any(|mv| wins(&board, mv, opponent)) {
                assert!(wins(&board, mv, opponent), "{level:?} {stone:?} {board:?}");
            }
        }
    }
}

/// Plays `brain` as `side` against every reply, and with several of its own
/// choices; counts the games it wins.
fn never_loses(brain: &mut TicTacToeBrain, board: &Board, to_move: Stone, side: Stone) -> usize {
    if board.is_full() {
        return 0;
    }
    let moves: HashSet<(u8, u8)> = if to_move == side {
        (0..8)
            .map(|_| brain.choose(board, side).unwrap())
            .map(|mv| (mv.row, mv.col))
            .collect()
    } else {
        free(board).map(|mv| (mv.row, mv.col)).collect()
    };
    let mut won = 0;
    for (row, col) in moves {
        let mv = Move::new(row, col);
        if wins(board, mv, to_move) {
            assert_eq!(to_move, side, "hard lost: {board:?}");
            won += 1;
            continue;
        }
        let after = board.place_stone(mv, to_move).unwrap();
        won += never_loses(brain, &after, to_move.opponent().unwrap(), side);
    }
    won
}

#[test]
fn hard_never_loses_to_any_reply() {
    for side in [Stone::Black, Stone::White] {
        let mut brain = brain(TicTacToeStrength::Hard, 3);
        let won = never_loses(&mut brain, &Board::new(3).unwrap(), Stone::Black, side);
        assert!(won > 0, "{side:?} should win against bad replies");
    }
}

#[test]
fn easy_plays_every_cell_and_a_seed_repeats_its_choices() {
    let empty = Board::new(3).unwrap();
    let choices = |seed: u64| -> Vec<(u8, u8)> {
        let mut brain = brain(TicTacToeStrength::Easy, seed);
        (0..200)
            .map(|_| brain.choose(&empty, Stone::Black).unwrap())
            .map(|mv| (mv.row, mv.col))
            .collect()
    };
    assert_eq!(choices(5), choices(5));
    assert_ne!(choices(5), choices(6));
    assert_eq!(choices(5).iter().collect::<HashSet<_>>().len(), 9);
}

/// Also where a win or a block is at hand, which the better levels take.
#[test]
fn easy_plays_any_free_cell_with_a_win_at_hand() {
    let board = [0, 1].iter().fold(Board::new(3).unwrap(), |board, &col| {
        board.place_stone(Move::new(0, col), Stone::Black).unwrap()
    });
    let mut brain = brain(TicTacToeStrength::Easy, 7);
    let chosen: HashSet<_> = (0..200)
        .map(|_| brain.choose(&board, Stone::Black).unwrap())
        .map(|mv| (mv.row, mv.col))
        .collect();
    assert_eq!(chosen.len(), 7);
}

#[test]
fn the_seed_of_the_spec_reaches_the_brain() {
    let brains = "[x]\ntype = \"tictactoe\"\nstrength = \"easy\"\n"
        .parse()
        .unwrap();
    let spec = resolve_spec("x", &brains).unwrap();
    let easy = TicTacToeSettings {
        strength: TicTacToeStrength::Easy,
    };
    assert_eq!(spec, BrainSpec::TicTacToe(easy));
    let empty = Board::new(3).unwrap();
    let moves = |seed| {
        let mut brain = spec.build(Some(seed));
        (0..20)
            .map(|_| brain.get_move(&empty, Stone::Black))
            .collect::<Vec<_>>()
    };
    assert_eq!(moves(1), moves(1));
    assert_ne!(moves(1), moves(2));
}

#[test]
fn what_it_cannot_play_is_an_error() {
    let mut brain = TicTacToeBrain::new(TicTacToeSettings::default());
    let small = Board::new(3).unwrap();
    assert_eq!(brain.choose(&small, Stone::Empty), Err(BrainError::NoMove));
    let full = cells().fold(small, |board, mv| {
        board.place_stone(mv, Stone::Black).unwrap()
    });
    assert_eq!(brain.choose(&full, Stone::White), Err(BrainError::NoMove));
    assert_eq!(
        brain.choose(&Board::new(4).unwrap(), Stone::Black),
        Err(BrainError::WrongBoard {
            brain: "tictactoe",
            size: 4
        })
    );
}

//! The searches depend only on the `Evaluator` and `MoveGenerator` traits:
//! strategies defined here, outside the crate, drive them to moves checked
//! by hand.

use gomoku_brain::{BrainError, Evaluator, MinimaxBrain, MoveGenerator, NegamaxBrain};
use gomoku_core::{Board, Move, Player, Stone};

/// Own stones in column A minus the opponent's.
struct ColumnA;

impl Evaluator for ColumnA {
    fn evaluate(&self, board: &Board, stone: Stone) -> i64 {
        let mut score = 0;
        for row in 0..board.size() {
            match board.get(row, 0) {
                Some(s) if s == stone => score += 1,
                Some(Stone::Empty) | None => {}
                Some(_) => score -= 1,
            }
        }
        score
    }
}

/// The empty cells of row 1, right to left (E1, D1, ..., A1 on 5x5).
struct RowOneRightToLeft;

impl MoveGenerator for RowOneRightToLeft {
    fn candidates(&self, board: &Board, _stone: Stone) -> Vec<Move> {
        let size = u8::try_from(board.size()).expect("boards are at most 25 wide");
        (0..size)
            .rev()
            .map(|col| Move::new(0, col))
            .filter(|&mv| board.is_valid_move(mv))
            .collect()
    }
}

fn empty() -> Board {
    Board::new(5).expect("5 is a valid board size")
}

#[test]
fn depth_1_follows_the_evaluator_not_the_candidate_order() {
    // Candidates E1..A1; only A1 scores (+1), and it comes last.
    let minimax = MinimaxBrain::with_strategies(1, ColumnA, RowOneRightToLeft).unwrap();
    let negamax = NegamaxBrain::with_strategies(1, ColumnA, RowOneRightToLeft).unwrap();
    assert_eq!(minimax.choose(&empty(), Stone::Black), Ok(Move::new(0, 0)));
    assert_eq!(negamax.choose(&empty(), Stone::Black), Ok(Move::new(0, 0)));
}

#[test]
fn depth_2_assumes_the_best_reply() {
    // Black A1: White's replies B1..E1 leave +1. Any other Black move lets
    // White take A1, -1. So A1 again, now through the opponent's reply.
    // With White's stone on A2, A1 still wins the comparison: 0 against -2.
    let board = empty().place_stone(Move::new(1, 0), Stone::White).unwrap();
    for b in [empty(), board] {
        let minimax = MinimaxBrain::with_strategies(2, ColumnA, RowOneRightToLeft).unwrap();
        let negamax = NegamaxBrain::with_strategies(2, ColumnA, RowOneRightToLeft).unwrap();
        assert_eq!(minimax.choose(&b, Stone::Black), Ok(Move::new(0, 0)));
        assert_eq!(negamax.choose(&b, Stone::Black), Ok(Move::new(0, 0)));
    }
}

#[test]
fn equal_scores_keep_the_first_candidate() {
    /// Every position is worth the same.
    struct Flat;

    impl Evaluator for Flat {
        fn evaluate(&self, _: &Board, _: Stone) -> i64 {
            0
        }
    }

    let minimax = MinimaxBrain::with_strategies(1, Flat, RowOneRightToLeft).unwrap();
    assert_eq!(minimax.choose(&empty(), Stone::White), Ok(Move::new(0, 4)));
}

#[test]
fn trait_objects_and_references_work_too() {
    let evaluator: Box<dyn Evaluator> = Box::new(ColumnA);
    let generator: Box<dyn MoveGenerator> = Box::new(RowOneRightToLeft);
    let mut boxed = NegamaxBrain::with_strategies(1, evaluator, generator).unwrap();
    assert_eq!(boxed.get_move(&empty(), Stone::Black), Move::new(0, 0));
    assert_eq!(boxed.name(), "negamax");

    let borrowed = MinimaxBrain::with_strategies(1, &ColumnA, &RowOneRightToLeft).unwrap();
    assert_eq!(borrowed.choose(&empty(), Stone::Black), Ok(Move::new(0, 0)));
}

#[test]
fn depth_is_checked() {
    assert!(matches!(
        MinimaxBrain::with_strategies(0, ColumnA, RowOneRightToLeft),
        Err(BrainError::InvalidSetting { .. })
    ));
    assert!(matches!(
        NegamaxBrain::with_strategies(11, ColumnA, RowOneRightToLeft),
        Err(BrainError::InvalidSetting { .. })
    ));
}

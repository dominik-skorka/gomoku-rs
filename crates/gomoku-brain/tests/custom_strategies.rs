//! The searches depend only on the `Evaluator` and `MoveGenerator` traits:
//! strategies defined here, outside the crate, drive them to moves checked
//! by hand.

use gomoku_brain::{
    AlphaBetaBasicBrain, BrainError, Evaluator, MinimaxBrain, MoveGenerator, NegamaxBrain,
};
use gomoku_core::{Board, BoardView, Move, Player, Stone};

/// Own stones in column A minus the opponent's.
struct ColumnA;

impl Evaluator for ColumnA {
    fn evaluate(&self, board: &dyn BoardView, stone: Stone) -> i64 {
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
    fn candidates(&self, board: &dyn BoardView, _stone: Stone) -> Vec<Move> {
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
    let alphabeta = AlphaBetaBasicBrain::with_strategies(1, ColumnA, RowOneRightToLeft).unwrap();
    assert_eq!(
        alphabeta.choose(&empty(), Stone::Black),
        Ok(Move::new(0, 0))
    );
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
        let alphabeta =
            AlphaBetaBasicBrain::with_strategies(2, ColumnA, RowOneRightToLeft).unwrap();
        assert_eq!(alphabeta.choose(&b, Stone::Black), Ok(Move::new(0, 0)));
    }
}

#[test]
fn equal_scores_keep_the_first_candidate() {
    /// Every position is worth the same.
    struct Flat;

    impl Evaluator for Flat {
        fn evaluate(&self, _: &dyn BoardView, _: Stone) -> i64 {
            0
        }
    }

    let minimax = MinimaxBrain::with_strategies(1, Flat, RowOneRightToLeft).unwrap();
    assert_eq!(minimax.choose(&empty(), Stone::White), Ok(Move::new(0, 4)));
    for depth in [1, 2] {
        let alphabeta =
            AlphaBetaBasicBrain::with_strategies(depth, Flat, RowOneRightToLeft).unwrap();
        assert_eq!(
            alphabeta.choose(&empty(), Stone::White),
            Ok(Move::new(0, 4)),
            "depth {depth}"
        );
    }
}

/// The empty cells of row 1, left to right (A1, B1, ..., E1 on 5x5).
struct RowOneLeftToRight;

impl MoveGenerator for RowOneLeftToRight {
    fn candidates(&self, board: &dyn BoardView, _stone: Stone) -> Vec<Move> {
        let size = u8::try_from(board.size()).expect("boards are at most 25 wide");
        (0..size)
            .map(|col| Move::new(0, col))
            .filter(|&mv| board.is_valid_move(mv))
            .collect()
    }
}

#[test]
fn alphabeta_prunes_the_refuted_root_moves() {
    // Depth 2, candidates A1..E1. Black A1 first: White's 4 replies all
    // leave +1 for Black, so alpha = +1. Every other Black move is refuted
    // by White's first reply, A1 (-1 for Black, not better than +1), and
    // its 3 other replies are skipped: 5 + 4 + 4 * 1 = 13 positions.
    // Negamax searches all of them: 5 + 5 * 4 = 25.
    let pruned = AlphaBetaBasicBrain::with_strategies(2, ColumnA, RowOneLeftToRight)
        .unwrap()
        .search(&empty(), Stone::Black)
        .unwrap();
    let full = NegamaxBrain::with_strategies(2, ColumnA, RowOneLeftToRight)
        .unwrap()
        .search(&empty(), Stone::Black)
        .unwrap();
    assert_eq!(
        (pruned.best_move, pruned.score, pruned.nodes),
        (Move::new(0, 0), 1, 13)
    );
    assert_eq!(
        (full.best_move, full.score, full.nodes),
        (Move::new(0, 0), 1, 25)
    );
}

#[test]
fn a_winning_move_scores_like_negamax() {
    // Black has A1-D1 on row 1; E1 wins at once with depth 2 left.
    let mut board = empty();
    for col in 0..4 {
        board = board.place_stone(Move::new(0, col), Stone::Black).unwrap();
    }
    let pruned = AlphaBetaBasicBrain::with_strategies(2, ColumnA, RowOneLeftToRight)
        .unwrap()
        .search(&board, Stone::Black)
        .unwrap();
    let full = NegamaxBrain::with_strategies(2, ColumnA, RowOneLeftToRight)
        .unwrap()
        .search(&board, Stone::Black)
        .unwrap();
    assert_eq!(pruned, full);
    assert_eq!((pruned.best_move, pruned.score), (Move::new(0, 4), 100_002));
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

    let evaluator: Box<dyn Evaluator> = Box::new(ColumnA);
    let mut alphabeta =
        AlphaBetaBasicBrain::with_strategies(1, evaluator, &RowOneRightToLeft).unwrap();
    assert_eq!(alphabeta.get_move(&empty(), Stone::Black), Move::new(0, 0));
    assert_eq!(alphabeta.name(), "alphabeta_basic");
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
    assert!(matches!(
        AlphaBetaBasicBrain::with_strategies(0, ColumnA, RowOneRightToLeft),
        Err(BrainError::InvalidSetting { .. })
    ));
    assert!(matches!(
        AlphaBetaBasicBrain::with_strategies(11, ColumnA, RowOneRightToLeft),
        Err(BrainError::InvalidSetting { .. })
    ));
}

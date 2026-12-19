//! One game between two engines (Python's `GameRecord` and `play_game`).

use gomoku_core::{Board, Move, Stone, check_winner};

use crate::engine::client::{Engine, EngineError, Thought};
use crate::pyfmt::PyJson;

/// Five in a row wins, whatever the brains are set to (Python's
/// `check_winner` default).
const WIN_LENGTH: usize = 5;

/// The engine that won a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Engine A.
    A,
    /// Engine B.
    B,
}

impl Side {
    /// `"a"` or `"b"`, as Python records the winner.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
        }
    }
}

/// One finished game (Python's `GameRecord`). `winner` is `None` for a
/// draw.
#[derive(Debug, Clone, PartialEq)]
pub struct GameRecord {
    /// Index of the opening in the match's opening list.
    pub opening: usize,
    /// Whether engine A played Black.
    pub a_is_black: bool,
    /// The winner, `None` for a draw.
    pub winner: Option<Side>,
    /// `five in a row`, `illegal move H8`, `move limit` or `board full`.
    pub reason: String,
    /// Every move, the opening included, as `(row, col)`.
    pub moves: Vec<(u8, u8)>,
    /// Engine A's think time per move, in milliseconds.
    pub a_ms: Vec<f64>,
    /// Engine B's think time per move, in milliseconds.
    pub b_ms: Vec<f64>,
    /// Decision path of every engine move, with diagnostics (`review`);
    /// empty without (`match`).
    pub paths: Vec<Option<String>>,
}

impl GameRecord {
    /// Python's `asdict(record)`, in field order.
    #[must_use]
    pub fn to_py_json(&self) -> PyJson {
        let floats = |values: &[f64]| PyJson::List(values.iter().map(|&v| v.into()).collect());
        PyJson::Dict(vec![
            ("opening".into(), self.opening.into()),
            ("a_is_black".into(), self.a_is_black.into()),
            (
                "winner".into(),
                self.winner.map_or(PyJson::Null, |side| side.key().into()),
            ),
            ("reason".into(), self.reason.as_str().into()),
            (
                "moves".into(),
                PyJson::List(
                    self.moves
                        .iter()
                        .map(|&(r, c)| {
                            PyJson::List(vec![PyJson::Int(r.into()), PyJson::Int(c.into())])
                        })
                        .collect(),
                ),
            ),
            ("a_ms".into(), floats(&self.a_ms)),
            ("b_ms".into(), floats(&self.b_ms)),
            (
                "paths".into(),
                PyJson::List(
                    self.paths
                        .iter()
                        .map(|p| p.as_deref().map_or(PyJson::Null, PyJson::from))
                        .collect(),
                ),
            ),
        ])
    }
}

/// Something that answers moves: an engine process, or a script in tests
/// (Python's duck-typed `Engine.ask`).
pub trait MoveSource {
    /// The move for the position after `moves` (Black first) and the think
    /// time; with `diagnostics`, also the decision path.
    ///
    /// # Errors
    ///
    /// The source failed (an engine died, timed out or broke the protocol).
    fn think(&mut self, moves: &[Move], diagnostics: bool) -> Result<Thought, EngineError>;
}

impl MoveSource for Engine {
    fn think(&mut self, moves: &[Move], diagnostics: bool) -> Result<Thought, EngineError> {
        Engine::think(self, moves, diagnostics)
    }
}

/// Board size and move limit of every game of a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameRules {
    /// Board size (N x N).
    pub size: usize,
    /// A game is drawn once it has this many moves (the opening counts).
    pub max_moves: usize,
}

/// Play one game from `opening` (Python's `play_game`): an illegal move
/// loses on the spot, five in a row wins, and the game is drawn at
/// `max_moves` or on a full board. With `diagnostics`, each engine move's
/// decision path is kept in [`GameRecord::paths`].
///
/// # Errors
///
/// An engine failed, or the opening does not fit the board.
pub fn play_game(
    engine_a: &mut dyn MoveSource,
    engine_b: &mut dyn MoveSource,
    opening: &[Move],
    index: usize,
    a_is_black: bool,
    rules: GameRules,
    diagnostics: bool,
) -> Result<GameRecord, EngineError> {
    let invalid = |e: &dyn std::fmt::Display| EngineError::InvalidOpening {
        index,
        reason: e.to_string(),
    };
    let mut board = Board::new(rules.size).map_err(|e| invalid(&e))?;
    let mut stone = Stone::Black;
    let mut moves: Vec<Move> = Vec::with_capacity(rules.max_moves);
    for &mv in opening {
        board = board.place_stone(mv, stone).map_err(|e| invalid(&e))?;
        moves.push(mv);
        stone = opponent(stone);
    }

    let mut record = GameRecord {
        opening: index,
        a_is_black,
        winner: None,
        reason: "move limit".to_owned(),
        moves: Vec::new(),
        a_ms: Vec::new(),
        b_ms: Vec::new(),
        paths: Vec::new(),
    };
    let cells = rules.size * rules.size;
    while moves.len() < rules.max_moves.min(cells) {
        let a_to_move = (stone == Stone::Black) == a_is_black;
        let Thought {
            mv,
            ms: think_ms,
            path,
        } = if a_to_move {
            engine_a.think(&moves, diagnostics)?
        } else {
            engine_b.think(&moves, diagnostics)?
        };
        if diagnostics {
            record.paths.push(path);
        }
        if a_to_move {
            record.a_ms.push(think_ms);
        } else {
            record.b_ms.push(think_ms);
        }
        let (this_side, other_side) = if a_to_move {
            (Side::A, Side::B)
        } else {
            (Side::B, Side::A)
        };
        if !board.is_valid_move(mv) {
            record.winner = Some(other_side);
            record.reason = format!("illegal move {mv}");
            record.moves = pairs(&moves);
            return Ok(record);
        }
        board = board
            .place_stone(mv, stone)
            .expect("a valid move can be placed");
        moves.push(mv);
        if check_winner(&board, mv, WIN_LENGTH).is_some() {
            record.winner = Some(this_side);
            "five in a row".clone_into(&mut record.reason);
            record.moves = pairs(&moves);
            return Ok(record);
        }
        stone = opponent(stone);
    }
    if moves.len() >= cells {
        "board full".clone_into(&mut record.reason);
    }
    record.moves = pairs(&moves);
    Ok(record)
}

fn opponent(stone: Stone) -> Stone {
    stone.opponent().unwrap_or(Stone::Black)
}

fn pairs(moves: &[Move]) -> Vec<(u8, u8)> {
    moves.iter().map(|m| (m.row, m.col)).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Plays the given moves in order, with a think time of its index;
    /// with diagnostics, the path is `p<index>`.
    pub(crate) struct Script(pub Vec<(u8, u8)>, pub usize);

    impl MoveSource for Script {
        fn think(&mut self, _moves: &[Move], diagnostics: bool) -> Result<Thought, EngineError> {
            let (r, c) = *self.0.get(self.1).ok_or_else(|| EngineError::Protocol {
                label: "script".to_owned(),
                detail: "script ended".to_owned(),
            })?;
            self.1 += 1;
            #[allow(clippy::cast_precision_loss, reason = "small test index")]
            Ok(Thought {
                mv: Move::new(r, c),
                ms: self.1 as f64,
                path: diagnostics.then(|| format!("p{}", self.1)),
            })
        }
    }

    const RULES: GameRules = GameRules {
        size: 15,
        max_moves: 150,
    };

    #[test]
    fn five_in_a_row_wins_for_the_mover() {
        // A is White: opening is one black stone, then White (A) moves first.
        let mut a = Script((0..5).map(|c| (0, c)).collect(), 0);
        let mut b = Script((0..5).map(|c| (14, c + 2)).collect(), 0);
        let record = play_game(&mut a, &mut b, &[Move::new(7, 7)], 3, false, RULES, false).unwrap();
        assert_eq!(record.winner, Some(Side::A));
        assert_eq!(record.reason, "five in a row");
        assert_eq!(record.moves.len(), 1 + 5 + 4);
        assert_eq!(record.a_ms, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(record.b_ms.len(), 4);
        assert_eq!(record.opening, 3);
        assert!(record.paths.is_empty(), "no paths without diagnostics");
    }

    #[test]
    fn diagnostics_keep_every_engine_move_s_path() {
        let mut a = Script((0..5).map(|c| (0, c)).collect(), 0);
        let mut b = Script(vec![(14, 2), (14, 3), (14, 4), (14, 6)], 0);
        let record = play_game(&mut a, &mut b, &[], 0, true, RULES, true).unwrap();
        assert_eq!(record.winner, Some(Side::A));
        // One path per engine move, in move order (A and B alternate).
        let paths: Vec<_> = record.paths.iter().map(|p| p.as_deref().unwrap()).collect();
        assert_eq!(
            paths,
            ["p1", "p1", "p2", "p2", "p3", "p3", "p4", "p4", "p5"]
        );

        // The path of an illegal move is kept too, as in Python.
        let mut a = Script(vec![(7, 7)], 0);
        let mut b = Script(vec![], 0);
        let record = play_game(&mut a, &mut b, &[Move::new(7, 7)], 0, false, RULES, true).unwrap();
        assert_eq!(record.paths, vec![Some("p1".to_owned())]);
    }

    #[test]
    fn an_illegal_move_loses_and_is_not_recorded() {
        let mut a = Script(vec![(7, 7)], 0); // occupied by the opening
        let mut b = Script(vec![], 0);
        let record = play_game(&mut a, &mut b, &[Move::new(7, 7)], 0, false, RULES, false).unwrap();
        assert_eq!(record.winner, Some(Side::B));
        assert_eq!(record.reason, "illegal move H8");
        assert_eq!(record.moves, vec![(7, 7)]);
        assert_eq!(record.a_ms, vec![1.0]);

        let mut a = Script(vec![(0, 0)], 0);
        let mut b = Script(vec![(20, 1)], 0); // off the board
        let record = play_game(&mut a, &mut b, &[], 0, true, RULES, false).unwrap();
        assert_eq!(record.winner, Some(Side::A));
        assert_eq!(record.reason, "illegal move B21");
    }

    #[test]
    fn the_move_limit_and_a_full_board_draw() {
        let cells: Vec<(u8, u8)> = (0..5u8)
            .flat_map(|r| (0..5u8).map(move |c| (r, c)))
            .collect();
        let limited = GameRules {
            size: 15,
            max_moves: 12,
        };
        // Stones far apart: no five.
        let spread: Vec<(u8, u8)> = cells.iter().map(|&(r, c)| (r * 3, c * 3)).collect();
        let (odd, even): (Vec<_>, Vec<_>) =
            spread.iter().enumerate().partition(|(i, _)| i % 2 == 0);
        let mut a = Script(odd.into_iter().map(|(_, m)| *m).collect(), 0);
        let mut b = Script(even.into_iter().map(|(_, m)| *m).collect(), 0);
        let record = play_game(&mut a, &mut b, &[], 0, true, limited, false).unwrap();
        assert_eq!(
            (record.winner, record.reason.as_str()),
            (None, "move limit")
        );
        assert_eq!(record.moves.len(), 12);

        // A 5x5 board filled column-major in a pattern without five in a row.
        let order: Vec<(u8, u8)> = [0u8, 2, 4, 1, 3]
            .iter()
            .flat_map(|&r| (0..5u8).map(move |c| (r, c)))
            .collect();
        let small = GameRules {
            size: 5,
            max_moves: 150,
        };
        let mut a = Script(order.iter().copied().step_by(2).collect(), 0);
        let mut b = Script(order.iter().copied().skip(1).step_by(2).collect(), 0);
        let record = play_game(&mut a, &mut b, &[], 0, true, small, false).unwrap();
        assert_eq!(
            (record.winner, record.reason.as_str()),
            (None, "board full")
        );
        assert_eq!(record.moves.len(), 25);
    }

    #[test]
    fn an_engine_error_ends_the_game() {
        let mut a = Script(vec![], 0);
        let mut b = Script(vec![], 0);
        let err = play_game(&mut a, &mut b, &[], 0, true, RULES, false).unwrap_err();
        assert!(
            matches!(&err, EngineError::Protocol { detail, .. } if detail == "script ended"),
            "{err}"
        );
    }
}

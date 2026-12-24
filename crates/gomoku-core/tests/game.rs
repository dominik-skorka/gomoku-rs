//! The game loop and the recorder, driven by scripted players.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use gomoku_core::recorder::{GameRecorder, PlayerInfo, load_record, md5_hex};
use gomoku_core::{
    Board, Game, GameConfig, GameError, GameObserver, GameResult, Move, MoveError, ObserverError,
    Player, Stone,
};

struct Scripted {
    moves: std::vec::IntoIter<Move>,
}

impl Scripted {
    fn new(cells: &[(u8, u8)]) -> Self {
        Self {
            moves: cells
                .iter()
                .map(|&(r, c)| Move::new(r, c))
                .collect::<Vec<_>>()
                .into_iter(),
        }
    }
}

impl Player for Scripted {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn get_move(&mut self, _board: &Board, _stone: Stone) -> Move {
        self.moves.next().expect("script has enough moves")
    }
}

#[derive(Default)]
struct Log {
    events: Rc<RefCell<Vec<String>>>,
}

impl GameObserver for Log {
    fn on_move(&mut self, stone: Stone, mv: Move) -> Result<(), ObserverError> {
        self.events.borrow_mut().push(format!("{stone} {mv}"));
        Ok(())
    }

    fn on_game_end(&mut self, result: &GameResult) -> Result<(), ObserverError> {
        self.events
            .borrow_mut()
            .push(format!("end {:?}", result.winner));
        Ok(())
    }
}

#[test]
fn black_wins_and_observers_are_told_in_order() {
    let mut black = Scripted::new(&[(7, 7), (8, 7), (6, 7), (9, 7), (10, 7)]);
    let mut white = Scripted::new(&[(0, 0), (0, 1), (0, 2), (0, 3)]);
    let mut log = Log::default();
    let events = Rc::clone(&log.events);
    let mut game = Game::new(
        GameConfig::default(),
        &mut black,
        &mut white,
        vec![&mut log],
    );
    assert_eq!(game.result(), None);
    let result = game.play().expect("game finishes");
    assert_eq!(result.winner, Some(Stone::Black));
    assert!(!result.is_draw());
    assert_eq!(game.result(), Some(&result));
    assert_eq!(game.history().len(), 9);
    assert_eq!(
        events.borrow().first().map(String::as_str),
        Some("Black H8")
    );
    assert_eq!(events.borrow().get(1).map(String::as_str), Some("White A1"));
    assert_eq!(
        events.borrow().last().map(String::as_str),
        Some("end Some(Black)")
    );
    assert!(matches!(game.play_turn(), Err(GameError::GameOver)));
}

#[test]
fn full_board_without_line_is_a_draw() {
    // 5x5, five in a row: rows alternate pattern so no line of five forms.
    let order: Vec<(u8, u8)> = (0..5u8)
        .flat_map(|r| (0..5u8).map(move |c| (r, c)))
        .collect();
    let stone_at = |r: u8, c: u8| {
        if (c + 2 * (r % 2) + r / 2).is_multiple_of(2) {
            Stone::Black
        } else {
            Stone::White
        }
    };
    let blacks: Vec<_> = order
        .iter()
        .copied()
        .filter(|&(r, c)| stone_at(r, c) == Stone::Black)
        .collect();
    let whites: Vec<_> = order
        .iter()
        .copied()
        .filter(|&(r, c)| stone_at(r, c) == Stone::White)
        .collect();
    assert_eq!(blacks.len(), 13);
    let mut black = Scripted::new(&blacks);
    let mut white = Scripted::new(&whites);
    let config = GameConfig::new(5, 5).unwrap();
    let mut game = Game::new(config, &mut black, &mut white, Vec::new());
    let result = game.play().expect("game finishes");
    assert!(result.is_draw(), "{result:?}");
    assert!(game.board().is_full());
}

#[test]
fn occupied_move_is_rejected() {
    let mut black = Scripted::new(&[(7, 7), (8, 8)]);
    let mut white = Scripted::new(&[(7, 7)]);
    let mut game = Game::new(GameConfig::default(), &mut black, &mut white, Vec::new());
    game.play_turn().unwrap();
    let err = game.play_turn().unwrap_err();
    assert!(
        matches!(
            err,
            GameError::InvalidMove {
                reason: MoveError::Occupied(_),
                ..
            }
        ),
        "{err}"
    );
    assert_eq!(game.board().stone_count(), 1);
    assert_eq!(game.current_stone(), Stone::White);
}

#[test]
fn out_of_bounds_move_is_rejected() {
    let mut black = Scripted::new(&[(15, 3)]);
    let mut white = Scripted::new(&[]);
    let mut game = Game::new(GameConfig::default(), &mut black, &mut white, Vec::new());
    let err = game.play_turn().unwrap_err();
    assert!(
        matches!(
            err,
            GameError::InvalidMove {
                reason: MoveError::OutOfBounds { .. },
                ..
            }
        ),
        "{err}"
    );
}

#[test]
fn empty_stone_cannot_be_placed() {
    let board = Board::new(5).unwrap();
    assert_eq!(
        board.place_stone(Move::new(0, 0), Stone::Empty),
        Err(MoveError::EmptyStone)
    );
    assert!(Board::new(4).is_err());
    assert!(Board::new(26).is_err());
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gomoku-rs-game-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn ticking_clock(start: &str, step_ms: i64) -> gomoku_core::recorder::Clock {
    let mut now: jiff::Timestamp = start.parse().unwrap();
    Box::new(move || {
        let current = now;
        now = now
            .checked_add(jiff::SignedDuration::from_millis(step_ms))
            .unwrap();
        current
    })
}

#[test]
fn recorder_writes_partial_then_finished_file_with_checksum() {
    let dir = scratch_dir("recorder");
    let players = vec![
        PlayerInfo {
            stone: Stone::Black,
            provider: "scripted".into(),
            settings: serde_json::Map::new(),
        },
        PlayerInfo {
            stone: Stone::White,
            provider: "scripted".into(),
            settings: serde_json::Map::new(),
        },
    ];
    let clock = ticking_clock("2026-12-16T10:00:00.5Z", 1_250);
    let mut recorder =
        GameRecorder::with_clock(GameConfig::default(), players, Some(&dir), clock).unwrap();
    let path = recorder.path().unwrap().to_path_buf();
    assert_eq!(path.file_name().unwrap(), "gomoku_20261216_100000.json");
    assert_eq!(load_record(&path).unwrap().moves.len(), 0);

    let mut black = Scripted::new(&[(7, 7), (8, 7), (6, 7), (9, 7), (10, 7)]);
    let mut white = Scripted::new(&[(0, 0), (0, 1), (0, 2), (0, 3)]);
    let result = {
        let mut game = Game::new(
            GameConfig::default(),
            &mut black,
            &mut white,
            vec![&mut recorder],
        );
        game.play().unwrap()
    };

    let record = load_record(&path).unwrap();
    assert_eq!(record.result, Some(result));
    assert_eq!(record.moves.len(), 9);
    assert!(record.moves.iter().all(|m| m.think_time_ms == 1_250));
    assert_eq!(record.moves[8].number, 9);
    let json = fs::read_to_string(&path).unwrap();
    assert!(json.contains("\"started_at\": \"2026-12-16T10:00:00.500000Z\""));
    let sum = fs::read_to_string(path.with_extension("md5sum")).unwrap();
    assert_eq!(
        sum,
        format!(
            "{}  gomoku_20261216_100000.json\n",
            md5_hex(json.as_bytes())
        )
    );
    fs::remove_dir_all(&dir).unwrap();
}

/// A regression test for #111.
#[test]
fn a_number_with_17_digits_is_read_back_exactly() {
    let dir = scratch_dir("digits");
    let number = -2.248_859_587_239_09e71;
    let black = PlayerInfo {
        stone: Stone::Black,
        provider: "scripted".into(),
        settings: serde_json::Map::from_iter([("number".to_owned(), number.into())]),
    };
    let clock = ticking_clock("2026-12-23T10:00:00Z", 1_000);
    let recorder =
        GameRecorder::with_clock(GameConfig::default(), vec![black], Some(&dir), clock).unwrap();
    let record = load_record(recorder.path().unwrap()).unwrap();
    assert_eq!(record.players[0].settings["number"], number);
    fs::remove_dir_all(&dir).unwrap();
}

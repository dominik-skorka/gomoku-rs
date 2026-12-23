//! Rules that hold for every board and every recording, checked on generated
//! ones. The seed is fixed in `.cargo/config.toml`.

use std::cell::Cell;
use std::fs;

use gomoku_core::recorder::{GameRecord, PlayerInfo, RecordedMove, load_record, save_record};
use gomoku_core::{
    Board, GameConfig, GameResult, MAX_BOARD_SIZE, MIN_BOARD_SIZE, MIN_WIN_LENGTH, Move, Stone,
    check_winner,
};
use jiff::Timestamp;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Map, Value};

/// Failing cases become tests of their own, so no file remembers them.
fn config(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// Adds one to `counter` if the case is an interesting one.
fn count(counter: &Cell<u32>, interesting: bool) {
    counter.set(counter.get() + u32::from(interesting));
}

fn at(row: usize, col: usize) -> Move {
    Move::new(u8::try_from(row).unwrap(), u8::try_from(col).unwrap())
}

fn player() -> impl Strategy<Value = Stone> {
    prop_oneof![Just(Stone::Black), Just(Stone::White)]
}

fn any_stone() -> impl Strategy<Value = Stone> {
    prop_oneof![6 => Just(Stone::Empty), 1 => player()]
}

/// A position after a move, and the length that wins.
#[derive(Debug)]
struct Position {
    size: usize,
    win_length: usize,
    /// Row by row.
    cells: Vec<Stone>,
    /// Up to one row and column outside the board.
    last: (usize, usize),
}

impl Position {
    fn board(&self) -> Board {
        let mut board = Board::new(self.size).unwrap();
        for (i, &stone) in self.cells.iter().enumerate() {
            if stone != Stone::Empty {
                let cell = at(i / self.size, i % self.size);
                board = board.place_stone(cell, stone).unwrap();
            }
        }
        board
    }

    fn stone(&self, (row, col): (usize, usize)) -> Stone {
        self.cells[row * self.size + col]
    }

    /// The rule written down naively: looks at every straight piece of the
    /// board, and takes the longest one of a single colour that holds the
    /// last move. One result for each direction that has a long enough one,
    /// in the order right, down, down right, down left. Shares nothing with
    /// `rules.rs`, not even the directions.
    fn wins(&self) -> Vec<GameResult> {
        let size = self.size;
        if self.last.0 >= size || self.last.1 >= size || self.stone(self.last) == Stone::Empty {
            return Vec::new();
        }
        let winner = self.stone(self.last);
        let right = |row: usize, col: usize, i: usize| (row, col + i);
        let down = |row: usize, col: usize, i: usize| (row + i, col);
        let down_right = |row: usize, col: usize, i: usize| (row + i, col + i);
        // Past the left edge the column wraps to a number outside the board.
        let down_left = |row: usize, col: usize, i: usize| (row + i, col.wrapping_sub(i));
        let directions: [&dyn Fn(usize, usize, usize) -> (usize, usize); 4] =
            [&right, &down, &down_right, &down_left];
        let win = |cell: &&dyn Fn(usize, usize, usize) -> (usize, usize)| {
            let mut longest: Vec<(usize, usize)> = Vec::new();
            for start in 0..size * size {
                for length in self.win_length..=size {
                    let piece: Vec<_> = (0..length)
                        .map(|i| cell(start / size, start % size, i))
                        .collect();
                    let one_colour = piece.iter().all(|&(row, col)| {
                        row < size && col < size && self.stone((row, col)) == winner
                    });
                    if !one_colour {
                        break;
                    }
                    if piece.contains(&self.last) && length > longest.len() {
                        longest = piece;
                    }
                }
            }
            longest.sort_unstable();
            (!longest.is_empty()).then(|| GameResult {
                winner: Some(winner),
                winning_moves: Some(longest.iter().map(|&(row, col)| at(row, col)).collect()),
            })
        };
        directions.iter().filter_map(win).collect()
    }
}

/// Scattered stones, and one line about as long as a winning one. The last
/// move is mostly on that line, and half the time a second line starts there.
fn position() -> impl Strategy<Value = Position> {
    (MIN_BOARD_SIZE..=MAX_BOARD_SIZE)
        .prop_flat_map(|size| (Just(size), MIN_WIN_LENGTH..=size))
        .prop_flat_map(|(size, win_length)| {
            (
                (Just(size), Just(win_length)),
                vec(any_stone(), size * size),
                (0..size, 0..size, 0..4_usize, player()),
                win_length - 1..=win_length + 2,
                prop_oneof![
                    4 => any::<prop::sample::Index>().prop_map(Ok),
                    1 => (0..=size, 0..=size).prop_map(Err),
                ],
                prop::option::of(select(vec![
                    (0, 1),
                    (1, 0),
                    (1, 1),
                    (1, -1),
                    (-1, 1),
                    (-1, -1),
                ])),
            )
        })
        .prop_map(
            |((size, win_length), mut cells, start, length, last, second)| {
                let (row, col, direction, stone) = start;
                // Moved to where the line fits, if it does.
                let fit = |from: usize| from.min(size.saturating_sub(length));
                let line: Vec<_> = (0..length.min(size))
                    .map(|i| match direction {
                        0 => (row, fit(col) + i),
                        1 => (fit(row) + i, col),
                        2 => (fit(row) + i, fit(col) + i),
                        _ => (fit(row) + i, size - 1 - fit(col) - i),
                    })
                    .collect();
                for &(row, col) in &line {
                    cells[row * size + col] = stone;
                }
                let last = last.map_or_else(|cell| cell, |index| *index.get(&line));
                if let Some((down, right)) = second {
                    let (mut row, mut col) = last;
                    for _ in 0..win_length {
                        if row >= size || col >= size {
                            break;
                        }
                        cells[row * size + col] = stone;
                        // Before the first row or column: outside as well.
                        row = row.wrapping_add_signed(down);
                        col = col.wrapping_add_signed(right);
                    }
                }
                Position {
                    size,
                    win_length,
                    cells,
                    last,
                }
            },
        )
}

#[test]
fn a_win_is_a_long_enough_line_through_the_last_move() {
    let (wins, near_misses, double_wins) = (Cell::new(0), Cell::new(0), Cell::new(0));
    proptest!(config(1000), |(position in position())| {
        let expected = position.wins();
        count(&wins, !expected.is_empty());
        count(&near_misses, expected.is_empty());
        count(&double_wins, expected.len() > 1);
        let last = at(position.last.0, position.last.1);
        prop_assert_eq!(check_winner(&position.board(), last, position.win_length), expected.into_iter().next());
    });
    let double_wins = double_wins.get();
    assert!(double_wins >= 50, "only {double_wins} with two lines");
    assert!(wins.get() >= 300, "only {} wins", wins.get());
    assert!(
        near_misses.get() >= 200,
        "only {} without",
        near_misses.get()
    );
}

/// Few enough to try all of them.
#[test]
fn every_cell_survives_its_notation_and_its_json() {
    for row in 0..MAX_BOARD_SIZE {
        for col in 0..MAX_BOARD_SIZE {
            let mv = at(row, col);
            let notation = mv.to_string();
            let (letter, number) = notation.split_at(1);
            let letters = "ABCDEFGHIJKLMNOPQRSTUVWXY";
            assert_eq!(letters.find(letter), Some(col), "{notation}");
            assert_eq!(number.parse(), Ok(row + 1), "{notation}");

            let json = serde_json::to_string(&mv).unwrap();
            assert_eq!(serde_json::from_str::<Move>(&json).unwrap(), mv, "{json}");
        }
    }
}

/// Python's `datetime` range, as far as `jiff` has it, in microseconds.
fn timestamp() -> impl Strategy<Value = Timestamp> {
    let seconds = -62_135_596_800_i64..=253_402_207_199;
    let micros = prop_oneof![Just(0), 0..1_000_000_i64];
    (seconds, micros).prop_map(|(seconds, micros)| {
        Timestamp::from_microsecond(seconds * 1_000_000 + micros).unwrap()
    })
}

/// A number with three decimals, as people write settings. One with 16 or 17
/// digits may change its last digit when it is read (#111).
fn fraction() -> impl Strategy<Value = f64> {
    (-1_000_000..1_000_000_i32).prop_map(|thousandths| f64::from(thousandths) / 1000.0)
}

fn any_json() -> impl Strategy<Value = Value> {
    let scalar = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        fraction().prop_map(Value::from),
        any::<String>().prop_map(Value::from),
    ];
    scalar.prop_recursive(3, 16, 4, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..4).prop_map(Value::from),
            object(inner).prop_map(Value::from),
        ]
    })
}

fn object(value: impl Strategy<Value = Value>) -> impl Strategy<Value = Map<String, Value>> {
    vec((any::<String>(), value), 0..4).prop_map(|fields| fields.into_iter().collect())
}

prop_compose! {
    fn game_config()(size in MIN_BOARD_SIZE..=MAX_BOARD_SIZE)
        (size in Just(size), win_length in MIN_WIN_LENGTH..=size) -> GameConfig {
        GameConfig::new(size, win_length).unwrap()
    }
}

prop_compose! {
    fn recorded_move()(
        number: u32,
        stone in player(),
        row: u8,
        col: u8,
        timestamp in timestamp(),
        think_time_ms: u64,
    ) -> RecordedMove {
        RecordedMove { number, stone, mv: Move::new(row, col), timestamp, think_time_ms }
    }
}

prop_compose! {
    fn result()(
        winner in prop::option::of(player()),
        moves in prop::option::of(vec(any::<(u8, u8)>(), 0..7)),
    ) -> GameResult {
        let winning_moves =
            moves.map(|moves| moves.into_iter().map(|(row, col)| Move::new(row, col)).collect());
        GameResult { winner, winning_moves }
    }
}

prop_compose! {
    fn player_info()(
        stone in player(),
        provider: String,
        settings in object(any_json()),
    ) -> PlayerInfo {
        PlayerInfo { stone, provider, settings }
    }
}

prop_compose! {
    fn record()(
        format_version: u32,
        started_at in timestamp(),
        ended_at in prop::option::of(timestamp()),
        game_config in game_config(),
        players in vec(player_info(), 0..3),
        moves in vec(recorded_move(), 0..12),
        result in prop::option::of(result()),
    ) -> GameRecord {
        GameRecord { format_version, started_at, ended_at, game_config, players, moves, result }
    }
}

#[test]
fn a_recording_survives_its_file() {
    let dir = std::env::temp_dir().join(format!("gomoku-rs-properties-{}", std::process::id()));
    // Left by a failed run whose process had the same number.
    let _ = fs::remove_dir_all(&dir);
    proptest!(config(500), |(record in record())| {
        let path = save_record(&record, &dir).unwrap();
        prop_assert_eq!(load_record(&path).unwrap(), record);
        fs::remove_file(path).unwrap();
    });
    fs::remove_dir(&dir).unwrap();
}

//! Rules that hold for every position and every settings table, checked on
//! generated ones. The seed is fixed in `.cargo/config.toml`.

use std::cell::Cell;

use gomoku_brain::threat_detect::{find_four_threats, find_three_threats};
use gomoku_brain::{
    AVAILABLE_TYPES, AlphaBetaBasicBrain, NegamaxBrain, SearchSettings, resolve_spec, setting_names,
};
use gomoku_core::{Board, Move, Stone};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::Value as Json;
use toml::{Table, Value};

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

/// A board with stones only in a square of `side` cells, so that they form
/// threats. The square may touch the edges.
fn board(sizes: std::ops::RangeInclusive<u8>, side: u8) -> impl Strategy<Value = Board> {
    let stone = prop_oneof![
        3 => Just(Stone::Empty),
        2 => Just(Stone::Black),
        1 => Just(Stone::White),
    ];
    let stones = vec(stone, usize::from(side) * usize::from(side));
    sizes
        .prop_flat_map(move |size| {
            let corner = 0..=size.saturating_sub(side);
            (Just(size), corner.clone(), corner)
        })
        .prop_flat_map(move |corner| (Just(corner), stones.clone()))
        .prop_map(move |((size, top, left), stones)| {
            let cells = (0..side).flat_map(|row| (0..side).map(move |col| (row, col)));
            let mut board = Board::new(size.into()).unwrap();
            for ((row, col), stone) in cells.zip(stones) {
                let mv = Move::new(top + row, left + col);
                if stone != Stone::Empty && mv.row < size && mv.col < size {
                    board = board.place_stone(mv, stone).unwrap();
                }
            }
            board
        })
}

fn player() -> impl Strategy<Value = Stone> {
    prop_oneof![Just(Stone::Black), Just(Stone::White)]
}

/// One of the eight ways to turn and mirror a square. Written apart from
/// `opening::Symmetry`.
#[derive(Debug, Clone, Copy)]
struct Turn {
    swap: bool,
    flip_rows: bool,
    flip_cols: bool,
}

impl Turn {
    fn cell(self, mv: Move, size: usize) -> Move {
        let last = u8::try_from(size - 1).unwrap();
        let (row, col) = if self.swap {
            (mv.col, mv.row)
        } else {
            (mv.row, mv.col)
        };
        Move::new(
            if self.flip_rows { last - row } else { row },
            if self.flip_cols { last - col } else { col },
        )
    }

    fn board(self, board: &Board) -> Board {
        let empty = Board::new(board.size()).unwrap();
        board.occupied().into_iter().fold(empty, |turned, mv| {
            let stone = board.at(mv).unwrap();
            turned
                .place_stone(self.cell(mv, board.size()), stone)
                .unwrap()
        })
    }
}

prop_compose! {
    fn turn()(swap: bool, flip_rows: bool, flip_cols: bool) -> Turn {
        Turn { swap, flip_rows, flip_cols }
    }
}

/// The order of the threats follows the rows, so it is not compared.
fn sorted<T: Ord>(threats: impl Iterator<Item = T>) -> Vec<T> {
    let mut threats: Vec<T> = threats.collect();
    threats.sort_unstable();
    threats
}

#[test]
fn a_turned_board_has_the_turned_fours() {
    let found = Cell::new(0);
    proptest!(config(1000), |(
        board in board(5..=19, 7), turn in turn(), stone in player(), split: bool,
    )| {
        let to = |mv| turn.cell(mv, board.size());
        let threats = find_four_threats(&board, stone, split);
        count(&found, !threats.is_empty());
        let expected = sorted(threats.into_iter().map(|(mv, defence)| (to(mv), defence.map(to))));
        let actual = find_four_threats(&turn.board(&board), stone, split);
        prop_assert_eq!(sorted(actual.into_iter()), expected);
    });
    assert!(found.get() >= 300, "only {} boards with fours", found.get());
}

#[test]
fn a_turned_board_has_the_turned_threes() {
    let found = Cell::new(0);
    proptest!(config(1000), |(
        board in board(5..=19, 7), turn in turn(), stone in player(), split: bool,
    )| {
        let to = |mv| turn.cell(mv, board.size());
        let threats = find_three_threats(&board, stone, split);
        count(&found, !threats.is_empty());
        let expected = sorted(
            threats
                .into_iter()
                .map(|(mv, defences)| (to(mv), sorted(defences.into_iter().map(to)))),
        );
        let actual = find_three_threats(&turn.board(&board), stone, split);
        let actual = actual.into_iter().map(|(mv, defences)| (mv, sorted(defences.into_iter())));
        prop_assert_eq!(sorted(actual), expected);
    });
    assert!(
        found.get() >= 300,
        "only {} boards with threes",
        found.get()
    );
}

#[test]
fn alphabeta_basic_plays_as_negamax() {
    // Depth 3 only on small boards: `negamax` cuts nothing off.
    let search = prop_oneof![
        3 => (board(5..=15, 5), 1..=2_u8),
        1 => (board(5..=6, 5), Just(3)),
    ];
    let pruned = Cell::new(0);
    proptest!(config(200), |((board, depth) in search, stone in player())| {
        prop_assume!(!board.is_full());
        let settings = SearchSettings::with_depth(depth).unwrap();
        let expected = NegamaxBrain::new(settings).search(&board, stone).unwrap();
        let actual = AlphaBetaBasicBrain::new(settings).search(&board, stone).unwrap();
        count(&pruned, actual.nodes < expected.nodes);
        prop_assert_eq!(
            (actual.best_move, actual.score),
            (expected.best_move, expected.score)
        );
    });
    assert!(
        pruned.get() >= 50,
        "only {} searches pruned anything",
        pruned.get()
    );
}

/// Any TOML value.
fn any_value() -> impl Strategy<Value = Value> {
    let scalar = prop_oneof![
        any::<bool>().prop_map(Value::from),
        (-1..70_i64).prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        prop::num::f64::ANY.prop_map(Value::from),
        select(vec!["", " 7 ", "1e3", "yes", "nan"]).prop_map(Value::from),
        any::<String>().prop_map(Value::from),
        Just(Value::Datetime("2026-12-23T12:00:00Z".parse().unwrap())),
    ];
    scalar.prop_recursive(2, 8, 3, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..3).prop_map(Value::from),
            vec((any::<String>(), inner), 0..3)
                .prop_map(|fields| Value::Table(fields.into_iter().collect())),
        ]
    })
}

/// A value of the type of `default`, for a number close to it.
fn like(default: &Json) -> BoxedStrategy<Value> {
    match default {
        Json::Bool(_) => any::<bool>().prop_map(Value::from).boxed(),
        Json::Number(number) => match number.as_i64() {
            Some(n) => (n - 2..=n + 2).prop_map(Value::from).boxed(),
            None => (0.0..number.as_f64().unwrap() * 2.0 + 1.0)
                .prop_map(Value::from)
                .boxed(),
        },
        Json::String(name) => {
            let names = [name, "pns", "vct", "fixed", "adaptive", "pattern", "radius"];
            select(names.map(str::to_owned).to_vec())
                .prop_map(Value::from)
                .boxed()
        }
        other => panic!("no setting has the default {other}"),
    }
}

/// The default of the setting at `path`.
fn default_of(brain_type: &str, path: &[&str]) -> Json {
    // `threat` has no fallback of its own by default.
    let (brain_type, path) = match path {
        ["fallback", path @ ..] => ("alphabeta", path),
        _ => (brain_type, path),
    };
    let defaults = resolve_spec(brain_type, &Table::new())
        .unwrap()
        .settings_json();
    let pointer = format!("/{}", path.join("/"));
    Json::from(defaults).pointer(&pointer).unwrap().clone()
}

/// A table with some of the settings that exist at `path`, nested tables
/// included, and rarely one that does not exist.
fn settings(brain_type: &'static str, path: &[&'static str]) -> BoxedStrategy<Table> {
    let names = setting_names(brain_type, path).unwrap();
    let known: Vec<BoxedStrategy<(String, Value)>> = names
        .into_iter()
        .map(|name| {
            let path = [path, &[name]].concat();
            let value = if setting_names(brain_type, &path).is_some() {
                let nested = settings(brain_type, &path).prop_map(Value::Table);
                prop_oneof![9 => nested, 1 => any_value()].boxed()
            } else {
                let usual = like(&default_of(brain_type, &path));
                prop_oneof![9 => usual, 1 => any_value()].boxed()
            };
            (Just(name.to_owned()), value).boxed()
        })
        .collect();
    let unknown = prop::option::weighted(0.05, (any::<String>(), any_value()));
    if known.is_empty() {
        return unknown.prop_map(Table::from_iter).boxed();
    }
    let some = vec(prop::strategy::Union::new(known), 0..3);
    (some, unknown)
        .prop_map(|(some, unknown)| some.into_iter().chain(unknown).collect())
        .boxed()
}

#[test]
fn any_settings_give_a_brain_or_an_error() {
    let brains = AVAILABLE_TYPES.map(|brain_type| {
        let table = settings(brain_type, &[]);
        (Just(brain_type), table).boxed()
    });
    let (accepted, refused) = (Cell::new(0), Cell::new(0));
    proptest!(config(2000), |((brain_type, mut table) in prop::strategy::Union::new(brains))| {
        let empty = table.is_empty();
        table.insert("type".to_owned(), brain_type.into());
        let brains = |table| Table::from_iter([("alias".to_owned(), Value::Table(table))]);
        let Ok(spec) = resolve_spec("alias", &brains(table)) else {
            count(&refused, true);
            return Ok(());
        };
        count(&accepted, !empty);
        let brain = spec.build(None);
        prop_assert_eq!(brain.name(), brain_type);

        // What was read is written as settings that mean the same.
        let mut written = spec.settings_json();
        written.retain(|_, value| !value.is_null());
        let mut table = Table::try_from(written).unwrap();
        table.insert("type".to_owned(), brain_type.into());
        prop_assert_eq!(resolve_spec("alias", &brains(table)), Ok(spec));
    });
    assert!(accepted.get() >= 300, "only {} accepted", accepted.get());
    assert!(refused.get() >= 300, "only {} refused", refused.get());
}

//! The `alphabeta` ordering helpers, priors, symmetries and opening book
//! against Python's JIT kernels (`ordering.json`, `symmetry.json`,
//! `opening.json`), on a `Board` and on a `SearchState` of each position.

mod common;

use gomoku_brain::SearchState;
use gomoku_brain::alphabeta_ordering::{
    check_win, count_open_threes_at, find_urgent_move, is_four_threat_move, is_three_threat_move,
    makes_four_threat_move, own_four_moves, split_threats,
};
use gomoku_brain::opening::{
    Symmetry, deduplicate_by_symmetry, lookup_opening_book, symmetry_group,
};
use gomoku_brain::priors::compute_priors;
use gomoku_core::{Board, BoardView, Move, SearchBoard, Stone};
use serde_json::Value;

fn moves(value: &Value) -> Vec<Move> {
    value
        .as_array()
        .expect("move list")
        .iter()
        .map(common::mv)
        .collect()
}

fn opt_move(value: &Value) -> Option<Move> {
    (!value.is_null()).then(|| common::mv(value))
}

fn stone(code: &str) -> Stone {
    Stone::from_code(code.parse().expect("stone code")).expect("a stone")
}

/// A board from fixture moves `[stone, row, col]`.
fn board_of(size: usize, list: &Value) -> Board {
    list.as_array()
        .expect("moves")
        .iter()
        .fold(Board::new(size).expect("valid size"), |b, m| {
            let s = Stone::from_code(m[0].as_u64().expect("stone")).expect("stone code");
            let at = Move::new(
                u8::try_from(common::num(&m[1])).expect("row"),
                u8::try_from(common::num(&m[2])).expect("col"),
            );
            b.place_stone(at, s).expect("legal fixture move")
        })
}

/// Every helper on one board view against one side's expected values.
fn check_side(
    id: &str,
    view: &mut (impl SearchBoard + ?Sized),
    cands: &[Move],
    stone: Stone,
    expected: &Value,
) {
    let filter =
        |f: &dyn Fn(Move) -> bool| cands.iter().copied().filter(|&m| f(m)).collect::<Vec<_>>();
    let empty: Vec<Move> = cands
        .iter()
        .copied()
        .filter(|&m| view.at(m) == Some(Stone::Empty))
        .collect();
    let wins: Vec<Move> = empty
        .iter()
        .copied()
        .filter(|&m| {
            view.make(m, stone).expect("empty candidate");
            let win = check_win(view, m);
            view.unmake().expect("a move to undo");
            win
        })
        .collect();
    assert_eq!(wins, moves(&expected["wins"]), "{id} {stone:?} wins");

    let open: Vec<usize> = cands
        .iter()
        .map(|&m| count_open_threes_at(view, m, stone))
        .collect();
    let want: Vec<usize> = expected["open_threes"]
        .as_array()
        .expect("counts")
        .iter()
        .map(common::num)
        .collect();
    assert_eq!(open, want, "{id} {stone:?} open threes");

    for (forks, key) in [(false, "threats"), (true, "threats_forks")] {
        let (threats, rest) = split_threats(view, cands, stone, forks);
        let want = moves(&expected[key]);
        assert_eq!(threats, want, "{id} {stone:?} {key}");
        let want_rest: Vec<Move> = cands
            .iter()
            .copied()
            .filter(|m| !want.contains(m))
            .collect();
        assert_eq!(rest, want_rest, "{id} {stone:?} {key} rest");
    }
    assert_eq!(
        filter(&|m| is_four_threat_move(view, m, stone)),
        moves(&expected["four_threat"]),
        "{id} {stone:?} four threat"
    );
    assert_eq!(
        filter(&|m| makes_four_threat_move(view, m, stone)),
        moves(&expected["makes_four"]),
        "{id} {stone:?} makes four"
    );
    assert_eq!(
        filter(&|m| is_three_threat_move(view, m, stone)),
        moves(&expected["three_threat"]),
        "{id} {stone:?} three threat"
    );
    let mut fours = own_four_moves(view, cands, stone);
    fours.sort_unstable();
    assert_eq!(
        fours,
        moves(&expected["own_fours"]),
        "{id} {stone:?} own fours"
    );
    assert_eq!(
        find_urgent_move(view, cands, stone),
        opt_move(&expected["urgent"]),
        "{id} {stone:?} urgent"
    );

    let priors = compute_priors(view, cands, stone);
    let bits: Vec<u64> = priors.iter().map(|p| p.to_bits()).collect();
    let want: Vec<u64> = expected["priors_bits"]
        .as_array()
        .expect("bits")
        .iter()
        .map(|b| b.as_u64().expect("u64 bits"))
        .collect();
    assert_eq!(bits, want, "{id} {stone:?} priors");
}

#[test]
fn ordering_helpers_match_python_on_board_and_search_state() {
    let positions = common::positions();
    let fixture = common::load("ordering.json");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), 209);
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let pos = &positions[id];
        let cands = moves(&row["candidates"]);
        let sides = row["sides"].as_object().expect("sides");
        assert_eq!(sides.len(), 2, "{id}");
        let mut state = SearchState::from_board(&pos.board, pos.to_move);
        let mut board = pos.board.clone();
        for (code, expected) in sides {
            let stone = stone(code);
            check_side(id, &mut state, &cands, stone, expected);
            check_side(
                id,
                &mut BoardStack::new(&mut board),
                &cands,
                stone,
                expected,
            );
        }
        assert_eq!(state.cells(), pos.board.cells(), "{id} restored");
        assert_eq!(state.ply(), 0, "{id} restored");
    }
}

/// `Board` behind the `SearchBoard` trait, for the win check (Board is
/// immutable, so make and unmake replace it).
struct BoardStack<'a> {
    board: &'a mut Board,
    undo: Vec<(Move, Stone, Board)>,
}

impl<'a> BoardStack<'a> {
    fn new(board: &'a mut Board) -> Self {
        Self {
            board,
            undo: Vec::new(),
        }
    }
}

impl BoardView for BoardStack<'_> {
    fn size(&self) -> usize {
        self.board.size()
    }
    fn cells(&self) -> &[Stone] {
        self.board.cells()
    }
    fn stone_count(&self) -> usize {
        self.board.stone_count()
    }
}

impl SearchBoard for BoardStack<'_> {
    fn make(&mut self, mv: Move, stone: Stone) -> Result<(), gomoku_core::MoveError> {
        let next = self.board.place_stone(mv, stone)?;
        let prev = std::mem::replace(self.board, next);
        self.undo.push((mv, stone, prev));
        Ok(())
    }
    fn unmake(&mut self) -> Option<(Move, Stone)> {
        let (mv, stone, prev) = self.undo.pop()?;
        *self.board = prev;
        Some((mv, stone))
    }
}

#[test]
fn symmetry_matches_python() {
    let fixture = common::load("symmetry.json");
    let rows = common::rows(&fixture, "cases");
    assert!(rows.len() > 100);
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let board = board_of(common::num(&row["board_size"]), &row["moves"]);
        let group: Vec<Symmetry> = row["group"]
            .as_array()
            .expect("group")
            .iter()
            .map(|t| Symmetry::ALL[common::num(t)])
            .collect();
        let state = SearchState::from_board(&board, Stone::Black);
        let radius = gomoku_brain::candidates::radius(&board, 2);
        let every = board.valid_moves();
        for view in [&board as &dyn BoardView, &state] {
            assert_eq!(symmetry_group(view), group, "{id} group");
            assert_eq!(
                deduplicate_by_symmetry(view, &radius),
                moves(&row["radius"]),
                "{id} radius"
            );
            assert_eq!(
                deduplicate_by_symmetry(view, &every),
                moves(&row["all"]),
                "{id} all"
            );
        }
    }
}

#[test]
fn opening_book_matches_python() {
    let fixture = common::load("opening.json");
    let rows = common::rows(&fixture, "cases");
    let hits = rows.iter().filter(|r| !r["move"].is_null()).count();
    assert!(hits >= 24, "every book image answers ({hits})");
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let board = board_of(common::num(&row["board_size"]), &row["moves"]);
        let state = SearchState::from_board(&board, Stone::Black);
        let want = opt_move(&row["move"]);
        assert_eq!(lookup_opening_book(&board), want, "{id}");
        assert_eq!(lookup_opening_book(&state), want, "{id} state");
    }
}

//! The bodies of `POST /v1/move`, `POST /v1/evaluate` and
//! `POST /v1/brains/{name}/settings`, validated like Python's `MoveRequest`,
//! `EvaluateRequest` and `BrainSettingsRequest`.
//!
//! The reply to an invalid body lists every problem with pydantic's error
//! type and location, in Python's field order. A `serde` derive stops at the
//! first problem, so the fields are read by hand from the parsed JSON.

use gomoku_core::settings::{lax_bool, lax_usize};
use gomoku_core::{Board, MAX_BOARD_SIZE, MIN_BOARD_SIZE, Move, Stone};
use serde_json::{Map, Value, json};

use crate::error::{ApiError, Issue};

/// Python's default for `board.size`.
const DEFAULT_SIZE: usize = 15;

/// The top-level fields of a move request; any other is an error.
const FIELDS: [&str; 5] = [
    "board",
    "side_to_move",
    "brain",
    "brain_overrides",
    "diagnostics",
];

/// A valid request for a move.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveRequest {
    /// The position. It has at least one empty cell.
    pub board: Board,
    /// Black or White.
    pub side_to_move: Stone,
    /// A brain type or an alias of `gomoku.toml`, not looked up yet.
    pub brain: String,
    /// Settings that replace the brain's for this request.
    pub overrides: Map<String, Value>,
}

impl MoveRequest {
    /// The request in `body`, sent with the header `content_type`.
    pub fn parse(content_type: Option<&str>, body: &[u8]) -> Result<Self, ApiError> {
        Self::from_fields(json_object(content_type, body)?)
    }

    fn from_fields(mut fields: Map<String, Value>) -> Result<Self, ApiError> {
        let mut issues = Issues::default();
        let (board, side) = issues.position(&fields);
        let brain = issues.required(&fields, "brain").and_then(|value| {
            let name = value.as_str();
            if name.is_none() {
                issues.add("string_type", &["brain".into()], "expected a string");
            }
            name.map(str::to_owned)
        });
        let overrides = issues.overrides(&mut fields);
        // Move diagnostics are not ported: the flag is checked and ignored.
        if let Some(kind) = fields.get("diagnostics").and_then(bool_issue) {
            issues.add(kind, &["diagnostics".into()], "expected a boolean");
        }
        issues.unknown_fields(&fields, &FIELDS);

        // A field that could not be read has left an issue.
        let (Some(board), Some(side_to_move), Some(brain), true) =
            (board, side, brain, issues.0.is_empty())
        else {
            return Err(ApiError::InvalidBody(issues.0));
        };
        if side_to_move == Stone::Empty {
            return Err(ApiError::InvalidSideToMove);
        }
        if board.is_full() {
            return Err(ApiError::BoardFull);
        }
        Ok(Self {
            board,
            side_to_move,
            brain,
            overrides,
        })
    }
}

/// The body of `POST /v1/brains/{name}/settings`.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsRequest {
    /// The settings to check, as in a [`MoveRequest`].
    pub overrides: Map<String, Value>,
}

impl SettingsRequest {
    /// The request in `body`, sent with the header `content_type`.
    pub fn parse(content_type: Option<&str>, body: &[u8]) -> Result<Self, ApiError> {
        let mut fields = json_object(content_type, body)?;
        let mut issues = Issues::default();
        let overrides = issues.overrides(&mut fields);
        issues.unknown_fields(&fields, &["brain_overrides"]);
        if issues.0.is_empty() {
            Ok(Self { overrides })
        } else {
            Err(ApiError::InvalidBody(issues.0))
        }
    }
}

/// The body of `POST /v1/evaluate`: a position, also one with a full board.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluateRequest {
    /// The position.
    pub board: Board,
    /// Black or White: the side the score is for.
    pub side_to_move: Stone,
}

impl EvaluateRequest {
    /// The request in `body`, sent with the header `content_type`.
    pub fn parse(content_type: Option<&str>, body: &[u8]) -> Result<Self, ApiError> {
        let fields = json_object(content_type, body)?;
        let mut issues = Issues::default();
        let (board, side) = issues.position(&fields);
        issues.unknown_fields(&fields, &["board", "side_to_move"]);
        let (Some(board), Some(side_to_move), true) = (board, side, issues.0.is_empty()) else {
            return Err(ApiError::InvalidBody(issues.0));
        };
        if side_to_move == Stone::Empty {
            return Err(ApiError::InvalidSideToMove);
        }
        Ok(Self {
            board,
            side_to_move,
        })
    }
}

/// The problems found so far, in Python's order.
#[derive(Default)]
struct Issues(Vec<Issue>);

impl Issues {
    /// Adds a problem at `path` inside the body.
    fn add(&mut self, kind: &'static str, path: &[Value], msg: &str) {
        self.0.push(issue(kind, path, msg));
    }

    /// The value of a required field, or a `missing` issue.
    fn required<'v>(&mut self, fields: &'v Map<String, Value>, key: &str) -> Option<&'v Value> {
        let value = fields.get(key);
        if value.is_none() {
            self.add("missing", &[json!(key)], "field required");
        }
        value
    }

    /// The fields `board` and `side_to_move`; `None` for one that left an
    /// issue.
    fn position(&mut self, fields: &Map<String, Value>) -> (Option<Board>, Option<Stone>) {
        let board = self.required(fields, "board").and_then(|value| {
            let object = value.as_object();
            if object.is_none() {
                let path = ["board".into()];
                self.add("model_attributes_type", &path, "expected an object");
            }
            read_board(object?, self)
        });
        let side = self.required(fields, "side_to_move").and_then(|value| {
            let stone = lax_stone(value);
            if stone.is_none() {
                self.add("enum", &["side_to_move".into()], "expected 0, 1 or 2");
            }
            stone
        });
        (board, side)
    }

    /// The field `brain_overrides`, taken out of `fields`; empty when it is
    /// absent, null or left an issue.
    fn overrides(&mut self, fields: &mut Map<String, Value>) -> Map<String, Value> {
        match fields.get_mut("brain_overrides").map(Value::take) {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(overrides)) => overrides,
            Some(_) => {
                let path = ["brain_overrides".into()];
                self.add("dict_type", &path, "expected an object");
                Map::new()
            }
        }
    }

    /// An issue for every field that is not in `known`.
    fn unknown_fields(&mut self, fields: &Map<String, Value>, known: &[&str]) {
        for key in fields.keys().filter(|key| !known.contains(&key.as_str())) {
            self.add("extra_forbidden", &[json!(key)], "unknown field");
        }
    }
}

/// The JSON object in `body`, sent with the header `content_type`.
fn json_object(content_type: Option<&str>, body: &[u8]) -> Result<Map<String, Value>, ApiError> {
    if body.is_empty() {
        return Err(invalid_body("missing", &[], "a JSON object is required"));
    }
    // FastAPI reads a body of another type as plain bytes.
    if !content_type.is_some_and(is_json) {
        return Err(invalid_body(
            "model_attributes_type",
            &[],
            "expected a JSON object with content type application/json",
        ));
    }
    let json: Value = serde_json::from_slice(body).map_err(|error| {
        let position = json!(error_position(body, &error));
        invalid_body("json_invalid", &[position], &error.to_string())
    })?;
    let Value::Object(fields) = json else {
        return Err(invalid_body(
            "model_attributes_type",
            &[],
            "expected a JSON object",
        ));
    };
    Ok(fields)
}

fn issue(kind: &'static str, path: &[Value], msg: &str) -> Issue {
    let mut loc = vec![json!("body")];
    loc.extend_from_slice(path);
    Issue {
        kind,
        loc,
        msg: msg.to_owned(),
    }
}

fn invalid_body(kind: &'static str, path: &[Value], msg: &str) -> ApiError {
    ApiError::InvalidBody(vec![issue(kind, path, msg)])
}

/// `application/json` or `application/*+json`, as `FastAPI` decides it.
fn is_json(content_type: &str) -> bool {
    let essence = content_type.split(';').next().unwrap_or_default();
    let essence = essence.trim().to_ascii_lowercase();
    essence.strip_prefix("application/").is_some_and(|subtype| {
        subtype == "json" || (subtype.ends_with("+json") && !subtype.contains('/'))
    })
}

/// Byte offset of a JSON error. `serde_json` counts the bytes of the line
/// read so far: past the unexpected byte, or all of them at the end of input.
fn error_position(body: &[u8], error: &serde_json::Error) -> usize {
    let line_start: usize = body
        .split_inclusive(|&byte| byte == b'\n')
        .take(error.line().saturating_sub(1))
        .map(<[u8]>::len)
        .sum();
    let read = line_start + error.column();
    if error.is_eof() {
        read
    } else {
        read.saturating_sub(1)
    }
}

/// The board of the request; `None` when an issue was added. Keys other
/// than `size` and `grid` (Python's clients also send `occupied`) are
/// ignored.
fn read_board(board: &Map<String, Value>, issues: &mut Issues) -> Option<Board> {
    let size = match board.get("size").map_or(Ok(DEFAULT_SIZE), board_size) {
        Ok(size) => Some(size),
        Err((kind, msg)) => {
            issues.add(kind, &["board".into(), "size".into()], msg);
            None
        }
    };
    let rows = match board.get("grid") {
        None => &[],
        Some(Value::Array(rows)) => rows.as_slice(),
        Some(_) => {
            let path = ["board".into(), "grid".into()];
            issues.add("list_type", &path, "expected a list of rows");
            return None;
        }
    };
    let stones = read_stones(rows, issues)?;
    let size = size?;
    // An empty grid means an empty board, as in Python.
    if !rows.is_empty() {
        check_shape(rows, size, issues)?;
    }
    // The size, the shape and the cells are valid, so every stone fits.
    stones
        .into_iter()
        .try_fold(Board::new(size).ok()?, |board, (row, col, stone)| {
            let row = u8::try_from(row).ok()?;
            let col = u8::try_from(col).ok()?;
            board.place_stone(Move { row, col }, stone).ok()
        })
}

/// `board.size`, or pydantic's error type and a message.
fn board_size(value: &Value) -> Result<usize, (&'static str, &'static str)> {
    const TOO_SMALL: (&str, &str) = ("greater_than_equal", "must be at least 5");
    match lax_int(value)? {
        LaxInt::Negative => Err(TOO_SMALL),
        LaxInt::NonNegative(size) if size < MIN_BOARD_SIZE => Err(TOO_SMALL),
        LaxInt::NonNegative(size) if size > MAX_BOARD_SIZE => {
            Err(("less_than_equal", "must be at most 25"))
        }
        LaxInt::NonNegative(size) => Ok(size),
    }
}

/// Every stone of the grid; `None` when a row or a cell is invalid. Reads no
/// further than the largest board: [`check_shape`] refuses a larger grid, and
/// a problem per cell of it would take a thousand times the body's memory.
fn read_stones(rows: &[Value], issues: &mut Issues) -> Option<Vec<(usize, usize, Stone)>> {
    let mut stones = Vec::new();
    let mut valid = true;
    for (row, cells) in rows.iter().enumerate().take(MAX_BOARD_SIZE) {
        let path = |tail: &[Value]| [&["board".into(), "grid".into(), json!(row)], tail].concat();
        let Value::Array(cells) = cells else {
            issues.add("list_type", &path(&[]), "expected a list of cells");
            valid = false;
            continue;
        };
        for (col, cell) in cells.iter().enumerate().take(MAX_BOARD_SIZE) {
            match lax_stone(cell) {
                Some(Stone::Empty) => {}
                Some(stone) => stones.push((row, col, stone)),
                None => {
                    issues.add("enum", &path(&[json!(col)]), "expected 0, 1 or 2");
                    valid = false;
                }
            }
        }
    }
    valid.then_some(stones)
}

/// `None`, with an issue, unless the grid has `size` rows of `size` cells.
/// Python has no such check: it ignores what lies outside the board and
/// fails with 500 on a grid that is too small.
fn check_shape(rows: &[Value], size: usize, issues: &mut Issues) -> Option<()> {
    const KIND: &str = "grid_shape";
    if rows.len() != size {
        let msg = format!("expected {size} rows, got {}", rows.len());
        issues.add(KIND, &["board".into(), "grid".into()], &msg);
        return None;
    }
    let mut valid = true;
    for (row, cells) in rows.iter().enumerate() {
        if let Some(cells) = cells.as_array().filter(|cells| cells.len() != size) {
            let msg = format!("expected {size} cells, got {}", cells.len());
            issues.add(KIND, &["board".into(), "grid".into(), json!(row)], &msg);
            valid = false;
        }
    }
    valid.then_some(())
}

/// A cell or a side: pydantic looks an `IntEnum` up by a lax integer.
fn lax_stone(value: &Value) -> Option<Stone> {
    match lax_int(value) {
        Ok(LaxInt::NonNegative(0)) => Some(Stone::Empty),
        Ok(LaxInt::NonNegative(1)) => Some(Stone::Black),
        Ok(LaxInt::NonNegative(2)) => Some(Stone::White),
        _ => None,
    }
}

/// An integer in a JSON value.
enum LaxInt {
    /// Below 0; no field takes such a value.
    Negative,
    /// 0 or more, at most `usize::MAX`.
    NonNegative(usize),
}

/// pydantic's lax integer, or its error type and a message.
fn lax_int(value: &Value) -> Result<LaxInt, (&'static str, &'static str)> {
    match value {
        Value::Bool(b) => Ok(LaxInt::NonNegative(usize::from(*b))),
        Value::Number(number) => {
            if let Some(n) = number.as_u64() {
                return Ok(LaxInt::NonNegative(
                    usize::try_from(n).unwrap_or(usize::MAX),
                ));
            }
            let float = number.as_f64().unwrap_or(f64::NAN);
            if float.fract() != 0.0 {
                return Err(("int_from_float", "expected an integer, got a fraction"));
            }
            if float < 0.0 {
                return Ok(LaxInt::Negative);
            }
            lax_usize(&toml::Value::Float(float))
                .map(LaxInt::NonNegative)
                .ok_or(("int_parsing_size", "the number is too large"))
        }
        Value::String(text) => {
            let read = |text: &str| lax_usize(&toml::Value::String(text.to_owned()));
            read(text)
                .map(LaxInt::NonNegative)
                .or_else(|| {
                    let digits = text.trim().strip_prefix('-')?;
                    // "-+5" and "--5" are not numbers.
                    let unsigned = digits.starts_with(|c: char| c.is_ascii_digit());
                    (unsigned && read(digits).is_some()).then_some(LaxInt::Negative)
                })
                .ok_or(("int_parsing", "the text is not an integer"))
        }
        Value::Null | Value::Array(_) | Value::Object(_) => {
            Err(("int_type", "expected an integer"))
        }
    }
}

/// pydantic's error type for a value that is not a lax boolean.
fn bool_issue(value: &Value) -> Option<&'static str> {
    let scalar = match value {
        Value::Bool(_) => return None,
        Value::Number(number) => match number.as_i64() {
            Some(n) => toml::Value::Integer(n),
            None => toml::Value::Float(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(text) => toml::Value::String(text.clone()),
        Value::Null | Value::Array(_) | Value::Object(_) => return Some("bool_type"),
    };
    if lax_bool(&scalar).is_some() {
        return None;
    }
    let fraction = scalar.as_float().is_some_and(|f| f.fract() != 0.0);
    Some(if fraction {
        "bool_type"
    } else {
        "bool_parsing"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issues(body: &Value) -> Vec<(&'static str, Vec<Value>)> {
        match MoveRequest::parse(Some("application/json"), body.to_string().as_bytes()) {
            Err(ApiError::InvalidBody(issues)) => {
                issues.into_iter().map(|i| (i.kind, i.loc)).collect()
            }
            other => panic!("expected an invalid body, got {other:?}"),
        }
    }

    fn with_grid(grid: &Value) -> Value {
        json!({"board": {"size": 5, "grid": grid}, "side_to_move": 1, "brain": "random"})
    }

    #[test]
    fn a_grid_must_have_the_board_s_shape() {
        let grid = |rows: usize, cols: usize| vec![vec![0; cols]; rows];
        let whole = vec![json!("body"), json!("board"), json!("grid")];
        for rows in [1, 4, 6] {
            let found = issues(&with_grid(&json!(grid(rows, 5))));
            assert_eq!(found, [("grid_shape", whole.clone())], "{rows} rows");
        }
        for cols in [0, 4, 6] {
            let mut uneven = grid(5, 5);
            uneven[1] = vec![0; cols];
            uneven[3] = vec![0; cols];
            let row = |r: usize| ("grid_shape", [whole.clone(), vec![json!(r)]].concat());
            assert_eq!(issues(&with_grid(&json!(uneven))), [row(1), row(3)]);
        }
    }

    #[test]
    fn a_huge_grid_gives_a_bounded_reply() {
        let row = vec![""; 1000];
        assert_eq!(issues(&with_grid(&json!([row]))).len(), MAX_BOARD_SIZE);
        let grid = vec![json!(null); 1000];
        assert_eq!(issues(&with_grid(&json!(grid))).len(), MAX_BOARD_SIZE);
    }

    #[test]
    fn content_types() {
        for json in [
            "application/json",
            "Application/JSON; a=b",
            "application/x.y+json",
        ] {
            assert!(is_json(json), "{json}");
        }
        for other in [
            "text/json",
            "application/a/b+json",
            "application/jsonp",
            "json",
            "",
        ] {
            assert!(!is_json(other), "{other}");
        }
    }

    #[test]
    fn the_grid_is_read_row_by_row() {
        let mut grid = vec![vec![0; 5]; 5];
        grid[1][3] = 1;
        grid[4][0] = 2;
        let body = with_grid(&json!(grid)).to_string();
        let request = MoveRequest::parse(Some("application/json"), body.as_bytes()).unwrap();
        assert_eq!(request.board.stone_count(), 2);
        assert_eq!(request.board.get(1, 3), Some(Stone::Black));
        assert_eq!(request.board.get(4, 0), Some(Stone::White));
    }

    #[test]
    fn json_errors_point_at_the_byte() {
        for (body, position) in [
            ("{", 1),
            ("{\n  \"a\": x}", 9),
            ("[1] 2", 4),
            ("\n\n[1,", 5),
        ] {
            let error = serde_json::from_str::<Value>(body).unwrap_err();
            assert_eq!(
                error_position(body.as_bytes(), &error),
                position,
                "{body:?}"
            );
        }
    }
}

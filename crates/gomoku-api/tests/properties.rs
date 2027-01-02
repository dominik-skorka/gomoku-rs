//! `POST /v1/move` with generated bodies. The seed is fixed in
//! `.cargo/config.toml`.

use std::cell::Cell;
use std::num::NonZeroUsize;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use gomoku_core::settings::Settings;
use http_body_util::BodyExt;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::{Index, select};
use serde_json::{Map, Value, json};
use tower::ServiceExt;

/// No rate limits and short searches. `minimax` and `negamax` have no time
/// limit, so they look one move ahead.
const SETTINGS: &str = r#"
[api]
max_time_limit_s = 0.02
rate_limit_default = ""
rate_limit_compute = ""

[brains.minimax]
type = "minimax"
depth = 1

[brains.negamax]
type = "negamax"
depth = 1
"#;

fn any_json() -> impl Strategy<Value = Value> {
    let scalar = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        (-3..30_i64).prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        select(vec!["1", " 2 ", "-1", "1e3", "nan", "true"]).prop_map(Value::from),
        any::<String>().prop_map(Value::from),
    ];
    scalar.prop_recursive(3, 24, 6, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..6).prop_map(Value::from),
            object(any::<String>(), inner),
        ]
    })
}

fn object(
    key: impl Strategy<Value = String>,
    value: impl Strategy<Value = Value>,
) -> impl Strategy<Value = Value> {
    vec((key, value), 0..4).prop_map(|fields| Value::Object(fields.into_iter().collect()))
}

/// A board, sometimes a full one.
fn grid() -> impl Strategy<Value = Vec<Vec<u8>>> {
    prop_oneof![4 => 5..=15_usize, 4 => 5..=25_usize, 1 => 3..=4_usize].prop_flat_map(|size| {
        let cell = prop_oneof![4 => Just(0), 1 => 1..=2_u8];
        let full = vec(vec(1..=2_u8, size), size);
        prop_oneof![19 => vec(vec(cell, size), size), 1 => full]
    })
}

/// Settings of the searches. `depth` stays small whatever its form, so that
/// the brains without a time limit answer.
fn overrides() -> impl Strategy<Value = Value> {
    let depth = select(vec![
        json!(1),
        json!("1"),
        json!(0),
        json!(-1),
        json!(null),
        json!(1000),
    ])
    .prop_map(|depth| ("depth", depth));
    let names = select(vec![
        "vcf_depth",
        "max_candidates",
        "time_limit_s",
        "lmr",
        "evaluator",
        "threats",
        "fallback",
        "opening_book",
        "type",
    ]);
    let other = (
        names,
        prop_oneof![2 => (0..12_i64).prop_map(Value::from), 1 => any_json()],
    );
    let some = vec(prop_oneof![depth, other], 1..3).prop_map(|fields| {
        let fields = fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value));
        Value::Object(fields.collect())
    });
    prop_oneof![2 => Just(json!({})), 1 => some]
}

/// What is wrong with a body.
#[derive(Debug, Clone)]
enum Damage {
    /// A field at the top or in `board` is missing or something else.
    Field(&'static str, Option<Value>),
    /// A field that does not exist.
    Unknown(String, Value),
    /// One cell or one row of the grid is something else.
    Cell(Index, Index, Value),
    Row(Index, Value),
    /// The grid lacks a row.
    NoRow(Index),
}

fn damage() -> impl Strategy<Value = Damage> {
    let fields = vec![
        "/board",
        "/side_to_move",
        "/brain",
        "/brain_overrides",
        "/win_length",
        "/board/size",
        "/board/grid",
    ];
    prop_oneof![
        (select(fields), prop::option::of(any_json()))
            .prop_map(|(field, value)| Damage::Field(field, value)),
        (any::<String>(), any_json()).prop_map(|(name, value)| Damage::Unknown(name, value)),
        (any::<Index>(), any::<Index>(), any_json())
            .prop_map(|(row, col, value)| Damage::Cell(row, col, value)),
        (any::<Index>(), any_json()).prop_map(|(row, value)| Damage::Row(row, value)),
        any::<Index>().prop_map(Damage::NoRow),
    ]
}

impl Damage {
    fn apply(self, body: &mut Value) {
        fn grid(body: &mut Value) -> &mut Vec<Value> {
            body["board"]["grid"].as_array_mut().unwrap()
        }
        match self {
            Self::Field(path, Some(value)) => *body.pointer_mut(path).unwrap() = value,
            Self::Field(path, None) => {
                let (parent, name) = path.rsplit_once('/').unwrap();
                let parent = body.pointer_mut(parent).unwrap();
                parent.as_object_mut().unwrap().shift_remove(name);
            }
            Self::Unknown(name, value) => {
                body.as_object_mut().unwrap().entry(name).or_insert(value);
            }
            Self::Cell(row, col, value) => {
                let size = grid(body).len();
                body["board"]["grid"][row.index(size)][col.index(size)] = value;
            }
            Self::Row(row, value) => {
                let size = grid(body).len();
                body["board"]["grid"][row.index(size)] = value;
            }
            Self::NoRow(row) => {
                let size = grid(body).len();
                grid(body).remove(row.index(size));
            }
        }
    }
}

/// A request that is mostly valid, one with a field damaged, or any other JSON.
fn body() -> impl Strategy<Value = Value> {
    let brains = prop_oneof![
        8 => select(vec!["random", "minimax", "negamax", "alphabeta", "threat"]),
        1 => select(vec!["alphabeta_basic", "mcts", ""]),
    ];
    let side = prop_oneof![19 => 1..=2_u8, 1 => Just(0)];
    let request = (
        grid(),
        side,
        brains,
        overrides(),
        prop::option::weighted(0.3, damage()),
    )
        .prop_map(|(grid, side, brain, overrides, damage)| {
            let mut body = json!({
                "board": {"size": grid.len(), "grid": grid},
                "side_to_move": side,
                "brain": brain,
                "brain_overrides": overrides,
                "win_length": if grid.len() < 5 { 3 } else { 5 },
            });
            if let Some(damage) = damage {
                damage.apply(&mut body);
            }
            body
        });
    prop_oneof![9 => request, 1 => any_json()]
}

/// The number that the API reads from a size or a cell: `true`, `"1"` and
/// `1.0` are 1.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Whether `reply` moves to an empty cell of the board in `body`.
fn is_legal(reply: &Value, body: &Value) -> bool {
    let coordinate = |name: &str| usize::try_from(reply["move"][name].as_u64()?).ok();
    let (Some(row), Some(col)) = (coordinate("row"), coordinate("col")) else {
        return false;
    };
    let board = body["board"].as_object().cloned().unwrap_or_else(Map::new);
    // Without a grid the board is empty, without a size it has 15 rows.
    let rows = board.get("grid").and_then(Value::as_array);
    if let Some(rows) = rows.filter(|rows| !rows.is_empty()) {
        let cell = rows.get(row).and_then(|cells| cells.get(col));
        return cell.and_then(number) == Some(0.0);
    }
    let size = board.get("size").map_or(Some(15.0), number);
    let inside = |at: usize| u8::try_from(at).is_ok_and(|at| Some(f64::from(at)) < size);
    inside(row) && inside(col)
}

#[test]
fn any_body_gives_a_legal_move_or_a_client_error() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let settings = Settings::from_toml_str(SETTINGS).unwrap();
    let app = gomoku_api::router(settings, NonZeroUsize::MIN, None).unwrap();
    let (moves, refused) = (Cell::new(0), Cell::new(0));
    // A failing case becomes a test of its own, so no file remembers it.
    let config = ProptestConfig {
        cases: 1000,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    proptest!(config, |(body in body())| {
        let request = Request::post("/v1/move")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, reply) = runtime.block_on(async {
            let response = app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            (status, response.into_body().collect().await.unwrap().to_bytes())
        });
        let reply: Value = serde_json::from_slice(&reply).unwrap();
        if status == StatusCode::OK {
            moves.set(moves.get() + 1);
            prop_assert!(is_legal(&reply, &body), "illegal move: {reply}");
        } else {
            refused.set(refused.get() + 1);
            prop_assert!(status.is_client_error(), "{status}: {reply}");
        }
    });
    assert!(moves.get() >= 300, "only {} moves", moves.get());
    assert!(refused.get() >= 200, "only {} refused", refused.get());
}

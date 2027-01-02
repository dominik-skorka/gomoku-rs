//! `POST /v1/move` against Python's replies (`api_move.json`). Its field
//! `diagnostics` is not part of this API (`contract.rs`), so it is left out.

mod common;

use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use gomoku_core::settings::Settings;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Integers above 64 bits. `serde_json` reads them as floats, so pydantic's
/// answer for a float of that size is given; the location is Python's.
const HUGE_INTEGERS: [&str; 2] = [
    "size 1000000000000000000000000000000",
    "size 1000000000000000000000000000000, no grid",
];

fn fixture() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/parity/api_move.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

async fn reply(app: &Router, case: &Value) -> (u64, Value) {
    let (body, content_type) = if let Some(raw) = case.get("raw") {
        let raw = raw.as_str().unwrap();
        let raw = raw.replace(",\"diagnostics\":false", "");
        (raw, case["content_type"].as_str())
    } else {
        let mut body = case["body"].clone();
        body.as_object_mut().unwrap().remove("diagnostics");
        (body.to_string(), Some("application/json"))
    };
    let mut request = Request::post("/v1/move");
    if let Some(content_type) = content_type {
        request = request.header(header::CONTENT_TYPE, content_type);
    }
    let request = request.body(Body::from(body)).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16().into();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

/// What Rust must answer where it differs from Python on purpose.
fn expected(case: &Value) -> (u64, Value) {
    let name = case["name"].as_str().unwrap();
    let mut status = case["status"].as_u64().unwrap();
    let mut reply = case["reply"].clone();
    if status == 500 {
        // Python fails on a grid smaller than the board.
        status = 422;
        let grid = case["body"]["board"]["grid"].as_array().unwrap();
        let size = case["body"]["board"]["size"].as_u64().unwrap();
        let wrong = |cells: &Value| cells.as_array().unwrap().len() as u64 != size;
        let mut loc = vec![json!("body"), json!("board"), json!("grid")];
        if grid.len() as u64 == size {
            loc.push(json!(grid.iter().position(wrong).unwrap()));
        }
        reply = json!({"detail": [{"loc": loc, "type": "grid_shape"}]});
    }
    if HUGE_INTEGERS.contains(&name) {
        assert_eq!(reply["detail"][0]["type"], "less_than_equal");
        reply["detail"][0]["type"] = json!("int_parsing_size");
    }
    if let Some(Value::Array(issues)) = reply.get_mut("detail") {
        issues.retain(|issue| issue["loc"][1] != "diagnostics");
    }
    if common::allow_small_board(&case["body"], &mut reply) && reply["detail"] == json!([]) {
        if case["body"]["board"].get("grid").is_none() {
            return (422, json!({"status": 422, "code": "unsupported_game"}));
        }
        // The grid of this case is 9x9, which Python does not look at.
        let loc = ["body", "board", "grid"];
        reply = json!({"detail": [{"loc": loc, "type": "grid_shape"}]});
    }
    if status == 200 {
        reply
            .as_object_mut()
            .unwrap()
            .remove("diagnostics")
            .unwrap();
        (status, reply)
    } else {
        (status, common::problem(status, &reply))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn replies_match_python() {
    let fixture = fixture();
    let settings = Settings::from_toml_str(fixture["config"].as_str().unwrap()).unwrap();
    let app = gomoku_api::router(settings, NonZeroUsize::new(2).unwrap(), None).unwrap();
    let about_diagnostics =
        |case: &&Value| case["name"].as_str().unwrap().starts_with("diagnostics ");
    let cases = fixture["cases"].as_array().unwrap().iter();
    let cases: Vec<_> = cases.filter(|case| !about_diagnostics(case)).collect();
    assert!(cases.len() > 300, "{} cases", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let (status, mut reply) = reply(&app, case).await;
        // Only Rust says what a move was played with (`server.rs`).
        for field in ["settings", "engine"] {
            let value = reply.as_object_mut().unwrap().remove(field);
            assert_eq!(value.is_some(), status == 200, "{}: {field}", case["name"]);
        }
        if status != 200 {
            reply = common::without_texts(reply, &case["reply"]);
        }
        let actual = (status, reply);
        let expected = expected(case);
        if actual != expected {
            failures.push(format!(
                "{}\n  expected {} {}\n  actual   {} {}",
                case["name"], expected.0, expected.1, actual.0, actual.1
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

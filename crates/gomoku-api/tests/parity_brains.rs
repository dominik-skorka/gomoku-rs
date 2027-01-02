//! `GET /v1/brains` and `GET /v1/brains/{name}/settings` against Python's
//! replies (`api_brains.json`). That file is older than the time limit of
//! `minimax` and `negamax`, which `search_timeout.json` has.

mod common;

use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;

use axum::body::Body;
use axum::http::Request;
use gomoku_core::settings::Settings;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Python's advice on its own threads, at the end of the description of
/// `probe_threads`. It does not apply to Rust.
const PYTHON_THREADS: &str = "  Only a free-threaded Python (python3.14t) runs them truly in \
                              parallel; with the GIL, keep 1.";

fn fixture(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/parity")
        .join(file);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

async fn get(config: &str, path: &str) -> (u64, String) {
    let settings = Settings::from_toml_str(config).unwrap();
    let app = gomoku_api::router(settings, NonZeroUsize::MIN, None).unwrap();
    let request = Request::get(path).body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status().as_u16().into();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

/// Adds the time limit of `minimax` and `negamax` to a reply from before it.
fn add_time_limit(reply: &mut Value, cap: &Value, newer: &Value) {
    let brains = reply.get_mut("brains").and_then(Value::as_array_mut);
    for brain in brains.into_iter().flatten() {
        let Some(schema) = newer[brain["name"].as_str().unwrap()].as_str() else {
            continue;
        };
        let schema: Value = serde_json::from_str(schema).unwrap();
        let mut older = schema.clone();
        let settings = older["properties"].as_object_mut().unwrap();
        assert!(settings.shift_remove("time_limit_s").is_some());
        assert_eq!(brain["settings_schema"].to_string(), older.to_string());
        brain["settings_schema"] = schema;
    }
    if ["minimax", "negamax"].contains(&reply["type"].as_str().unwrap_or_default()) {
        let settings = reply["settings"].as_object_mut().unwrap();
        settings.insert("time_limit_s".to_owned(), json!(cap.as_f64().unwrap()));
    }
}

/// What Rust must answer: Python's reply without `mcts` (not ported).
fn expected(case: &Value, newer: &Value) -> (u64, Value) {
    let text = case["text"].as_str().unwrap().replace(PYTHON_THREADS, "");
    let mut reply: Value = serde_json::from_str(&text).unwrap();
    add_time_limit(&mut reply, &case["cap"], newer);
    if let Some(Value::Array(brains)) = reply.get_mut("brains") {
        brains.retain(|brain| brain["name"] != "mcts");
    }
    let status = case["status"].as_u64().unwrap();
    if status != 200 {
        reply = common::problem(status, &reply);
    }
    (status, reply)
}

#[tokio::test]
async fn replies_match_python() {
    let newer = &fixture("search_timeout.json")["schemas"];
    let fixture = fixture("api_brains.json");
    let config = fixture["config"].as_str().unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 60, "{} cases", cases.len());
    for case in cases {
        let cap = format!("max_time_limit_s = {}", case["cap"]);
        let config = config.replace("max_time_limit_s = 600", &cap);
        let path = case["path"].as_str().unwrap();
        let (status, text) = get(&config, path).await;
        for name in ["defence_policy", "top_candidates", "opening_book"] {
            assert!(!text.contains(name), "{path} shows {name}");
        }
        let mut actual: Value = serde_json::from_str(&text).unwrap();
        if path == "/v1/brains/mcts/settings" {
            assert_eq!((status, &actual["code"]), (404, &json!("unknown_brain")));
            continue;
        }
        if path == "/v1/brains" {
            // Python has no such brain (`contract.rs`).
            let brains = actual["brains"].as_array_mut().unwrap();
            assert_eq!(brains.pop().unwrap()["name"], "tictactoe");
        }
        let (expected_status, expected) = expected(case, newer);
        assert_eq!(status, expected_status, "{path}, {cap}");
        if status != 200 {
            assert_eq!(
                common::without_texts(actual, &json!({})),
                expected,
                "{path}, {cap}"
            );
            continue;
        }
        // Only Rust says which engine answers (`server.rs`).
        let engine = actual.as_object_mut().unwrap().shift_remove("engine");
        let has_settings = path.ends_with("/settings");
        assert_eq!(engine.is_some(), has_settings, "{path}, {cap}");
        // As text: the order of the settings is the order in the form.
        assert_eq!(actual.to_string(), expected.to_string(), "{path}, {cap}");
    }
}

//! `GET /v1/brains` and `GET /v1/brains/{name}/settings` against Python's
//! replies (`api_brains.json`).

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

fn fixture() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/parity/api_brains.json");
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

/// The reply without the text for people of an invalid alias.
fn without_message(mut reply: Value) -> Value {
    if reply["detail"]["error"] == "brain_resolution_failed" {
        let message = reply["detail"].as_object_mut().unwrap().remove("message");
        assert!(message.is_some_and(|text| text.is_string()));
    }
    reply
}

/// What Rust must answer: Python's reply without `mcts` (not ported).
fn expected(case: &Value) -> (u64, Value) {
    let text = case["text"].as_str().unwrap().replace(PYTHON_THREADS, "");
    let mut reply: Value = serde_json::from_str(&text).unwrap();
    if let Some(Value::Array(brains)) = reply.get_mut("brains") {
        brains.retain(|brain| brain["name"] != "mcts");
    }
    if let Some(Value::Array(available)) = reply.pointer_mut("/detail/available") {
        available.retain(|name| name != "mcts");
    }
    (case["status"].as_u64().unwrap(), without_message(reply))
}

#[tokio::test]
async fn replies_match_python() {
    let fixture = fixture();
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
        let mut actual = without_message(serde_json::from_str(&text).unwrap());
        if path == "/v1/brains/mcts/settings" {
            assert_eq!((status, &actual["detail"]["name"]), (404, &json!("mcts")));
            continue;
        }
        let (expected_status, expected) = expected(case);
        assert_eq!(status, expected_status, "{path}, {cap}");
        // Only Rust says which engine answers (`server.rs`).
        let engine = actual.as_object_mut().unwrap().shift_remove("engine");
        let has_settings = path.ends_with("/settings") && status == 200;
        assert_eq!(engine.is_some(), has_settings, "{path}, {cap}");
        // As text: the order of the settings is the order in the form.
        assert_eq!(actual.to_string(), expected.to_string(), "{path}, {cap}");
    }
}

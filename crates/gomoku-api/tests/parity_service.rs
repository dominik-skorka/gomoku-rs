//! Rate limits, CORS, versions, `POST /v1/evaluate` and the `OpenAPI`
//! document against Python's replies (`api_service.json`).

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request};
use gomoku_core::settings::Settings;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn fixture() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/parity/api_service.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// A server with the `[api]` table `api`.
fn app(api: &Value) -> Router {
    // JSON strings and lists of strings are TOML too.
    let entries = api.as_object().unwrap().iter();
    let lines: Vec<_> = entries
        .map(|(key, value)| format!("{key} = {value}"))
        .collect();
    let settings = Settings::from_toml_str(&format!("[api]\n{}\n", lines.join("\n"))).unwrap();
    gomoku_api::router(settings, NonZeroUsize::MIN, None).unwrap()
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Value,
}

async fn send(app: &Router, case: &Value) -> Reply {
    let mut request = Request::builder()
        .method(case["method"].as_str().unwrap())
        .uri(case["path"].as_str().unwrap());
    for (name, value) in case["headers"].as_object().into_iter().flatten() {
        request = request.header(name, value.as_str().unwrap());
    }
    let mut body = String::new();
    if let Some(json) = case.get("body") {
        request = request.header("content-type", "application/json");
        body = json.to_string();
    }
    let request = request.body(Body::from(body)).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    Reply {
        status: parts.status.as_u16(),
        headers: parts.headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    }
}

/// The items of a header that holds a list, in lower case.
fn items(value: &str) -> BTreeSet<String> {
    let item = |text: &str| text.trim().to_ascii_lowercase();
    value
        .split(',')
        .map(item)
        .filter(|item| !item.is_empty())
        .collect()
}

fn header<'h>(headers: &'h HeaderMap, name: &str) -> Option<&'h str> {
    headers.get(name).map(|value| value.to_str().unwrap())
}

fn check_headers(case: &Value, reply: &Reply, context: &str) {
    let python = case["reply_headers"].as_object().unwrap();
    let value = |name: &str| python.get(name).map(|value| value.as_str().unwrap());
    for name in [
        "api-version",
        "deprecation",
        "sunset",
        "link",
        "access-control-allow-origin",
        "access-control-allow-headers",
        "access-control-max-age",
    ] {
        assert_eq!(
            header(&reply.headers, name),
            value(name),
            "{context}: {name}"
        );
    }
    let retry = (reply.status == 429).then_some("60");
    assert_eq!(header(&reply.headers, "retry-after"), retry, "{context}");

    // Python lists every method, Rust repeats the one asked for.
    let methods = header(&reply.headers, "access-control-allow-methods");
    let requested = case["headers"].get("access-control-request-method");
    let allowed = value("access-control-allow-methods").map(items);
    assert_eq!(methods.is_some(), allowed.is_some(), "{context}: methods");
    if let (Some(methods), Some(allowed)) = (methods, allowed) {
        assert_eq!(Some(methods), requested.and_then(Value::as_str));
        assert!(allowed.is_superset(&items(methods)), "{context}: {methods}");
    }
    // Without an `Origin` nobody reads these two; only Rust sends them.
    if case["headers"].get("origin").is_some() {
        let name = "access-control-allow-credentials";
        assert_eq!(header(&reply.headers, name), value(name), "{context}");
        let name = "access-control-expose-headers";
        let actual = header(&reply.headers, name).map(items);
        assert_eq!(actual, value(name).map(items), "{context}");
    }
    // Rust varies by the headers of a preflight in every reply.
    let vary = header(&reply.headers, "vary").map(items);
    assert_eq!(vary.is_some(), value("vary").is_some(), "{context}: vary");
    assert!(vary.is_none_or(|vary| vary.contains("origin")), "{context}");
}

#[tokio::test]
async fn replies_match_python() {
    let fixture = fixture();
    let scenarios = fixture["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 26, "{} scenarios", scenarios.len());
    for scenario in scenarios {
        let app = app(&scenario["api"]);
        let name = scenario["name"].as_str().unwrap();
        for (index, case) in scenario["requests"].as_array().unwrap().iter().enumerate() {
            let path = case["path"].as_str().unwrap();
            let context = format!("{name}, request {index}: {} {path}", case["method"]);
            let reply = send(&app, case).await;
            // A refused preflight lacks `Access-Control-Allow-Origin`, which
            // is what the browser reads. Its status is 400 only in Python.
            let refused = case["method"] == "OPTIONS" && case["status"] == 400;
            // Python sends a path with an extra `/` to the one without.
            let redirected = case["status"] == 307;
            let status = if refused {
                json!(200)
            } else if redirected {
                assert_eq!(reply.body["code"], "not_found", "{context}");
                json!(404)
            } else {
                case["status"].clone()
            };
            assert_eq!(json!(reply.status), status, "{context}: {}", reply.body);
            check_headers(case, &reply, &context);
            // Compared in `parity_brains.rs` and below.
            let elsewhere = ["/v1/brains", "/v1/openapi.json"].contains(&path);
            if redirected || (reply.status == 200 && elsewhere) {
                continue;
            }
            if reply.status >= 400 {
                let mut python = case["reply"].clone();
                common::allow_small_board(&case["body"], &mut python);
                let expected = common::problem(reply.status.into(), &python);
                let actual = common::without_texts(reply.body, &case["reply"]);
                assert_eq!(actual, expected, "{context}");
                continue;
            }
            let mut body = reply.body;
            // Only Rust says what plays (`server.rs`).
            let added: &[&str] = match path {
                _ if reply.status != 200 => &[],
                "/v1/move" => &["settings", "engine"],
                _ if path.ends_with("/settings") => &["engine"],
                _ => &[],
            };
            for &field in added {
                assert!(body.as_object_mut().unwrap().remove(field).is_some());
            }
            // Younger than the fixture; `parity_brains.rs` checks it.
            if path == "/v1/brains/negamax/settings" && reply.status == 200 {
                let settings = body["settings"].as_object_mut().unwrap();
                assert!(settings.remove("time_limit_s").is_some());
            }
            let mut expected = case["reply"].clone();
            match path {
                "/v1/move" if reply.status == 200 => {
                    assert!(
                        expected
                            .as_object_mut()
                            .unwrap()
                            .remove("diagnostics")
                            .is_some()
                    );
                }
                // This contract is not Python's, so it has a date of its own.
                "/v1" => expected["released"] = body["released"].clone(),
                "/versions" => {
                    let released = &body["versions"][0]["released"];
                    expected["versions"][0]["released"] = released.clone();
                }
                _ => {}
            }
            assert_eq!(body, expected, "{context}");
        }
    }
}

/// Whether the server has the endpoint `method` `path`.
async fn is_served(app: &Router, method: &str, path: &str) -> bool {
    let path = path.replace("{name}", "random").replace("{game_id}", "1");
    let method = method.to_ascii_uppercase();
    let reply = send(app, &json!({"method": method, "path": path})).await;
    ![404, 405].contains(&reply.status)
}

#[tokio::test]
async fn the_openapi_document_describes_the_endpoints_served() {
    let app = app(&json!({}));
    let request = json!({"method": "GET", "path": "/v1/openapi.json"});
    let document = send(&app, &request).await;
    assert_eq!(document.headers["content-type"], "application/json");
    let document = document.body;

    let fixture = fixture();
    let mut requests = fixture["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|scenario| scenario["requests"].as_array().unwrap());
    let is_document = |case: &&Value| case["path"] == request["path"] && case["status"] == 200;
    let python = &requests.find(is_document).unwrap()["reply"];

    // Every endpoint of Python is in the document exactly if it is served.
    let mut found = 0;
    for (path, methods) in python["paths"].as_object().unwrap() {
        for method in methods.as_object().unwrap().keys() {
            let documented = !document["paths"][path][method].is_null();
            assert_eq!(is_served(&app, method, path).await, documented, "{path}");
            found += usize::from(documented);
        }
    }
    assert_eq!(found, 5);
}

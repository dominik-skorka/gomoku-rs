//! The API versions. There is only `v1`, neither deprecated nor retired.

use axum::Json;
use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// The API version that answered.
pub const HEADER: HeaderName = HeaderName::from_static("api-version");

/// The `OpenAPI` document of `v1`, for the endpoints this server has.
const OPENAPI: &str = include_str!("openapi.json");

/// `GET /versions`.
pub async fn list() -> Json<Value> {
    Json(json!({"latest": "v1", "versions": [v1()]}))
}

/// `GET /v1`.
pub async fn home() -> Json<Value> {
    Json(v1())
}

/// `GET /v1/openapi.json`.
pub async fn openapi() -> Response {
    let json = HeaderValue::from_static("application/json");
    ([(header::CONTENT_TYPE, json)], OPENAPI).into_response()
}

fn v1() -> Value {
    json!({
        "version": "v1",
        "path": "/v1",
        "openapi": "/v1/openapi.json",
        "status": "stable",
        // The date of Python's v1, which this server is compatible with.
        "released": "2026-05-01",
        "deprecated": null,
        "sunset": null,
        "successor": null,
    })
}

/// Middleware: names the version in every reply under `/v1`, errors
/// included.
pub async fn mark(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let versioned = path == "/v1" || path.starts_with("/v1/");
    let mut response = next.run(request).await;
    if versioned {
        let version = HeaderValue::from_static("v1");
        response.headers_mut().insert(HEADER, version);
    }
    response
}

/// The version in a `path` such as `/v9/brains`, if this server does not
/// have it.
pub fn unknown(path: &str) -> Option<&str> {
    let version = path.strip_prefix('/')?.split('/').next()?;
    let digits = version.strip_prefix('v')?;
    let number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    (number && !digits.starts_with('0') && version != "v1").then_some(version)
}

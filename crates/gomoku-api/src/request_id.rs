//! The `X-Request-ID` header of every reply.

use std::hash::{BuildHasher, RandomState};

use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

/// The id of a request, for finding it in logs.
pub const HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Longest client value that is echoed whole, in characters.
const MAX_LENGTH: usize = 64;

/// Middleware: replies with the client's request id, trimmed and cut to
/// [`MAX_LENGTH`], or with a new one.
pub async fn echo(request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(HEADER)
        .and_then(client_id)
        .unwrap_or_else(new_id);
    let mut response = next.run(request).await;
    response.headers_mut().insert(HEADER, id);
    response
}

/// The client's id; `None` when it is blank or not ASCII text.
fn client_id(value: &HeaderValue) -> Option<HeaderValue> {
    let text = value.to_str().ok()?.trim();
    // Visible ASCII, so bytes are characters.
    let id = text.get(..MAX_LENGTH).unwrap_or(text);
    (!id.is_empty()).then(|| HeaderValue::from_str(id).ok())?
}

/// 32 hexadecimal digits. Random enough to tell requests apart in a log
/// (the hasher's keys are random); not a secret.
fn new_id() -> HeaderValue {
    let [high, low] = [0, 1].map(|half: u8| RandomState::new().hash_one(half));
    HeaderValue::from_str(&format!("{high:016x}{low:016x}"))
        .expect("hexadecimal digits are a valid header value")
}

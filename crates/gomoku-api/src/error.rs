//! Failed requests as HTTP responses: problem details of RFC 9457.

use std::fmt::Write;

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;

/// The content type of every error.
const PROBLEM: HeaderValue = HeaderValue::from_static("application/problem+json");

/// One problem of a request body.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InvalidField {
    /// Where: a JSON Pointer (RFC 6901) as a URI fragment, e.g.
    /// `#/board/size`; `#` is the whole body.
    pub pointer: String,
    /// What is wrong, for a program: pydantic's error type, e.g.
    /// `greater_than_equal`.
    pub code: &'static str,
    /// What is wrong, for a person.
    pub detail: String,
}

impl InvalidField {
    /// The problem `code` at `path`: names of fields and indices of lists.
    pub fn new(code: &'static str, path: &[Value], detail: &str) -> Self {
        let mut pointer = "#".to_owned();
        for step in path {
            pointer.push('/');
            match step {
                Value::String(name) => push_escaped(&mut pointer, name),
                index => pointer.push_str(&index.to_string()),
            }
        }
        Self {
            pointer,
            code,
            detail: detail.to_owned(),
        }
    }
}

/// Adds the name of a field: `~` and `/` as RFC 6901 writes them, and what a
/// URI fragment cannot hold as `%XX`.
fn push_escaped(pointer: &mut String, name: &str) {
    for byte in name.bytes() {
        match byte {
            b'~' => pointer.push_str("~0"),
            b'/' => pointer.push_str("~1"),
            byte if byte.is_ascii_alphanumeric() || b"-._!$&'()*+,;=:@?".contains(&byte) => {
                pointer.push(char::from(byte));
            }
            byte => {
                let _ = write!(pointer, "%{byte:02X}"); // cannot fail
            }
        }
    }
}

/// Why a request failed. The text is the `detail` of the reply.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApiError {
    /// The server has no such path.
    #[error("there is nothing at this path")]
    NotFound,
    /// The path does not take this HTTP method.
    #[error("this path does not accept the method of the request")]
    MethodNotAllowed,
    /// The path starts with an API version that is not served.
    #[error("API version {0} is not served, only v1 is; GET /versions lists the versions")]
    UnsupportedVersion(String),
    /// The body does not describe a request.
    #[error("the request body is not valid; errors lists what is wrong")]
    InvalidBody(Vec<InvalidField>),
    /// The body is larger than the server reads.
    #[error("the request body is too large")]
    BodyTooLarge,
    /// `side_to_move` is 0.
    #[error("side_to_move must be 1 (black) or 2 (white)")]
    InvalidSideToMove,
    /// The board has no empty cell.
    #[error("no legal moves available")]
    BoardFull,
    /// The brain, or the static score, is not made for this game.
    #[error("{player} does not play {win_length} in a row on a {size}x{size} board")]
    UnsupportedGame {
        /// Who was to play.
        player: String,
        /// The side of the board.
        size: usize,
        /// The stones in a row that win.
        win_length: usize,
    },
    /// No brain has this name.
    #[error("unknown brain {name:?}")]
    UnknownBrain {
        /// The requested name.
        name: String,
        /// The names a request may use, sorted.
        available: Vec<String>,
    },
    /// The `gomoku.toml` alias itself is invalid.
    #[error("{0}")]
    BrainResolution(String),
    /// The request's `brain_overrides` are invalid.
    #[error("{message}")]
    InvalidOverrides {
        /// The first setting that is, as a dotted path.
        field: String,
        /// What is wrong with it.
        message: String,
    },
    /// Overrides that change settings only the server may choose (dotted
    /// paths).
    #[error("server-only settings cannot be overridden: {}", .0.join(", "))]
    ServerOnly(Vec<String>),
    /// The client has sent more requests than this limit allows.
    #[error("too many requests, the limit is {0}")]
    RateLimited(String),
    /// No place for a search got free in time.
    #[error("too many searches are running, try again")]
    ServerBusy,
    /// The search failed; the cause is in the server's log.
    #[error("the search failed")]
    Internal,
}

/// The body of an error. It has no `type`, which stands for `about:blank`:
/// `title` is the phrase of the status, and `code` tells the errors apart.
#[derive(Debug, Serialize)]
struct Problem {
    title: &'static str,
    status: u16,
    detail: String,
    code: &'static str,
    /// Of `invalid_body`.
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<Vec<InvalidField>>,
    /// Of `invalid_brain_overrides`: the settings, as dotted paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    fields: Option<Vec<String>>,
    /// Of `unknown_brain`.
    #[serde(skip_serializing_if = "Option::is_none")]
    available: Option<Vec<String>>,
}

impl ApiError {
    /// The status and the `code`.
    fn kind(&self) -> (StatusCode, &'static str) {
        const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
        match self {
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::MethodNotAllowed => (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            Self::UnsupportedVersion(_) => (StatusCode::NOT_FOUND, "unsupported_version"),
            Self::InvalidBody(_) => (INVALID, "invalid_body"),
            Self::BodyTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large"),
            Self::InvalidSideToMove => (INVALID, "invalid_side_to_move"),
            Self::BoardFull => (INVALID, "board_full"),
            Self::UnsupportedGame { .. } => (INVALID, "unsupported_game"),
            Self::UnknownBrain { .. } => (StatusCode::NOT_FOUND, "unknown_brain"),
            Self::BrainResolution(_) => (INVALID, "brain_resolution_failed"),
            Self::InvalidOverrides { .. } | Self::ServerOnly(_) => {
                (INVALID, "invalid_brain_overrides")
            }
            Self::RateLimited(_) => (StatusCode::TOO_MANY_REQUESTS, "rate_limit_exceeded"),
            Self::ServerBusy => (StatusCode::TOO_MANY_REQUESTS, "server_busy"),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = self.kind();
        // Seconds, as in Python: the same for every rate limit.
        let wait = match self {
            Self::RateLimited(_) => Some("60"),
            Self::ServerBusy => Some("5"),
            _ => None,
        };
        let mut problem = Problem {
            title: status.canonical_reason().unwrap_or_default(),
            status: status.as_u16(),
            detail: self.to_string(),
            code,
            errors: None,
            fields: None,
            available: None,
        };
        match self {
            Self::InvalidBody(errors) => problem.errors = Some(errors),
            Self::InvalidOverrides { field, .. } => problem.fields = Some(vec![field]),
            Self::ServerOnly(fields) => problem.fields = Some(fields),
            Self::UnknownBrain { available, .. } => problem.available = Some(available),
            _ => {}
        }
        let mut response = (status, Json(problem)).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, PROBLEM);
        if let Some(wait) = wait {
            headers.insert(header::RETRY_AFTER, HeaderValue::from_static(wait));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt;
    use serde_json::json;

    use super::*;

    #[test]
    fn pointers_are_uri_fragments() {
        for (path, pointer) in [
            (vec![], "#"),
            (
                vec![json!("board"), json!("grid"), json!(3)],
                "#/board/grid/3",
            ),
            (vec![json!("a/b~c")], "#/a~1b~0c"),
            (vec![json!("50% ż#")], "#/50%25%20%C5%BC%23"),
            (vec![json!("")], "#/"),
        ] {
            assert_eq!(InvalidField::new("missing", &path, "").pointer, pointer);
        }
    }

    /// No request can cause this one, so `tests/contract.rs` cannot check it.
    #[tokio::test]
    async fn a_failed_search_is_a_problem_too() {
        let response = ApiError::Internal.into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.headers()[header::CONTENT_TYPE], PROBLEM);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let expected = json!({
            "title": "Internal Server Error",
            "status": 500,
            "detail": "the search failed",
            "code": "internal_error",
        });
        assert_eq!(body, expected);
    }
}

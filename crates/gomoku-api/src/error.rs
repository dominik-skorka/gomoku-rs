//! Failed requests as HTTP responses.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};

/// One problem of a request body, as `FastAPI` reports it. Python also sends
/// the offending `input` and, for some types, `ctx`; both are left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    /// pydantic's error type, e.g. `greater_than_equal`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// Where: `"body"`, then field names and list indices.
    pub loc: Vec<Value>,
    /// Explanation for a person; the text differs from pydantic's.
    pub msg: String,
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApiError {
    /// The body does not describe a request.
    #[error("invalid request body")]
    InvalidBody(Vec<Issue>),
    /// The body is larger than the server reads.
    #[error("request body too large")]
    BodyTooLarge,
    /// `side_to_move` is 0.
    #[error("side_to_move must be 1 (black) or 2 (white)")]
    InvalidSideToMove,
    /// The board has no empty cell.
    #[error("no legal moves available")]
    BoardFull,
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
    /// The answer to a client that asked whether settings are valid: the
    /// error of a move with them, and which settings it is about.
    #[error("{0}")]
    SettingsRefused(Box<Self>),
    /// The client has sent more requests than this limit allows.
    #[error("more than {0}")]
    RateLimited(String),
    /// No place for a search got free in time.
    #[error("too many searches are running, try again")]
    ServerBusy,
    /// The search failed; the cause is in the server's log.
    #[error("Internal Server Error")]
    Internal,
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            Self::SettingsRefused(error) => error.status(),
            Self::UnknownBrain { .. } => StatusCode::NOT_FOUND,
            Self::BodyTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited(_) | Self::ServerBusy => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }

    fn detail(&self) -> Value {
        let coded = |code: &str| json!({"error": code, "message": self.to_string()});
        match self {
            Self::InvalidBody(issues) => json!(issues),
            Self::BodyTooLarge | Self::Internal => json!(self.to_string()),
            Self::InvalidSideToMove => coded("invalid_side_to_move"),
            Self::BoardFull => coded("board_full"),
            Self::UnknownBrain { name, available } => {
                json!({"error": "unknown_brain", "name": name, "available": available})
            }
            Self::BrainResolution(_) => coded("brain_resolution_failed"),
            Self::InvalidOverrides { .. } => coded("invalid_brain_overrides"),
            Self::ServerOnly(settings) => {
                let mut detail = coded("invalid_brain_overrides");
                detail["server_only"] = json!(settings);
                detail
            }
            Self::SettingsRefused(error) => {
                let mut detail = error.detail();
                match &**error {
                    Self::InvalidOverrides { field, .. } => detail["fields"] = json!([field]),
                    Self::ServerOnly(settings) => detail["fields"] = json!(settings),
                    _ => {}
                }
                detail
            }
            Self::ServerBusy => coded("server_busy"),
            Self::RateLimited(limit) => json!({"error": "rate_limit_exceeded", "limit": limit}),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.status(), Json(json!({"detail": self.detail()}))).into_response();
        // Seconds, as in Python: the same for every rate limit.
        let wait = match self {
            Self::RateLimited(_) => "60",
            Self::ServerBusy => "5",
            _ => return response,
        };
        let wait = HeaderValue::from_static(wait);
        response.headers_mut().insert(header::RETRY_AFTER, wait);
        response
    }
}

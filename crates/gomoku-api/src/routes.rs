//! The endpoints.

use std::num::NonZeroUsize;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use gomoku_core::Move;
use gomoku_core::settings::Settings;
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

use crate::error::ApiError;
use crate::request::MoveRequest;
use crate::{brains, request_id};

/// Largest request body in bytes. A full 25x25 board, indented and with
/// Python's list of occupied cells, takes less than a third of it.
const MAX_BODY: usize = 256 * 1024;

/// What every request shares.
#[derive(Debug, Clone)]
struct AppState {
    settings: Arc<Settings>,
    /// One permit per search that may run at the same time.
    searches: Arc<Semaphore>,
}

/// The reply to `POST /v1/move`.
#[derive(Debug, Serialize)]
struct MoveReply {
    #[serde(rename = "move")]
    mv: Move,
    /// The brain's type, also when the request named an alias.
    brain: &'static str,
    /// Always null: move diagnostics are not ported.
    diagnostics: Option<Value>,
}

/// The reply to `GET /v1/brains`.
#[derive(Debug, Serialize)]
struct BrainsReply {
    brains: Vec<BrainInfo>,
}

#[derive(Debug, Serialize)]
struct BrainInfo {
    name: &'static str,
    /// JSON Schema, from which a client can build a form.
    settings_schema: Value,
}

/// The reply to `GET /v1/brains/{name}/settings`.
#[derive(Debug, Serialize)]
struct BrainSettingsReply {
    name: String,
    /// The brain's type, also when `name` is an alias.
    #[serde(rename = "type")]
    brain_type: &'static str,
    settings: Map<String, Value>,
}

/// The API with `settings` from `gomoku.toml`. At most `parallel_searches`
/// moves are searched at the same time; further requests wait their turn,
/// and a search's time limit starts when the search does.
///
/// # Examples
///
/// ```no_run
/// # async fn serve() -> std::io::Result<()> {
/// use std::num::NonZeroUsize;
///
/// use gomoku_core::settings::Settings;
///
/// let app = gomoku_api::router(Settings::default(), NonZeroUsize::MIN);
/// let listener = tokio::net::TcpListener::bind("127.0.0.1:8000").await?;
/// axum::serve(listener, app).await
/// # }
/// ```
pub fn router(settings: Settings, parallel_searches: NonZeroUsize) -> Router {
    let permits = parallel_searches.get().min(Semaphore::MAX_PERMITS);
    Router::new()
        .route("/healthz", get(async || Json(json!({"status": "ok"}))))
        .route("/v1/move", post(choose_move))
        .route("/v1/brains", get(list_brains))
        .route("/v1/brains/{name}/settings", get(brain_settings))
        .fallback(async || detail(StatusCode::NOT_FOUND, "Not Found"))
        .method_not_allowed_fallback(async || {
            detail(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed")
        })
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn(request_id::echo))
        .with_state(AppState {
            settings: Arc::new(settings),
            searches: Arc::new(Semaphore::new(permits)),
        })
}

fn detail(status: StatusCode, text: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"detail": text})))
}

async fn list_brains() -> Json<BrainsReply> {
    let brains = brains::schemas()
        .map(|(name, settings_schema)| BrainInfo {
            name,
            settings_schema,
        })
        .collect();
    Json(BrainsReply { brains })
}

async fn brain_settings(
    State(state): State<AppState>,
    name: Result<Path<String>, PathRejection>,
) -> Response {
    // Not UTF-8, so no brain has that name.
    let Ok(Path(name)) = name else {
        return detail(StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    brains::effective_settings(
        &name,
        &state.settings.brains,
        state.settings.api.max_time_limit_s,
    )
    .map(|(brain_type, settings)| {
        Json(BrainSettingsReply {
            name,
            brain_type,
            settings,
        })
    })
    .into_response()
}

async fn choose_move(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<MoveReply>, ApiError> {
    let body = body.map_err(|_| ApiError::BodyTooLarge)?;
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    let request = MoveRequest::parse(content_type, &body)?;
    let spec = brains::select(
        &request.brain,
        &request.overrides,
        &state.settings.brains,
        state.settings.api.max_time_limit_s,
    )?;

    let permit = state
        .searches
        .acquire_owned()
        .await
        .expect("the semaphore is never closed");
    let search = tokio::task::spawn_blocking(move || {
        // Held by the search, not by the request: a client that goes away
        // does not stop the search, so its slot stays taken.
        let _permit = permit;
        spec.build(None)
            .get_move(&request.board, request.side_to_move)
    });
    match search.await {
        Ok(mv) => Ok(Json(MoveReply {
            mv,
            brain: spec.brain_type(),
            diagnostics: None,
        })),
        Err(error) => {
            eprintln!(
                "gomoku-api: the search of brain {:?} failed: {error}",
                request.brain
            );
            Err(ApiError::Internal)
        }
    }
}

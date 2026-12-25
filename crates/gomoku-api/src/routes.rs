//! The endpoints.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router, middleware};
use gomoku_brain::evaluate::{PatternWeights, evaluate};
use gomoku_core::Move;
use gomoku_core::settings::{Settings, SettingsError};
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::ApiError;
use crate::proxies::TrustedProxies;
use crate::rate_limit::{self, Client, Limit, RateLimiter};
use crate::request::{EvaluateRequest, MoveRequest, SettingsRequest};
use crate::{brains, cors, request_id, versions};

/// Largest request body in bytes. A full 25x25 board, indented and with
/// Python's list of occupied cells, takes less than a third of it.
const MAX_BODY: usize = 256 * 1024;

/// How much longer than the time limit a request waits for a place.
const WAIT_MARGIN: Duration = Duration::from_secs(1);

/// What every request shares.
#[derive(Debug, Clone)]
struct AppState {
    settings: Arc<Settings>,
    engine: Engine,
    /// One permit per search that may run at the same time.
    searches: Arc<Semaphore>,
    /// `[api] rate_limit_compute`.
    move_limit: Arc<RateLimiter>,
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
    /// What the move was played with: after the request's overrides and the
    /// time cap, without the settings only the server may choose.
    settings: Map<String, Value>,
    engine: Engine,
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

/// The reply to `GET` and `POST /v1/brains/{name}/settings`.
#[derive(Debug, Serialize)]
struct BrainSettingsReply {
    name: String,
    /// The brain's type, also when `name` is an alias.
    #[serde(rename = "type")]
    brain_type: &'static str,
    settings: Map<String, Value>,
    engine: Engine,
}

/// Which program answers. Python's API has brains of the same names, and the
/// commit gives their settings a meaning.
#[derive(Debug, Clone, Serialize)]
struct Engine {
    name: &'static str,
    version: &'static str,
    /// The commit, or `unknown`.
    revision: String,
}

impl Engine {
    fn new(revision: Option<&str>) -> Self {
        Self {
            name: "gomoku-rs",
            version: env!("CARGO_PKG_VERSION"),
            revision: revision
                .filter(|text| !text.is_empty())
                .unwrap_or("unknown")
                .to_owned(),
        }
    }
}

/// The reply to `POST /v1/evaluate`.
#[derive(Debug, Serialize)]
struct EvaluateReply {
    /// Higher is better for the side to move. Python sends a float.
    score: f64,
}

/// The API with `settings` from `gomoku.toml`. At most `parallel_searches`
/// moves are searched at the same time, unless `[api] max_parallel_searches`
/// says otherwise; further requests wait their turn, and get a 429 if it does
/// not come soon after the time limit of a search. That limit starts when the
/// search does. `revision` is the
/// commit the server was built from, if known; clients see it with the
/// settings of a brain.
///
/// Requests are limited per client address, which the server must pass on
/// with `into_make_service_with_connect_info`, as below. Without it all
/// clients share the limits.
///
/// # Errors
///
/// [`SettingsError::Invalid`] when a rate limit, a CORS origin or a trusted
/// proxy of `[api]` is not one.
///
/// # Examples
///
/// ```no_run
/// # async fn serve() -> Result<(), Box<dyn std::error::Error>> {
/// use std::net::SocketAddr;
/// use std::num::NonZeroUsize;
///
/// use gomoku_core::settings::Settings;
///
/// let app = gomoku_api::router(Settings::default(), NonZeroUsize::MIN, None)?;
/// let app = app.into_make_service_with_connect_info::<SocketAddr>();
/// let listener = tokio::net::TcpListener::bind("127.0.0.1:8000").await?;
/// axum::serve(listener, app).await?;
/// # Ok(())
/// # }
/// ```
pub fn router(
    settings: Settings,
    parallel_searches: NonZeroUsize,
    revision: Option<&str>,
) -> Result<Router, SettingsError> {
    let api = &settings.api;
    let default_limits = limits("api.rate_limit_default", &api.rate_limit_default)?;
    let move_limits = limits("api.rate_limit_compute", &api.rate_limit_compute)?;
    let proxies = Arc::new(TrustedProxies::parse(&api.trusted_proxies)?);
    let cors = cors::layer(&api.cors_origins)?;
    let permits = NonZeroUsize::new(api.max_parallel_searches).unwrap_or(parallel_searches);
    let permits = permits.get().min(Semaphore::MAX_PERMITS);

    // Every endpoint counts on its own; a wrong method does not count.
    let limited = |endpoint: MethodRouter<AppState>| {
        let limiter = Arc::new(RateLimiter::new(default_limits.clone()));
        endpoint.route_layer(middleware::from_fn_with_state(limiter, rate_limit::enforce))
    };
    let router = Router::new()
        .route(
            "/healthz",
            limited(get(async || Json(json!({"status": "ok"})))),
        )
        .route("/versions", limited(get(versions::list)))
        .route("/v1", limited(get(versions::home)))
        .route("/v1/openapi.json", limited(get(versions::openapi)))
        .route("/v1/move", limited(post(choose_move)))
        .route("/v1/evaluate", limited(post(evaluate_board)))
        .route("/v1/brains", limited(get(list_brains)))
        .route(
            "/v1/brains/{name}/settings",
            limited(get(brain_settings)).merge(limited(post(check_settings))),
        )
        .fallback(not_found)
        .method_not_allowed_fallback(async || {
            detail(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed")
        })
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(
            proxies,
            rate_limit::identify,
        ))
        .layer(middleware::from_fn(request_id::echo))
        .layer(middleware::from_fn(versions::mark))
        .with_state(AppState {
            settings: Arc::new(settings),
            engine: Engine::new(revision),
            searches: Arc::new(Semaphore::new(permits)),
            move_limit: Arc::new(RateLimiter::new(move_limits)),
        });
    Ok(match cors {
        Some(cors) => router.layer(cors),
        None => router,
    })
}

/// The limits in the setting `field`.
fn limits(field: &str, text: &str) -> Result<Vec<Limit>, SettingsError> {
    Limit::parse_many(text).ok_or_else(|| SettingsError::Invalid {
        field: field.to_owned(),
        reason: format!("{text:?} is not a rate limit such as \"30/minute\", nor empty"),
    })
}

async fn not_found(uri: Uri) -> Response {
    let Some(version) = versions::unknown(uri.path()) else {
        return detail(StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    let detail = format!("API version {version} is not served. Supported versions: v1.");
    let reply = json!({"detail": detail, "versions": "/versions"});
    (StatusCode::NOT_FOUND, Json(reply)).into_response()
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
            engine: state.engine,
        })
    })
    .into_response()
}

/// What a move with the overrides in `body` would be played with. No search
/// runs and nothing is stored.
async fn check_settings(
    State(state): State<AppState>,
    name: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let Ok(Path(name)) = name else {
        return detail(StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    body.map_err(|_| ApiError::BodyTooLarge)
        .and_then(|body| SettingsRequest::parse(content_type(&headers), &body))
        .and_then(|request| {
            brains::select(
                &name,
                &request.overrides,
                &state.settings.brains,
                state.settings.api.max_time_limit_s,
            )
            .map_err(|error| ApiError::SettingsRefused(Box::new(error)))
        })
        .map(|spec| {
            Json(BrainSettingsReply {
                name,
                brain_type: spec.brain_type(),
                settings: brains::played_settings(spec),
                engine: state.engine,
            })
        })
        .into_response()
}

fn content_type(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::CONTENT_TYPE)?.to_str().ok()
}

async fn evaluate_board(
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<EvaluateReply>, ApiError> {
    let body = body.map_err(|_| ApiError::BodyTooLarge)?;
    let request = EvaluateRequest::parse(content_type(&headers), &body)?;
    let weights = PatternWeights::default();
    let score = evaluate(&request.board, request.side_to_move, &weights);
    // Far below 2^53, so exact.
    #[allow(clippy::cast_precision_loss)]
    let score = score as f64;
    Ok(Json(EvaluateReply { score }))
}

/// A place for a search. A search ends a little after `time_limit_s`, so one
/// that runs now has made room before the wait ends (0: no limit, wait as long
/// as it takes). Not a 503, after which a proxy would take the whole server
/// for broken.
async fn place(
    searches: Arc<Semaphore>,
    time_limit_s: f64,
) -> Result<OwnedSemaphorePermit, ApiError> {
    let place = searches.acquire_owned();
    let place = if time_limit_s > 0.0 {
        let wait = Duration::from_secs_f64(time_limit_s) + WAIT_MARGIN;
        tokio::time::timeout(wait, place)
            .await
            .map_err(|_| ApiError::ServerBusy)?
    } else {
        place.await
    };
    Ok(place.expect("the semaphore is never closed"))
}

async fn choose_move(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<MoveReply>, ApiError> {
    let body = body.map_err(|_| ApiError::BodyTooLarge)?;
    let request = MoveRequest::parse(content_type(&headers), &body);
    // As in Python, a request with a malformed body is not a move, but one
    // for side 0 or a full board is.
    if !matches!(request, Err(ApiError::InvalidBody(_))) {
        state.move_limit.check(client, Instant::now())?;
    }
    let request = request?;
    let spec = brains::select(
        &request.brain,
        &request.overrides,
        &state.settings.brains,
        state.settings.api.max_time_limit_s,
    )?;

    let permit = place(state.searches, state.settings.api.max_time_limit_s).await?;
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
            settings: brains::played_settings(spec),
            engine: state.engine,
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

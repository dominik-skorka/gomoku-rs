//! The endpoints.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router, middleware};
use gomoku_brain::Choice;
use gomoku_brain::evaluate::{PatternWeights, evaluate};
use gomoku_core::settings::{Settings, SettingsError};
use gomoku_core::{GameConfig, Move};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::error::ApiError;
use crate::places::Places;
use crate::proxies::TrustedProxies;
use crate::rate_limit::{self, Client, Limit, RateLimiter};
use crate::request::{DEFAULT_WIN_LENGTH, EvaluateRequest, MoveRequest, SettingsRequest};
use crate::{brains, cors, request_id, versions};

/// Largest request body in bytes. A full 25x25 board, indented, takes
/// less than a third of it.
const MAX_BODY: usize = 256 * 1024;

/// What every request shares.
#[derive(Debug, Clone)]
struct AppState {
    settings: Arc<Settings>,
    engine: Engine,
    searches: Arc<Places>,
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
/// search does. One client gets a share of the places, `[api]
/// max_searches_per_client`. A search stops when its client goes away. `revision` is the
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
    let per_client = NonZeroUsize::new(api.max_searches_per_client);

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
        .method_not_allowed_fallback(async || ApiError::MethodNotAllowed)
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
            searches: Arc::new(Places::new(permits, per_client)),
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

async fn not_found(uri: Uri) -> ApiError {
    match versions::unknown(uri.path()) {
        Some(version) => ApiError::UnsupportedVersion(version.to_owned()),
        None => ApiError::NotFound,
    }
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
        return ApiError::NotFound.into_response();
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
        return ApiError::NotFound.into_response();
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
    let size = request.board.size();
    // The patterns are those of five in a row.
    if GameConfig::new(size, DEFAULT_WIN_LENGTH).is_err() {
        return Err(ApiError::UnsupportedGame {
            player: "the evaluation".to_owned(),
            size,
            win_length: DEFAULT_WIN_LENGTH,
        });
    }
    let weights = PatternWeights::default();
    let score = evaluate(&request.board, request.side_to_move, &weights);
    // Far below 2^53, so exact.
    #[allow(clippy::cast_precision_loss)]
    let score = score as f64;
    Ok(Json(EvaluateReply { score }))
}

/// Sets the flag when it is dropped: with the request, when the client goes
/// away.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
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

    let (size, win_length) = (request.board.size(), request.win_length);
    if !GameConfig::new(size, win_length).is_ok_and(|game| spec.plays(game)) {
        return Err(ApiError::UnsupportedGame {
            player: format!("brain {:?}", request.brain),
            size,
            win_length,
        });
    }

    let time_limit_s = state.settings.api.max_time_limit_s;
    let place = state.searches.take(client, time_limit_s).await?;
    let cancel = Arc::new(AtomicBool::new(false));
    let _cancel = CancelOnDrop(Arc::clone(&cancel));
    let search = tokio::task::spawn_blocking(move || {
        // Held by the search, not by the request: when the client goes away,
        // the place is free once the search has stopped.
        let _place = place;
        spec.build(None)
            .decide_unless_cancelled(&request.board, request.side_to_move, &cancel)
    });
    match search.await {
        // Cancelled only when this function is no longer there to see it.
        Ok(None) => Err(ApiError::Internal),
        Ok(Some(Choice { mv, .. })) => Ok(Json(MoveReply {
            mv,
            brain: spec.brain_type(),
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

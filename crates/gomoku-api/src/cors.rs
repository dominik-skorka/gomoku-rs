//! Which browser pages may call the API (`[api] cors_origins`).

use std::time::Duration;

use axum::http::{HeaderName, HeaderValue};
use gomoku_core::settings::SettingsError;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

use crate::{request_id, versions};

/// How long a browser may remember the answer to a preflight request, as in
/// Python.
const MAX_AGE: Duration = Duration::from_secs(600);

/// The layer for pages of `origins` (`*`: of any origin), with cookies,
/// every method and every header, as in Python; `None` without origins.
pub fn layer(origins: &[String]) -> Result<Option<CorsLayer>, SettingsError> {
    let origins = origins
        .iter()
        .map(|origin| parse(origin))
        .collect::<Result<Vec<_>, _>>()?;
    if origins.is_empty() {
        return Ok(None);
    }
    // A reply that allows cookies must name the origin instead of `*`.
    let allowed = if origins.iter().any(|origin| origin == "*") {
        AllowOrigin::mirror_request()
    } else {
        AllowOrigin::list(origins)
    };
    let layer = CorsLayer::new()
        .allow_origin(allowed)
        .allow_credentials(true)
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request())
        .expose_headers([
            request_id::HEADER,
            versions::HEADER,
            HeaderName::from_static("deprecation"),
            HeaderName::from_static("sunset"),
            HeaderName::from_static("link"),
        ])
        .max_age(MAX_AGE);
    Ok(Some(layer))
}

/// `*` or `scheme://host[:port]`, the only form a browser sends. A path or a
/// final `/` would never match.
fn parse(origin: &str) -> Result<HeaderValue, SettingsError> {
    let host = origin.split_once("://").map(|(_, host)| host);
    let valid = origin == "*" || host.is_some_and(|host| !host.is_empty() && !host.contains('/'));
    HeaderValue::from_str(origin)
        .ok()
        .filter(|_| valid)
        .ok_or_else(|| SettingsError::Invalid {
            field: "api.cors_origins".to_owned(),
            reason: format!(
                "{origin:?} is not an origin such as \"http://localhost:5173\", nor \"*\""
            ),
        })
}

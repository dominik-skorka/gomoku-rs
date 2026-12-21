//! The worker protocol: one JSON object per line (Python's
//! `match_worker.py`).
//!
//! * Start-up: the worker prints [`Ready`], or `{"error": MESSAGE}` and
//!   exits, when the brain or `--overrides` is invalid.
//! * A [`Request`] without `op` (or with `op: "move"`) asks for a move:
//!   [`ThinkReply`]. `overrides` merge into the brain's settings, nested
//!   tables key by key; `diagnostics: true` adds `path`, the decision path
//!   (`null` until brains report one, #46).
//! * `op: "settings"`: [`SettingsReply`], the resolved settings.
//! * `op: "status"`: a threat-space proof-number search for the side to
//!   move, or for `stone` (1 black, 2 white); with `space: "brain"` in a
//!   `threat` brain's own threat space: [`StatusReply`].
//!
//! A request that fails gets `{"error": MESSAGE}` and the worker carries
//! on. An empty line (or the end of input) ends the session.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};
use toml::Value;

/// Default node limit of `status` (Python's `200_000`).
pub const STATUS_NODES: u64 = 200_000;
/// Default time limit of `status` in seconds (Python's `30.0`).
pub const STATUS_TIME_S: f64 = 30.0;

/// The first line of a worker that started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    /// Always `true`.
    pub ready: bool,
    /// The brain name the worker was started with; left out by a
    /// status-only worker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
}

/// The reply to a request that failed (or to a worker that could not
/// start).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorReply {
    /// What went wrong.
    pub error: String,
}

/// One request; the fields an op does not use are ignored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// `move` (the default), `settings` or `status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    /// The game so far as `[row, col]`, Black first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moves: Option<Vec<[i64; 2]>>,
    /// Settings merged into the brain's for this move only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Map<String, Json>>,
    /// Also return the decision path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub diagnostics: bool,
    /// `status`: node limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<u64>,
    /// `status`: time limit in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_s: Option<f64>,
    /// `status`: the attacker (1 black, 2 white) instead of the side to
    /// move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stone: Option<u8>,
    /// `status`: `"brain"` searches in the brain's own threat space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
}

/// The reply to a move request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThinkReply {
    /// The move as `[row, col]`.
    #[serde(rename = "move")]
    pub mv: [u8; 2],
    /// Think time in milliseconds.
    pub ms: f64,
    /// With `diagnostics`: the decision path, or `null`. Without it the
    /// key is absent, as in Python, hence the nested option.
    #[allow(
        clippy::option_option,
        reason = "absent key, null and a path are three cases"
    )]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<Option<String>>,
}

/// The reply to `settings`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsReply {
    /// The brain type (`threat`, `alphabeta`, ...).
    #[serde(rename = "type")]
    pub brain_type: String,
    /// The resolved settings, as a recording writes them.
    pub settings: Map<String, Json>,
}

/// The reply to `status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusReply {
    /// `PROVED`, `DISPROVED` or `UNKNOWN`.
    pub status: String,
    /// The first move of a proved win.
    #[serde(rename = "move")]
    pub mv: Option<[u8; 2]>,
}

/// `value` as JSON (a TOML date-time becomes its text).
#[must_use]
pub fn toml_to_json(value: &Value) -> Json {
    match value {
        Value::String(s) => Json::from(s.as_str()),
        Value::Integer(i) => Json::from(*i),
        Value::Float(f) => Json::from(*f),
        Value::Boolean(b) => Json::from(*b),
        Value::Datetime(d) => Json::from(d.to_string()),
        Value::Array(items) => Json::Array(items.iter().map(toml_to_json).collect()),
        Value::Table(table) => Json::Object(
            table
                .iter()
                .map(|(k, v)| (k.clone(), toml_to_json(v)))
                .collect(),
        ),
    }
}

/// Overrides as a JSON object, in their order.
#[must_use]
pub fn overrides_to_json(overrides: &[(String, Value)]) -> Map<String, Json> {
    overrides
        .iter()
        .map(|(k, v)| (k.clone(), toml_to_json(v)))
        .collect()
}

/// A JSON value that is not a setting value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    /// `null`, which no setting takes.
    #[error("null is not a setting value")]
    Null,
    /// An integer beyond `i64`.
    #[error("{0} is out of range")]
    OutOfRange(serde_json::Number),
    /// A rejected value of an override, with its key.
    #[error("{key}: {source}")]
    Key {
        /// The override's key.
        key: String,
        /// Why its value was rejected.
        source: Box<ValueError>,
    },
}

/// `value` as a TOML value.
///
/// # Errors
///
/// `null`, which no setting takes, and integers beyond `i64`.
pub fn json_to_toml(value: &Json) -> Result<Value, ValueError> {
    Ok(match value {
        Json::Null => return Err(ValueError::Null),
        Json::Bool(b) => Value::Boolean(*b),
        Json::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => Value::Integer(i),
            (None, Some(f)) if n.is_f64() => Value::Float(f),
            _ => return Err(ValueError::OutOfRange(n.clone())),
        },
        Json::String(s) => Value::String(s.clone()),
        Json::Array(items) => {
            Value::Array(items.iter().map(json_to_toml).collect::<Result<_, _>>()?)
        }
        Json::Object(map) => Value::Table(
            map.iter()
                .map(|(k, v)| Ok((k.clone(), json_to_toml(v)?)))
                .collect::<Result<_, ValueError>>()?,
        ),
    })
}

/// A JSON object of overrides as `(key, value)` pairs, in their order.
///
/// # Errors
///
/// A value [`json_to_toml`] rejects, with its key.
pub fn overrides_from_json(map: &Map<String, Json>) -> Result<Vec<(String, Value)>, ValueError> {
    map.iter()
        .map(|(k, v)| {
            json_to_toml(v)
                .map(|v| (k.clone(), v))
                .map_err(|e| ValueError::Key {
                    key: k.clone(),
                    source: Box::new(e),
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_parse_python_s_messages() {
        let request: Request = serde_json::from_str(
            r#"{"moves": [[7, 7], [6, 6]], "overrides": {"fallback": {"depth": 3}}, "diagnostics": true}"#,
        )
        .unwrap();
        assert_eq!(request.op, None);
        assert_eq!(request.moves, Some(vec![[7, 7], [6, 6]]));
        assert!(request.diagnostics);
        let request: Request = serde_json::from_str(
            r#"{"op": "status", "moves": [], "nodes": 1000, "time_s": 2.5, "stone": 2, "space": "brain", "extra": 1}"#,
        )
        .unwrap();
        assert_eq!(request.op.as_deref(), Some("status"));
        assert_eq!(
            (request.nodes, request.time_s, request.stone),
            (Some(1000), Some(2.5), Some(2))
        );
    }

    #[test]
    fn replies_have_python_s_shape() {
        let reply = ThinkReply {
            mv: [7, 8],
            ms: 1.5,
            path: None,
        };
        assert_eq!(
            serde_json::to_string(&reply).unwrap(),
            r#"{"move":[7,8],"ms":1.5}"#
        );
        let reply = ThinkReply {
            path: Some(None),
            ..reply
        };
        assert_eq!(
            serde_json::to_string(&reply).unwrap(),
            r#"{"move":[7,8],"ms":1.5,"path":null}"#
        );
        let status = StatusReply {
            status: "UNKNOWN".into(),
            mv: None,
        };
        assert_eq!(
            serde_json::to_string(&status).unwrap(),
            r#"{"status":"UNKNOWN","move":null}"#
        );
    }

    #[test]
    fn overrides_round_trip_through_json() {
        let overrides = vec![
            ("depth".to_owned(), Value::Integer(8)),
            ("pns_time_s".to_owned(), Value::Float(2.0)),
            (
                "fallback".to_owned(),
                Value::Table(toml::Table::from_iter([(
                    "depth".to_owned(),
                    Value::Integer(3),
                )])),
            ),
        ];
        let json = overrides_to_json(&overrides);
        assert_eq!(
            Json::Object(json.clone()).to_string(),
            r#"{"depth":8,"pns_time_s":2.0,"fallback":{"depth":3}}"#
        );
        assert_eq!(overrides_from_json(&json).unwrap(), overrides);
        let null: Map<String, Json> = serde_json::from_str(r#"{"depth": null}"#).unwrap();
        assert_eq!(
            overrides_from_json(&null).unwrap_err().to_string(),
            "depth: null is not a setting value"
        );
    }
}

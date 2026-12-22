//! Which brain a request plays with, and its settings.

use gomoku_brain::{AVAILABLE_TYPES, NOT_PORTED};
use gomoku_brain::{BrainError, BrainSpec, resolve_spec};
use serde_json::{Map, Value};
use toml::Table;

use crate::error::ApiError;

/// Brain types the API does not offer: one that Python's API does not have,
/// and one that the Rust port does not have yet. Aliases of them are hidden
/// too.
const HIDDEN_TYPES: [&str; 2] = ["alphabeta_basic", "mcts"];

/// Settings that name files of the server, with their dotted paths.
const SERVER_ONLY: [&str; 2] = ["fallback.opening_book", "opening_book"];

/// The brain called `name` with the request's `overrides`, its search time
/// limited to `max_time_limit_s` seconds (0: no limit). `brains` is the
/// `[brains]` table of `gomoku.toml`.
pub fn select(
    name: &str,
    overrides: &Map<String, Value>,
    brains: &Table,
    max_time_limit_s: f64,
) -> Result<BrainSpec, ApiError> {
    let available = available(brains);
    if available
        .binary_search_by(|known| known.as_str().cmp(name))
        .is_err()
    {
        return Err(ApiError::UnknownBrain {
            name: name.to_owned(),
            available,
        });
    }
    let mut spec =
        resolve_spec(name, brains).map_err(|error| ApiError::BrainResolution(error.to_string()))?;
    if !overrides.is_empty() {
        spec = apply_overrides(name, &spec, overrides, brains)?;
    }
    Ok(cap_time(spec, max_time_limit_s))
}

/// Names a request may use, sorted: the brain types and the aliases, without
/// the hidden types.
fn available(brains: &Table) -> Vec<String> {
    let types = AVAILABLE_TYPES
        .into_iter()
        .filter(|name| !brains.contains_key(*name));
    let mut names: Vec<String> = types
        .map(|name| (name, name))
        .chain(brains.iter().map(|(alias, table)| {
            let brain_type = table.get("type").and_then(toml::Value::as_str);
            (alias.as_str(), brain_type.unwrap_or_default())
        }))
        .filter(|(_, brain_type)| !HIDDEN_TYPES.contains(brain_type))
        .map(|(name, _)| name.to_owned())
        .collect();
    names.sort_unstable();
    names
}

/// The brain with `overrides` written over its alias. As in Python, a nested
/// table (`threats`, `fallback`) is replaced whole.
fn apply_overrides(
    name: &str,
    spec: &BrainSpec,
    overrides: &Map<String, Value>,
    brains: &Table,
) -> Result<BrainSpec, ApiError> {
    let mut table = brains
        .get(name)
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_default();
    table.insert("type".to_owned(), spec.brain_type().into());
    for (key, value) in overrides {
        match (key.as_str(), value) {
            // Otherwise it would switch the brain.
            ("type", _) => {
                return Err(ApiError::InvalidOverrides("type: unknown setting".into()));
            }
            // Python's only setting that takes null: no fallback of its own.
            ("fallback", Value::Null) if matches!(spec, BrainSpec::Threat(_)) => {
                table.remove(key);
            }
            _ => {
                let value = to_toml(value).ok_or_else(|| {
                    ApiError::InvalidOverrides(format!("{key}: null is not a value"))
                })?;
                table.insert(key.clone(), value);
            }
        }
    }
    let changed = Table::from_iter([(name.to_owned(), toml::Value::Table(table))]);
    resolve_spec(name, &changed).map_err(|error| override_error(name, &error))
}

/// The reply for overrides the registry refused. It refuses a server-only
/// setting (not ported) after every other check, as Python does.
fn override_error(name: &str, error: &BrainError) -> ApiError {
    if let BrainError::InvalidSetting { field, reason } = error
        && reason == NOT_PORTED
        && let Some(setting) = field.strip_prefix(&format!("brains.{name}."))
        && let Some(setting) = SERVER_ONLY.into_iter().find(|&known| known == setting)
    {
        return ApiError::ServerOnly(setting);
    }
    ApiError::InvalidOverrides(error.to_string())
}

/// The same value in TOML, which has no null: `None` if there is one inside.
fn to_toml(value: &Value) -> Option<toml::Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(number) => match number.as_i64() {
            Some(n) => toml::Value::Integer(n),
            None => toml::Value::Float(number.as_f64()?),
        },
        Value::String(text) => toml::Value::String(text.clone()),
        Value::Array(items) => {
            toml::Value::Array(items.iter().map(to_toml).collect::<Option<_>>()?)
        }
        Value::Object(fields) => toml::Value::Table(
            fields
                .iter()
                .map(|(key, value)| Some((key.clone(), to_toml(value)?)))
                .collect::<Option<_>>()?,
        ),
    })
}

/// Limits the search time to `cap` seconds (0: no limit), like Python's
/// `_cap_time_budget`. A brain without a time limit gets the cap.
fn cap_time(mut spec: BrainSpec, cap: f64) -> BrainSpec {
    if cap <= 0.0 {
        return spec;
    }
    let capped = |limit: f64| if limit > 0.0 { limit.min(cap) } else { cap };
    match &mut spec {
        BrainSpec::AlphaBeta(settings) => settings.time_limit_s = capped(settings.time_limit_s),
        BrainSpec::Threat(settings) => {
            settings.time_limit_s = capped(settings.time_limit_s);
            // Without a table of its own the fallback keeps the brain's depth.
            let mut fallback = settings.fallback_settings();
            fallback.time_limit_s = capped(fallback.time_limit_s);
            settings.fallback = Some(fallback);
            // At least the smallest valid value; a shorter cap still ends the
            // move through `time_limit_s`.
            settings.pns_time_s = settings.pns_time_s.min(cap.max(0.1));
        }
        BrainSpec::AlphaBetaBasic(_)
        | BrainSpec::Minimax(_)
        | BrainSpec::Negamax(_)
        | BrainSpec::Random => {}
    }
    spec
}

#[cfg(test)]
mod tests {
    use gomoku_brain::{AlphaBetaSettings, ThreatSettings};
    use serde_json::json;

    use super::*;

    fn selected(
        name: &str,
        overrides: &Value,
        toml: &str,
        cap: f64,
    ) -> Result<BrainSpec, ApiError> {
        select(
            name,
            overrides.as_object().unwrap(),
            &toml.parse().unwrap(),
            cap,
        )
    }

    fn alphabeta(overrides: &Value, cap: f64) -> AlphaBetaSettings {
        match selected("alphabeta", overrides, "", cap) {
            Ok(BrainSpec::AlphaBeta(settings)) => settings,
            other => panic!("{other:?}"),
        }
    }

    fn threat(overrides: &Value, cap: f64) -> ThreatSettings {
        match selected("threat", overrides, "", cap) {
            Ok(BrainSpec::Threat(settings)) => settings,
            other => panic!("{other:?}"),
        }
    }

    #[track_caller]
    fn assert_seconds(actual: f64, expected: f64) {
        assert_eq!(
            actual.to_bits(),
            expected.to_bits(),
            "{actual} != {expected}"
        );
    }

    /// `(cap, requested limit, limit of the search)` of `test_time_cap.py`.
    const LIMITS: [(f64, f64, f64); 7] = [
        (5.0, 0.0, 5.0),
        (5.0, 120.0, 5.0),
        (5.0, 2.0, 2.0),
        (1.0, 0.5, 0.5),
        (0.01, 0.0, 0.01),
        (0.0, 100.0, 100.0),
        (0.0, 0.0, 0.0),
    ];

    #[test]
    fn alphabeta_time_is_capped() {
        for (cap, requested, expected) in LIMITS {
            let settings = alphabeta(&json!({"time_limit_s": requested}), cap);
            assert_seconds(settings.time_limit_s, expected);
        }
    }

    #[test]
    fn threat_time_is_capped_with_its_fallback() {
        for (cap, requested, expected) in LIMITS {
            let limit = json!({"time_limit_s": requested});
            let settings = threat(&json!({"time_limit_s": requested, "fallback": limit}), cap);
            assert_seconds(settings.time_limit_s, expected);
            assert_seconds(settings.fallback_settings().time_limit_s, expected);
        }
    }

    #[test]
    fn threat_without_a_fallback_keeps_its_depth() {
        for overrides in [json!({"depth": 6}), json!({"depth": 6, "fallback": null})] {
            let fallback = threat(&overrides, 5.0).fallback_settings();
            assert_eq!(fallback.depth, 6);
            assert_seconds(fallback.time_limit_s, 5.0);
        }
        let own = threat(&json!({"depth": 6, "fallback": {"depth": 3}}), 5.0);
        assert_eq!(own.fallback_settings().depth, 3);
        assert_eq!(threat(&json!({"depth": 6}), 0.0).fallback, None, "no cap");
    }

    #[test]
    fn threat_proof_search_time_is_capped() {
        for (cap, requested, expected) in [
            (5.0, 30.0, 5.0),
            (5.0, 1.0, 1.0),
            (0.01, 1.0, 0.1),
            (0.0, 30.0, 30.0),
        ] {
            let settings = threat(&json!({"pns_time_s": requested}), cap);
            assert_seconds(settings.pns_time_s, expected);
        }
    }

    #[test]
    fn brains_without_a_time_limit_are_unchanged() {
        for name in ["minimax", "negamax", "random"] {
            let spec = selected(name, &json!({}), "", 5.0).unwrap();
            assert_eq!(spec, resolve_spec(name, &Table::new()).unwrap());
        }
    }

    #[test]
    fn hidden_types_and_their_aliases_are_unknown() {
        let toml = "[plain]\ntype = \"alphabeta_basic\"\n[tree]\ntype = \"mcts\"\n\
                    [minimax]\ntype = \"mcts\"\n[mcts]\ntype = \"negamax\"\n";
        for name in ["alphabeta_basic", "plain", "tree", "minimax"] {
            let expected = ["alphabeta", "mcts", "negamax", "random", "threat"];
            assert_eq!(
                selected(name, &json!({}), toml, 5.0),
                Err(ApiError::UnknownBrain {
                    name: name.to_owned(),
                    available: expected.map(str::to_owned).to_vec(),
                })
            );
        }
        // An alias shadows the type of the same name.
        assert_eq!(
            selected("mcts", &json!({}), toml, 5.0)
                .unwrap()
                .brain_type(),
            "negamax"
        );
        for name in HIDDEN_TYPES {
            assert!(matches!(
                selected(name, &json!({}), "", 5.0),
                Err(ApiError::UnknownBrain { available, .. }) if !available.iter().any(|a| a == name)
            ));
        }
    }
}

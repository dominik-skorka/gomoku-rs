//! Which brain a request plays with, and its settings.

use gomoku_brain::{AVAILABLE_TYPES, AlphaBetaSettings, BrainSpec, resolve_spec};
use serde_json::{Map, Value};
use toml::Table;

use crate::error::ApiError;

/// Brain types the API does not offer: one that Python's API does not have,
/// and one that the Rust port does not have yet. Aliases of them are hidden
/// too.
const HIDDEN_TYPES: [&str; 2] = ["alphabeta_basic", "mcts"];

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

/// The brain with `overrides` written over its alias, except for the
/// settings only the server may choose: changing one is an error, and one
/// that is left out keeps the value of `server` (the brain without
/// overrides), also where its nested table is replaced.
fn apply_overrides(
    name: &str,
    server: &BrainSpec,
    overrides: &Map<String, Value>,
    brains: &Table,
) -> Result<BrainSpec, ApiError> {
    // The registry refuses every opening book, so its change is noted first.
    let mut overrides = overrides.clone();
    let changes_book = match server {
        BrainSpec::AlphaBeta(_) => take_book_change(&mut overrides),
        BrainSpec::Threat(_) => overrides
            .get_mut("fallback")
            .and_then(Value::as_object_mut)
            .is_some_and(take_book_change),
        _ => false,
    };
    let mut spec = merge(name, server, &overrides, brains)?;

    let mut changed = Vec::new();
    match (&mut spec, server) {
        (BrainSpec::AlphaBeta(requested), BrainSpec::AlphaBeta(server)) => {
            changed = pin_server_only(requested, server, &overrides, changes_book);
        }
        (BrainSpec::Threat(requested), BrainSpec::Threat(server)) => {
            if requested.defence_policy != server.defence_policy {
                requested.defence_policy = server.defence_policy;
                changed.push("defence_policy".to_owned());
            }
            let sent = overrides.get("fallback").and_then(Value::as_object);
            if let (Some(fallback), Some(sent)) = (&mut requested.fallback, sent) {
                let server = server.fallback.unwrap_or_default();
                let nested = pin_server_only(fallback, &server, sent, changes_book);
                changed.extend(nested.into_iter().map(|key| format!("fallback.{key}")));
            }
        }
        _ => {}
    }
    if changed.is_empty() {
        Ok(spec)
    } else {
        Err(ApiError::ServerOnly(changed))
    }
}

/// Removes a valid `opening_book` from `overrides`; `true` if it names a
/// file. The server never has a book (not ported), so that is a change.
fn take_book_change(overrides: &mut Map<String, Value>) -> bool {
    let changes = match overrides.get("opening_book") {
        Some(Value::String(path)) => !path.is_empty(),
        _ => return false,
    };
    overrides.remove("opening_book");
    changes
}

/// Gives `requested` the values of `server` for the settings only the server
/// may choose. Returns those that `sent` changed, in Python's field order.
fn pin_server_only(
    requested: &mut AlphaBetaSettings,
    server: &AlphaBetaSettings,
    sent: &Map<String, Value>,
    changes_book: bool,
) -> Vec<String> {
    let changes = [
        (
            "defence_policy",
            requested.defence_policy != server.defence_policy,
        ),
        (
            "top_candidates",
            requested.top_candidates != server.top_candidates,
        ),
    ];
    requested.defence_policy = server.defence_policy;
    requested.top_candidates = server.top_candidates;
    changes
        .into_iter()
        .filter(|(key, differs)| *differs && sent.contains_key(*key))
        .map(|(key, _)| key)
        .chain(changes_book.then_some("opening_book"))
        .map(str::to_owned)
        .collect()
}

/// The alias's table with `overrides` written over it, validated. As in
/// Python, a nested table (`threats`, `fallback`) is replaced whole.
fn merge(
    name: &str,
    server: &BrainSpec,
    overrides: &Map<String, Value>,
    brains: &Table,
) -> Result<BrainSpec, ApiError> {
    let mut table = brains
        .get(name)
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_default();
    table.insert("type".to_owned(), server.brain_type().into());
    for (key, value) in overrides {
        match (key.as_str(), value) {
            // Otherwise it would switch the brain.
            ("type", _) => {
                return Err(ApiError::InvalidOverrides("type: unknown setting".into()));
            }
            // Python's only setting that takes null: no fallback of its own.
            ("fallback", Value::Null) if matches!(server, BrainSpec::Threat(_)) => {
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
    resolve_spec(name, &changed).map_err(|error| ApiError::InvalidOverrides(error.to_string()))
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
    use gomoku_brain::{DefencePolicy, ThreatSettings};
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
    fn a_replaced_fallback_keeps_the_server_s_own_settings() {
        let toml = "[guarded]\ntype = \"threat\"\n[guarded.fallback]\ndepth = 5\n\
                    defence_policy = \"adaptive\"\ntop_candidates = 7\n";
        let overrides = json!({"fallback": {"depth": 2}});
        let Ok(BrainSpec::Threat(settings)) = selected("guarded", &overrides, toml, 0.0) else {
            panic!("the overrides are valid");
        };
        let fallback = settings.fallback.unwrap();
        assert_eq!(fallback.depth, 2);
        assert_eq!(fallback.defence_policy, DefencePolicy::Adaptive);
        assert_eq!(fallback.top_candidates, 7);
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

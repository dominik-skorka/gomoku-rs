//! Which brain a request plays with, and its settings.

use gomoku_brain::{
    AVAILABLE_TYPES, BrainError, BrainSpec, NOT_PORTED, resolve_spec, server_only_settings,
    settings_schema,
};
use serde_json::{Map, Value};
use toml::Table;

use crate::error::ApiError;

/// Brain types the API does not offer: one that Python's API does not have,
/// and one that the Rust port does not have yet. Aliases of them are hidden
/// too.
const HIDDEN_TYPES: [&str; 2] = ["alphabeta_basic", "mcts"];

/// The brain called `name` with the request's `overrides`, its search time
/// limited to `max_time_limit_s` seconds (0: no limit) and its threads to
/// those of `gomoku.toml`. `brains` is the `[brains]` table of that file.
pub fn select(
    name: &str,
    overrides: &Map<String, Value>,
    brains: &Table,
    max_time_limit_s: f64,
) -> Result<BrainSpec, ApiError> {
    let configured = configured(name, brains)?;
    let mut spec = configured;
    if !overrides.is_empty() {
        spec = apply_overrides(name, spec.brain_type(), overrides, brains)?;
        cap_threads(&mut spec, &configured);
    }
    Ok(cap_time(spec, max_time_limit_s))
}

/// The brain types the API offers, sorted, each with the JSON Schema of its
/// settings.
pub fn schemas() -> impl Iterator<Item = (&'static str, Value)> {
    AVAILABLE_TYPES
        .into_iter()
        .filter(|name| !HIDDEN_TYPES.contains(name))
        .filter_map(|name| Some((name, settings_schema(name)?)))
}

/// The brain type of `name` and the settings that a move without overrides
/// uses, without those only the server may choose.
pub fn effective_settings(
    name: &str,
    brains: &Table,
    max_time_limit_s: f64,
) -> Result<(&'static str, Map<String, Value>), ApiError> {
    let configured = configured(name, brains)?;
    let mut settings = public_settings(&cap_time(configured, max_time_limit_s));
    // As in Python: such a fallback follows the brain's own depth, also when
    // the player changes it, so only its time limit is a fixed setting.
    if let BrainSpec::Threat(threat) = configured
        && threat.fallback.is_none()
        && let Some(fallback) = object_at(&mut settings, &["fallback"])
    {
        fallback.retain(|key, _| key == "time_limit_s");
    }
    Ok((configured.brain_type(), settings))
}

/// Every setting a move of `spec` is played with, without those only the
/// server may choose. A fallback that follows the depth is written out.
pub fn played_settings(mut spec: BrainSpec) -> Map<String, Value> {
    if let BrainSpec::Threat(threat) = &mut spec {
        threat.fallback = Some(threat.fallback_settings());
    }
    public_settings(&spec)
}

/// The settings of `spec` without those only the server may choose.
fn public_settings(spec: &BrainSpec) -> Map<String, Value> {
    let mut settings = spec.settings_json();
    for path in server_only_settings(spec.brain_type()) {
        if let Some((key, tables)) = path.split_last()
            && let Some(table) = object_at(&mut settings, tables)
        {
            table.shift_remove(*key);
        }
    }
    settings
}

/// The brain called `name` as `gomoku.toml` describes it.
fn configured(name: &str, brains: &Table) -> Result<BrainSpec, ApiError> {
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
    resolve_spec(name, brains).map_err(|error| ApiError::BrainResolution(error.to_string()))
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
/// that is left out keeps the server's value, also where its nested table is
/// replaced.
fn apply_overrides(
    name: &str,
    brain_type: &'static str,
    overrides: &Map<String, Value>,
    brains: &Table,
) -> Result<BrainSpec, ApiError> {
    let alias = brains.get(name).and_then(toml::Value::as_table);
    let mut table = merge(brain_type, alias, overrides)?;
    let mut changed_book = None;
    let mut requested = resolve_table(name, &table);
    if let Err(BrainError::InvalidSetting { field, reason }) = &requested
        && reason == NOT_PORTED
        && let Some(path) = field.strip_prefix(&format!("brains.{name}."))
    {
        // The parser refuses every opening book. Note it as a change and
        // take it out, so that the other server-only settings can be compared.
        let path: Vec<&str> = path.split('.').collect();
        set(&mut table, &path, None);
        changed_book = Some(path.join("."));
        requested = resolve_table(name, &table);
    }
    let invalid = |error: BrainError| ApiError::InvalidOverrides {
        field: invalid_field(name, brain_type, &error),
        message: error.to_string(),
    };
    let requested = requested.map_err(invalid)?;

    let server_only = server_only_settings(brain_type);
    for path in &server_only {
        let value = alias.and_then(|alias| toml_at(alias, path)).cloned();
        set(&mut table, path, value);
    }
    let spec = resolve_table(name, &table).map_err(invalid)?;
    let (requested, allowed) = (requested.settings_json(), spec.settings_json());
    let differs = |path: &[&str]| {
        value_in(overrides, path).is_some()
            && value_in(&requested, path) != value_in(&allowed, path)
    };
    let changed: Vec<String> = server_only
        .iter()
        .map(|path| (path.join("."), differs(path)))
        .filter(|(path, differs)| *differs || changed_book.as_ref() == Some(path))
        .map(|(path, _)| path)
        .collect();
    if changed.is_empty() {
        Ok(spec)
    } else {
        Err(ApiError::ServerOnly(changed))
    }
}

/// The setting of the brain `name` that `error` is about, as a dotted path.
fn invalid_field(name: &str, brain_type: &str, error: &BrainError) -> String {
    let strategy = match error {
        BrainError::UnknownEvaluator { .. } => "evaluator",
        BrainError::UnknownMoveGenerator { .. } => "move_generator",
        BrainError::InvalidSetting { field, .. } => {
            let path = field.strip_prefix(&format!("brains.{name}."));
            return path.unwrap_or(field).to_owned();
        }
        // The other errors are not about a setting.
        _ => return String::new(),
    };
    // Only the fallback of a threat brain has them.
    if brain_type == "threat" {
        format!("fallback.{strategy}")
    } else {
        strategy.to_owned()
    }
}

/// The alias's table with `overrides` written over it. As in Python, a
/// nested table (`threats`, `fallback`) is replaced whole.
fn merge(
    brain_type: &str,
    alias: Option<&Table>,
    overrides: &Map<String, Value>,
) -> Result<Table, ApiError> {
    let mut table = alias.cloned().unwrap_or_default();
    table.insert("type".to_owned(), brain_type.into());
    for (key, value) in overrides {
        match (key.as_str(), value) {
            // Otherwise it would switch the brain.
            ("type", _) => {
                return Err(ApiError::InvalidOverrides {
                    field: key.clone(),
                    message: "type: unknown setting".to_owned(),
                });
            }
            // Python's only setting that takes null: no fallback of its own.
            ("fallback", Value::Null) if brain_type == "threat" => {
                table.remove(key);
            }
            _ => {
                let value = to_toml(value).ok_or_else(|| ApiError::InvalidOverrides {
                    field: null_in(key, value),
                    message: format!("{key}: null is not a value"),
                })?;
                table.insert(key.clone(), value);
            }
        }
    }
    Ok(table)
}

/// The brain that `table` describes as the alias `name`.
fn resolve_table(name: &str, table: &Table) -> Result<BrainSpec, BrainError> {
    let brains = Table::from_iter([(name.to_owned(), toml::Value::Table(table.clone()))]);
    resolve_spec(name, &brains)
}

fn value_in<'v>(settings: &'v Map<String, Value>, path: &[&str]) -> Option<&'v Value> {
    let (first, rest) = path.split_first()?;
    let value = settings.get(*first)?;
    rest.iter().try_fold(value, |value, key| value.get(key))
}

/// The object at `path`; the settings themselves for an empty path.
fn object_at<'v>(
    settings: &'v mut Map<String, Value>,
    path: &[&str],
) -> Option<&'v mut Map<String, Value>> {
    path.iter()
        .try_fold(settings, |table, key| table.get_mut(*key)?.as_object_mut())
}

fn toml_at<'v>(table: &'v Table, path: &[&str]) -> Option<&'v toml::Value> {
    let (first, rest) = path.split_first()?;
    let value = table.get(*first)?;
    rest.iter().try_fold(value, |value, key| value.get(key))
}

/// Writes `value` at `path`, or removes what is there; nothing if the table
/// it belongs to is missing.
fn set(table: &mut Table, path: &[&str], value: Option<toml::Value>) {
    let Some((key, tables)) = path.split_last() else {
        return;
    };
    let table = tables
        .iter()
        .try_fold(table, |table, name| table.get_mut(*name)?.as_table_mut());
    match (table, value) {
        (Some(table), Some(value)) => {
            table.insert((*key).to_owned(), value);
        }
        (Some(table), None) => {
            table.remove(*key);
        }
        (None, _) => {}
    }
}

/// The dotted path of the first null in the table `value` of the setting
/// `path`; `path` itself when it is null or holds the null in a list.
fn null_in(path: &str, value: &Value) -> String {
    let mut fields = value.as_object().into_iter().flatten();
    match fields.find(|(_, value)| to_toml(value).is_none()) {
        Some((key, value)) => null_in(&format!("{path}.{key}"), value),
        None => path.to_owned(),
    }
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

/// Limits the threads of one search to those the server is configured with: a
/// search has one place among those that run at the same time.
fn cap_threads(spec: &mut BrainSpec, configured: &BrainSpec) {
    let cap = |threads: &mut u8, own: u8| *threads = own.min(*threads);
    match (spec, configured) {
        (BrainSpec::AlphaBeta(settings), BrainSpec::AlphaBeta(own)) => {
            cap(
                &mut settings.breaker_probes.threads,
                own.breaker_probes.threads,
            );
        }
        (BrainSpec::Threat(settings), BrainSpec::Threat(own)) => {
            cap(&mut settings.probe_threads, own.probe_threads);
            if let Some(fallback) = &mut settings.fallback {
                let own = own.fallback_settings().breaker_probes.threads;
                cap(&mut fallback.breaker_probes.threads, own);
            }
        }
        _ => {}
    }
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
        BrainSpec::Minimax(settings) | BrainSpec::Negamax(settings) => {
            settings.time_limit_s = capped(settings.time_limit_s);
        }
        // `alphabeta_basic` has no time limit; the API does not offer it.
        // The others take no time.
        BrainSpec::AlphaBetaBasic(_) | BrainSpec::Random | BrainSpec::TicTacToe(_) => {}
    }
    spec
}

#[cfg(test)]
mod tests {
    use gomoku_brain::{AlphaBetaSettings, DefencePolicy, ThreatSettings};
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
    fn minimax_and_negamax_time_is_capped() {
        for (cap, requested, expected) in LIMITS {
            for name in ["minimax", "negamax"] {
                let overrides = json!({"time_limit_s": requested});
                match selected(name, &overrides, "", cap).unwrap() {
                    BrainSpec::Minimax(settings) | BrainSpec::Negamax(settings) => {
                        assert_seconds(settings.time_limit_s, expected);
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
    }

    #[test]
    fn every_brain_that_searches_gets_the_cap() {
        for (name, _) in schemas().filter(|(name, _)| !["random", "tictactoe"].contains(name)) {
            let settings = selected(name, &json!({}), "", 5.0).unwrap().settings_json();
            assert_eq!(settings.get("time_limit_s"), Some(&json!(5.0)), "{name}");
        }
    }

    #[test]
    fn a_request_gets_no_more_threads_than_the_server_s_own() {
        let toml = "[four]\ntype = \"threat\"\nprobe_threads = 4\n[four.fallback]\n\
                    probe_threads = 2\n[two]\ntype = \"alphabeta\"\nprobe_threads = 2\n";
        let asked = |threads: u8| json!({"probe_threads": threads});
        for (name, own) in [("alphabeta", 1), ("two", 2)] {
            for threads in [1, 64] {
                let spec = selected(name, &asked(threads), toml, 5.0).unwrap();
                let expected = json!(threads.min(own));
                assert_eq!(spec.settings_json()["probe_threads"], expected, "{name}");
            }
        }
        for (name, own, own_fallback) in [("threat", 1, 1), ("four", 4, 2)] {
            for (threads, cap) in [(1, 5.0), (64, 5.0), (64, 0.0)] {
                let mut overrides = asked(threads);
                overrides["fallback"] = asked(threads);
                let settings = selected(name, &overrides, toml, cap)
                    .unwrap()
                    .settings_json();
                assert_eq!(settings["probe_threads"], json!(threads.min(own)), "{name}");
                let fallback = &settings["fallback"]["probe_threads"];
                assert_eq!(fallback, &json!(threads.min(own_fallback)), "{name}");
            }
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
    fn the_time_of_the_defence_search_belongs_to_the_server() {
        let toml = "[own]\ntype = \"threat\"\ndefence_search_time_s = 1.5\n";
        let Ok(BrainSpec::Threat(settings)) = selected("own", &json!({"depth": 2}), toml, 5.0)
        else {
            panic!("the overrides are valid");
        };
        assert_eq!((settings.depth, settings.defence_search_time_s), (2, 1.5));
        assert_eq!(
            selected("own", &json!({"defence_search_time_s": 9.0}), toml, 5.0),
            Err(ApiError::ServerOnly(vec![
                "defence_search_time_s".to_owned()
            ]))
        );
    }

    #[test]
    fn an_opening_book_is_refused_with_the_other_server_settings() {
        // The dot must not be taken for the start of a setting's path.
        let toml = "[\"a.b\"]\ntype = \"threat\"\n";
        let overrides = json!({
            "defence_policy": "fixed",
            "fallback": {"opening_book": "book.json"},
        });
        assert_eq!(
            selected("a.b", &overrides, toml, 5.0),
            Err(ApiError::ServerOnly(vec![
                "defence_policy".to_owned(),
                "fallback.opening_book".to_owned(),
            ]))
        );
    }

    #[test]
    fn the_effective_settings_are_those_of_a_move() {
        let toml = "[own]\ntype = \"threat\"\ndepth = 6\npns_time_s = 30\n[own.fallback]\ndepth = 2\n\
                    defence_policy = \"fixed\"\n[fast]\ntype = \"alphabeta\"\ntime_limit_s = 0.5\n\
                    top_candidates = 3\n[deep]\ntype = \"threat\"\ndepth = 6\n";
        let brains: Table = toml.parse().unwrap();
        for name in available(&brains) {
            for cap in [0.0, 0.05, 5.0] {
                let (brain_type, mut settings) = effective_settings(&name, &brains, cap).unwrap();
                let played = select(&name, &Map::new(), &brains, cap).unwrap();
                assert_eq!(brain_type, played.brain_type());
                if ["threat", "deep"].contains(&name.as_str()) && cap > 0.0 {
                    let fallback = settings.remove("fallback");
                    assert_eq!(fallback, Some(json!({"time_limit_s": cap})));
                }
                // Sent back as overrides, they change nothing.
                let repeated = select(&name, &settings, &brains, cap);
                assert_eq!(repeated, Ok(played), "{name}, cap {cap}");
            }
        }
    }

    #[test]
    fn hidden_types_and_their_aliases_are_unknown() {
        let toml = "[plain]\ntype = \"alphabeta_basic\"\n[tree]\ntype = \"mcts\"\n\
                    [minimax]\ntype = \"mcts\"\n[mcts]\ntype = \"negamax\"\n";
        for name in ["alphabeta_basic", "plain", "tree", "minimax"] {
            let expected = [
                "alphabeta",
                "mcts",
                "negamax",
                "random",
                "threat",
                "tictactoe",
            ];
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

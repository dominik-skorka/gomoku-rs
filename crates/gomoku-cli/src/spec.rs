//! Players on the command line: `NAME[,KEY=VALUE...]`.
//!
//! Port of `gomoku_cli/brain_spec.py` for the phase 1 brains.
//! `gomoku play --black minimax,depth=2` plays the `minimax` brain (a
//! built-in type or a `[brains.<alias>]` from `gomoku.toml`) with `depth`
//! changed for this game.
//!
//! - A value is read as a TOML value (`8`, `true`, `"text"`); anything that
//!   is not one is taken as a plain string (`evaluator=pattern_open3`).
//! - Keys are checked against the brain's settings: a misspelt key is an
//!   error. A dotted key (`a.b=1`) reaches into a nested table in Python;
//!   no phase 1 brain has one, so it is rejected with Python's messages.
//! - Overrides apply on top of the alias's settings and are then validated
//!   by [`gomoku_brain::resolve_spec`], with the same rules as `gomoku.toml`.
//! - `keyboard` (the human player) exists only in the CLI, as in Python.

use gomoku_brain::{
    AVAILABLE_TYPES, BrainError, BrainSpec, NOT_PORTED, PLANNED_TYPES, resolve_spec,
};
use serde_json::{Map, Value as Json};
use toml::{Table, Value};

/// Name of the human player that reads moves from the terminal.
pub const KEYBOARD: &str = "keyboard";

/// A parsed `NAME[,KEY=VALUE...]`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSpec {
    /// Brain type, alias or `keyboard`.
    pub name: String,
    /// Settings to change, in the order given (a dotted key is a table).
    pub overrides: Vec<(String, Value)>,
}

/// A player ready to be built.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Resolved {
    /// The human player.
    Keyboard,
    /// A brain with validated settings.
    Brain(BrainSpec),
}

impl Resolved {
    /// The settings as Python's `model_dump()` writes them in a recording:
    /// `depth`, `evaluator`, `move_generator` for the phase 1 searches, the
    /// 28 fields of `AlphaBetaBrainSettings` in Python's order for
    /// `alphabeta`, `{}` for `random` and `keyboard`.
    pub fn settings_json(self) -> Map<String, Json> {
        let mut map = Map::new();
        if let Self::Brain(BrainSpec::AlphaBeta(s)) = self {
            let fields: [(&str, Json); 28] = [
                ("defence_policy", s.defence_policy.name().into()),
                ("depth", s.depth.into()),
                ("top_candidates", s.top_candidates.into()),
                ("vcf_depth", s.vcf_depth.into()),
                ("qs_vcf_depth", s.qs_vcf_depth.into()),
                ("threat_ordering", s.threat_ordering.into()),
                ("threat_extensions", s.threat_extensions.into()),
                ("null_move_pruning", s.null_move_pruning.into()),
                ("null_move_reduction", s.null_move_reduction.into()),
                ("lmr", s.lmr.into()),
                ("lmr_threshold", s.lmr_threshold.into()),
                ("lmr_min_depth", s.lmr_min_depth.into()),
                ("early_game_radius", s.early_game_radius.into()),
                ("early_game_threshold", s.early_game_threshold.into()),
                (
                    "early_game_max_candidates",
                    s.early_game_max_candidates.into(),
                ),
                (
                    "early_game_lmr_threshold",
                    s.early_game_lmr_threshold.into(),
                ),
                (
                    "early_game_futility_margin",
                    s.early_game_futility_margin.into(),
                ),
                ("max_candidates", s.max_candidates.into()),
                ("futility_margin", s.futility_margin.into()),
                ("eval_ordering_depth", s.eval_ordering_depth.into()),
                ("time_limit_s", s.time_limit_s.into()),
                // Only the default path is accepted until the book is ported.
                ("opening_book", "".into()),
                ("selective_pns_nodes", s.selective_pns_nodes.into()),
                ("vcf_breaker_pns_nodes", s.vcf_breaker_pns_nodes.into()),
                ("vcf_breaker_time_s", s.vcf_breaker_time_s.into()),
                ("probe_threads", s.probe_threads.into()),
                ("evaluator", s.evaluator.name().into()),
                ("move_generator", s.move_generator.name().into()),
            ];
            map.extend(fields.map(|(k, v)| (k.to_owned(), v)));
        }
        if let Self::Brain(
            BrainSpec::AlphaBetaBasic(settings)
            | BrainSpec::Minimax(settings)
            | BrainSpec::Negamax(settings),
        ) = self
        {
            map.insert("depth".into(), Json::from(settings.depth()));
            map.insert("evaluator".into(), Json::from(settings.evaluator.name()));
            map.insert(
                "move_generator".into(),
                Json::from(settings.move_generator.name()),
            );
        }
        map
    }
}

/// Python's `repr()` of a string, as used in its error messages.
pub fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Split `text` on commas outside brackets and quotes; parts are trimmed.
fn split_parts(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth: i32 = 0;
    let mut quote: Option<char> = None;
    let mut current = String::new();
    for ch in text.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '[' || ch == '{' {
            depth += 1;
        } else if ch == ']' || ch == '}' {
            depth -= 1;
        } else if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut current));
            continue;
        }
        current.push(ch);
    }
    parts.push(current);
    parts.into_iter().map(|p| p.trim().to_owned()).collect()
}

/// `text` as a TOML value, or as a plain string when it is not one.
fn parse_value(text: &str) -> Value {
    format!("v = {text}")
        .parse::<Table>()
        .ok()
        .and_then(|mut table| table.remove("v"))
        .unwrap_or_else(|| Value::String(text.to_owned()))
}

/// Set `a.b.c` in `overrides` as nested tables, like Python's `set_dotted`.
fn set_dotted(overrides: &mut Vec<(String, Value)>, key: &str, value: Value) -> Result<(), String> {
    let segments: Vec<&str> = key.split('.').collect();
    let (first, rest) = segments
        .split_first()
        .expect("str::split always yields at least one segment");
    let existing = overrides.iter().position(|(k, _)| k == first);
    if rest.is_empty() {
        match existing {
            Some(index) if overrides[index].1.is_table() => {
                return Err(format!(
                    "{} is a table; set one of its keys instead",
                    py_repr(key)
                ));
            }
            Some(index) => overrides[index].1 = value,
            None => overrides.push((key.to_owned(), value)),
        }
        return Ok(());
    }
    let index = existing.unwrap_or_else(|| {
        overrides.push(((*first).to_owned(), Value::Table(Table::new())));
        overrides.len() - 1
    });
    let slot = &mut overrides[index].1;
    let mut node = slot
        .as_table_mut()
        .ok_or_else(|| table_conflict(key, first))?;
    let (last, tables) = rest.split_last().expect("rest is not empty in this branch");
    for name in tables {
        node = node
            .entry((*name).to_owned())
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .ok_or_else(|| table_conflict(key, name))?;
    }
    if node.get(*last).is_some_and(Value::is_table) {
        return Err(format!(
            "{} is a table; set one of its keys instead",
            py_repr(key)
        ));
    }
    node.insert((*last).to_owned(), value);
    Ok(())
}

fn table_conflict(key: &str, name: &str) -> String {
    format!(
        "{}: {} is set to a value and also used as a table",
        py_repr(key),
        py_repr(name)
    )
}

fn parse_overrides(parts: &[String]) -> Result<Vec<(String, Value)>, String> {
    let mut overrides = Vec::new();
    for part in parts {
        let (key, value) = match part.split_once('=') {
            Some((key, value)) if !key.trim().is_empty() && !value.trim().is_empty() => {
                (key.trim(), value.trim())
            }
            _ => return Err(format!("expected KEY=VALUE, got {}", py_repr(part))),
        };
        set_dotted(&mut overrides, key, parse_value(value))?;
    }
    Ok(overrides)
}

/// Parse `"minimax,depth=2"` into its name and overrides.
///
/// # Errors
///
/// A message in Python's wording for an empty name, a name containing `=`
/// or a part that is not `KEY=VALUE`.
pub fn parse(text: &str) -> Result<PlayerSpec, String> {
    let parts = split_parts(text);
    let (name, rest) = parts
        .split_first()
        .expect("split_parts always yields at least one part");
    if name.is_empty() || name.contains('=') {
        return Err(format!(
            "Invalid brain {}: expected NAME[,KEY=VALUE...]",
            py_repr(text)
        ));
    }
    let overrides =
        parse_overrides(rest).map_err(|e| format!("Invalid brain {}: {e}", py_repr(text)))?;
    Ok(PlayerSpec {
        name: name.clone(),
        overrides,
    })
}

/// Every name a player can have: brain types (also those not ported yet),
/// `keyboard` and the aliases in `brains`, sorted.
pub fn available_names(brains: &Table) -> Vec<String> {
    let mut names: Vec<String> = AVAILABLE_TYPES
        .iter()
        .chain(PLANNED_TYPES.iter())
        .chain(std::iter::once(&KEYBOARD))
        .map(|s| (*s).to_owned())
        .chain(brains.keys().cloned())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The brain type `name` stands for, if it can be told without validation.
fn brain_type<'a>(name: &'a str, brains: &'a Table) -> Option<&'a str> {
    match brains.get(name) {
        Some(alias) => alias.as_table()?.get("type")?.as_str(),
        None => Some(name),
    }
}

/// Settings each brain type accepts, in Python's field order.
fn fields_of(brain_type: &str) -> &'static [&'static str] {
    match brain_type {
        "alphabeta" => &ALPHABETA_FIELDS,
        "alphabeta_basic" | "minimax" | "negamax" => &["depth", "evaluator", "move_generator"],
        _ => &[],
    }
}

/// The fields of Python's `AlphaBetaBrainSettings`, in its order.
const ALPHABETA_FIELDS: [&str; 28] = [
    "defence_policy",
    "depth",
    "top_candidates",
    "vcf_depth",
    "qs_vcf_depth",
    "threat_ordering",
    "threat_extensions",
    "null_move_pruning",
    "null_move_reduction",
    "lmr",
    "lmr_threshold",
    "lmr_min_depth",
    "early_game_radius",
    "early_game_threshold",
    "early_game_max_candidates",
    "early_game_lmr_threshold",
    "early_game_futility_margin",
    "max_candidates",
    "futility_margin",
    "eval_ordering_depth",
    "time_limit_s",
    "opening_book",
    "selective_pns_nodes",
    "vcf_breaker_pns_nodes",
    "vcf_breaker_time_s",
    "probe_threads",
    "evaluator",
    "move_generator",
];

/// Python's `check_overrides`: every key must be a setting of the brain and
/// a table only where the setting is a table (none in phase 1).
fn check_overrides(fields: &[&str], overrides: &[(String, Value)]) -> Result<(), String> {
    for (key, value) in overrides {
        if !fields.contains(&key.as_str()) {
            let mut valid = fields.to_vec();
            valid.sort_unstable();
            return Err(format!(
                "unknown setting {}; valid here: {}",
                py_repr(key),
                valid.join(", ")
            ));
        }
        if value.is_table() {
            return Err(format!("{} is a single value, not a table", py_repr(key)));
        }
    }
    Ok(())
}

/// Resolve a player against the `[brains]` table: the alias is validated
/// first, then the overrides are checked and applied, as in Python.
///
/// An `alphabeta` brain whose alias does not set `top_candidates` gets
/// `top_candidates` (`[diagnostics] top_candidates`), as Python's CLI does.
/// A setting of a feature not ported yet ([`NOT_PORTED`]) is checked on the
/// final settings, so an override can turn it off (`vcf_depth=0`).
///
/// # Errors
///
/// The reason, without the option name (the caller adds it).
pub fn resolve(
    spec: &PlayerSpec,
    brains: &Table,
    top_candidates: usize,
) -> Result<Resolved, String> {
    let name = spec.name.as_str();
    if brain_type(name, brains) == Some(KEYBOARD) {
        if let Some(Value::Table(alias)) = brains.get(name)
            && let Some(key) = alias.keys().find(|k| k.as_str() != "type")
        {
            return Err(format!("brains.{name}.{key}: unknown setting"));
        }
        check_overrides(&[], &spec.overrides)?;
        return Ok(Resolved::Keyboard);
    }
    let base_type = match resolve_spec(name, brains) {
        Ok(base) => base.brain_type(),
        Err(BrainError::InvalidSetting { reason, .. }) if reason == NOT_PORTED => "alphabeta",
        Err(err) => return Err(err.to_string()),
    };
    check_overrides(fields_of(base_type), &spec.overrides)?;

    let mut alias = match brains.get(name) {
        Some(Value::Table(alias)) => alias.clone(),
        _ => Table::from_iter([("type".to_owned(), Value::String(name.to_owned()))]),
    };
    if base_type == "alphabeta" && !alias.contains_key("top_candidates") {
        let n = i64::try_from(top_candidates).unwrap_or(i64::MAX);
        alias.insert("top_candidates".to_owned(), Value::Integer(n));
    }
    for (key, value) in &spec.overrides {
        alias.insert(key.clone(), value.clone());
    }
    let mut merged = brains.clone();
    merged.insert(name.to_owned(), Value::Table(alias));
    resolve_spec(name, &merged)
        .map(Resolved::Brain)
        .map_err(|e| override_error(name, &spec.overrides, &e))
}

/// An error on an override names the setting as typed (`depth: ...`), not
/// as the alias field (`brains.minimax.depth: ...`); other errors keep the
/// alias field.
fn override_error(name: &str, overrides: &[(String, Value)], error: &BrainError) -> String {
    match error {
        BrainError::InvalidSetting { field, reason } => {
            let prefix = format!("brains.{name}.");
            match field.strip_prefix(&prefix) {
                Some(key) if overrides.iter().any(|(k, _)| k == key) => format!("{key}: {reason}"),
                _ => error.to_string(),
            }
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use gomoku_brain::{EvaluatorName, MoveGeneratorName, SearchSettings};

    use super::*;

    fn brains(text: &str) -> Table {
        let table: Table = text.parse().expect("test TOML is valid");
        table
            .get("brains")
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default()
    }

    fn resolve_text(text: &str, table: &Table) -> Result<Resolved, String> {
        resolve(&parse(text)?, table, 10)
    }

    #[test]
    fn name_only() {
        let spec = parse("minimax").unwrap();
        assert_eq!(spec.name, "minimax");
        assert_eq!(spec.overrides, Vec::new());
    }

    #[test]
    fn values_are_toml_or_plain_words() {
        let spec =
            parse(" negamax , depth=2, evaluator=pattern_open3, x=\"a,b\", y=[1, 2]").unwrap();
        assert_eq!(spec.name, "negamax");
        assert_eq!(
            spec.overrides,
            vec![
                ("depth".to_owned(), Value::Integer(2)),
                (
                    "evaluator".to_owned(),
                    Value::String("pattern_open3".into())
                ),
                ("x".to_owned(), Value::String("a,b".into())),
                (
                    "y".to_owned(),
                    Value::Array(vec![Value::Integer(1), Value::Integer(2)])
                ),
            ]
        );
    }

    #[test]
    fn later_value_wins() {
        let spec = parse("minimax,depth=1,depth=3").unwrap();
        assert_eq!(
            spec.overrides,
            vec![("depth".to_owned(), Value::Integer(3))]
        );
    }

    #[test]
    fn malformed_specs_use_python_messages() {
        assert_eq!(
            parse("").unwrap_err(),
            "Invalid brain '': expected NAME[,KEY=VALUE...]"
        );
        assert_eq!(
            parse("depth=2").unwrap_err(),
            "Invalid brain 'depth=2': expected NAME[,KEY=VALUE...]"
        );
        assert_eq!(
            parse("minimax,depth").unwrap_err(),
            "Invalid brain 'minimax,depth': expected KEY=VALUE, got 'depth'"
        );
        assert_eq!(
            parse("minimax,depth=").unwrap_err(),
            "Invalid brain 'minimax,depth=': expected KEY=VALUE, got 'depth='"
        );
        assert_eq!(
            parse("minimax,=2").unwrap_err(),
            "Invalid brain 'minimax,=2': expected KEY=VALUE, got '=2'"
        );
        assert_eq!(
            parse("minimax,a=1,a.b=2").unwrap_err(),
            "Invalid brain 'minimax,a=1,a.b=2': 'a.b': 'a' is set to a value and also used as a table"
        );
        assert_eq!(
            parse("minimax,a.b=1,a=2").unwrap_err(),
            "Invalid brain 'minimax,a.b=1,a=2': 'a' is a table; set one of its keys instead"
        );
    }

    #[test]
    fn python_repr_quotes() {
        assert_eq!(py_repr("abc"), "'abc'");
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("a'\"b"), "'a\\'\"b'");
        assert_eq!(py_repr("a\\b"), "'a\\\\b'");
    }

    #[test]
    fn built_in_with_overrides() {
        let resolved = resolve_text("minimax,depth=2,evaluator=pattern_open3", &Table::new());
        let expected =
            SearchSettings::new(2, EvaluatorName::PatternOpen3, MoveGeneratorName::default())
                .unwrap();
        assert_eq!(resolved, Ok(Resolved::Brain(BrainSpec::Minimax(expected))));
    }

    #[test]
    fn overrides_apply_over_the_alias() {
        let table = brains(
            "[brains.strong]\ntype = \"negamax\"\ndepth = 4\nevaluator = \"pattern_open3\"\n",
        );
        let resolved = resolve_text("strong,depth=2", &table).unwrap();
        let expected =
            SearchSettings::new(2, EvaluatorName::PatternOpen3, MoveGeneratorName::default())
                .unwrap();
        assert_eq!(resolved, Resolved::Brain(BrainSpec::Negamax(expected)));
        let plain = resolve_text("strong", &table).unwrap();
        assert_eq!(plain.settings_json()["depth"], Json::from(4));
    }

    #[test]
    fn keyboard_and_random_have_no_settings() {
        assert_eq!(
            resolve_text("keyboard", &Table::new()),
            Ok(Resolved::Keyboard)
        );
        assert_eq!(
            resolve_text("keyboard,depth=2", &Table::new()).unwrap_err(),
            "unknown setting 'depth'; valid here: "
        );
        assert_eq!(
            resolve_text("random,depth=2", &Table::new()).unwrap_err(),
            "unknown setting 'depth'; valid here: "
        );
        let table = brains("[brains.me]\ntype = \"keyboard\"\n");
        assert_eq!(resolve_text("me", &table), Ok(Resolved::Keyboard));
        let table = brains("[brains.me]\ntype = \"keyboard\"\nspeed = 1\n");
        assert_eq!(
            resolve_text("me", &table).unwrap_err(),
            "brains.me.speed: unknown setting"
        );
    }

    #[test]
    fn unknown_and_dotted_keys() {
        assert_eq!(
            resolve_text("minimax,dept=2", &Table::new()).unwrap_err(),
            "unknown setting 'dept'; valid here: depth, evaluator, move_generator"
        );
        assert_eq!(
            resolve_text("minimax,fallback.depth=2", &Table::new()).unwrap_err(),
            "unknown setting 'fallback'; valid here: depth, evaluator, move_generator"
        );
        assert_eq!(
            resolve_text("minimax,depth.x=2", &Table::new()).unwrap_err(),
            "'depth' is a single value, not a table"
        );
    }

    #[test]
    fn invalid_values() {
        assert_eq!(
            resolve_text("minimax,depth=11", &Table::new()).unwrap_err(),
            "depth: must be 1-10"
        );
        assert_eq!(
            resolve_text("minimax,depth=deep", &Table::new()).unwrap_err(),
            "depth: expected an integer"
        );
        assert!(
            resolve_text("minimax,evaluator=nope", &Table::new())
                .unwrap_err()
                .starts_with("unknown evaluator \"nope\"")
        );
        // pydantic's lax int: `true` is 1, as in gomoku.toml.
        let resolved = resolve_text("minimax,depth=true", &Table::new()).unwrap();
        assert_eq!(resolved.settings_json()["depth"], Json::from(1));
    }

    #[test]
    fn invalid_alias_is_reported_before_overrides() {
        let table = brains("[brains.bad]\ntype = \"minimax\"\ndepth = 0\n");
        assert_eq!(
            resolve_text("bad,depth=2", &table).unwrap_err(),
            "brains.bad.depth: must be 1-10"
        );
    }

    #[test]
    fn recording_settings_follow_python_field_order() {
        let resolved = resolve_text("minimax,depth=2", &Table::new()).unwrap();
        let json = serde_json::to_string(&resolved.settings_json()).unwrap();
        assert_eq!(
            json,
            r#"{"depth":2,"evaluator":"pattern","move_generator":"radius"}"#
        );
        let random = resolve_text("random", &Table::new()).unwrap();
        assert_eq!(random.settings_json(), Map::new());
        assert_eq!(Resolved::Keyboard.settings_json(), Map::new());
    }

    #[test]
    fn alphabeta_recording_settings_are_pythons_model_dump() {
        let resolved = resolve(&parse("alphabeta,depth=2").unwrap(), &Table::new(), 7).unwrap();
        let json = serde_json::to_string(&resolved.settings_json()).unwrap();
        // Python's AlphaBetaBrainSettings(depth=2, top_candidates=7).model_dump().
        assert_eq!(
            json,
            concat!(
                r#"{"defence_policy":"baseline","depth":2,"top_candidates":7,"vcf_depth":0,"#,
                r#""qs_vcf_depth":0,"threat_ordering":true,"threat_extensions":0,"#,
                r#""null_move_pruning":false,"null_move_reduction":2,"lmr":false,"#,
                r#""lmr_threshold":3,"lmr_min_depth":3,"early_game_radius":1,"#,
                r#""early_game_threshold":6,"early_game_max_candidates":10,"#,
                r#""early_game_lmr_threshold":2,"early_game_futility_margin":800,"#,
                r#""max_candidates":20,"futility_margin":1500,"eval_ordering_depth":3,"#,
                r#""time_limit_s":0.0,"opening_book":"","selective_pns_nodes":0,"#,
                r#""vcf_breaker_pns_nodes":0,"vcf_breaker_time_s":2.0,"probe_threads":1,"#,
                r#""evaluator":"pattern","move_generator":"radius"}"#
            )
        );
    }

    #[test]
    fn alphabeta_top_candidates_come_from_diagnostics_unless_set() {
        let top = |text: &str, table: &Table| match resolve(&parse(text).unwrap(), table, 7) {
            Ok(Resolved::Brain(BrainSpec::AlphaBeta(s))) => s.top_candidates,
            other => panic!("{text}: {other:?}"),
        };
        let table = brains("[brains.ab]\ntype = \"alphabeta\"\ntop_candidates = 3\n");
        assert_eq!(top("alphabeta", &Table::new()), 7);
        assert_eq!(top("ab", &table), 3);
        assert_eq!(top("alphabeta,top_candidates=4", &Table::new()), 4);
        assert_eq!(top("ab,top_candidates=5", &table), 5);
    }

    #[test]
    fn overrides_can_turn_off_settings_not_ported_yet() {
        let table = brains(
            "[brains.alphabeta]\ntype = \"alphabeta\"\nvcf_depth = 20\nqs_vcf_depth = 6\n\
             time_limit_s = 120.0\ndepth = 6\n",
        );
        assert_eq!(
            resolve_text("alphabeta", &table).unwrap_err(),
            format!("brains.alphabeta.vcf_depth: {NOT_PORTED}")
        );
        assert_eq!(
            resolve_text("alphabeta,vcf_depth=0", &table).unwrap_err(),
            format!("brains.alphabeta.qs_vcf_depth: {NOT_PORTED}")
        );
        let Ok(Resolved::Brain(BrainSpec::AlphaBeta(timed))) =
            resolve_text("alphabeta,vcf_depth=0,qs_vcf_depth=0", &table)
        else {
            panic!("the time limit is ported (#20)");
        };
        assert_eq!(timed.time_limit_s, 120.0);
        let Ok(Resolved::Brain(BrainSpec::AlphaBeta(s))) = resolve_text(
            "alphabeta,vcf_depth=0,qs_vcf_depth=0,time_limit_s=0",
            &table,
        ) else {
            panic!("the overrides turn the features off");
        };
        assert_eq!(s.depth, 6);
        assert_eq!(
            resolve_text("alphabeta,vcf_dept=0", &table)
                .unwrap_err()
                .split(';')
                .next(),
            Some("unknown setting 'vcf_dept'")
        );
    }

    #[test]
    fn available_names_include_keyboard_and_aliases() {
        let table = brains("[brains.fast]\ntype = \"minimax\"\ndepth = 1\n");
        assert_eq!(
            available_names(&table).join(", "),
            "alphabeta, alphabeta_basic, fast, keyboard, mcts, minimax, negamax, random, threat"
        );
    }
}

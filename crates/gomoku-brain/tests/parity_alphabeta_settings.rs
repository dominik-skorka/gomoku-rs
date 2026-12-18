//! `alphabeta` settings validation against Python's pydantic model
//! (`alphabeta_settings.json`, #19).
//!
//! A table Python accepts must give the same settings, unless it sets a
//! feature not ported yet (a file `opening_book`, `probe_threads` above
//! 1): then the first such field (in Python's order) is rejected with
//! [`NOT_PORTED`]. A table Python rejects must fail on one
//! of Python's error fields.

mod common;

use gomoku_brain::{AlphaBetaSettings, BrainError, BrainSpec, NOT_PORTED, resolve_spec};
use serde_json::{Value as Json, json};
use toml::{Table, Value};

fn to_toml(value: &Json) -> Value {
    match value {
        Json::Bool(b) => Value::Boolean(*b),
        Json::Number(n) => n
            .as_i64()
            .map_or_else(|| Value::Float(n.as_f64().expect("number")), Value::Integer),
        Json::String(s) => Value::String(s.clone()),
        Json::Array(items) => Value::Array(items.iter().map(to_toml).collect()),
        other => panic!("not representable in TOML: {other}"),
    }
}

/// Rust's settings as Python's `model_dump()` names them (`opening_book`
/// is not stored: only `""` is accepted).
fn dump(s: &AlphaBetaSettings) -> Json {
    json!({
        "defence_policy": s.defence_policy.name(),
        "depth": s.depth,
        "top_candidates": s.top_candidates,
        "vcf_depth": s.vcf_depth,
        "qs_vcf_depth": s.qs_vcf_depth,
        "threat_ordering": s.threat_ordering,
        "threat_extensions": s.threat_extensions,
        "null_move_pruning": s.null_move_pruning,
        "null_move_reduction": s.null_move_reduction,
        "lmr": s.lmr,
        "lmr_threshold": s.lmr_threshold,
        "lmr_min_depth": s.lmr_min_depth,
        "early_game_radius": s.early_game_radius,
        "early_game_threshold": s.early_game_threshold,
        "early_game_max_candidates": s.early_game_max_candidates,
        "early_game_lmr_threshold": s.early_game_lmr_threshold,
        "early_game_futility_margin": s.early_game_futility_margin,
        "max_candidates": s.max_candidates,
        "futility_margin": s.futility_margin,
        "eval_ordering_depth": s.eval_ordering_depth,
        "time_limit_s": s.time_limit_s,
        "opening_book": "",
        "selective_pns_nodes": s.selective_pns_nodes,
        "vcf_breaker_pns_nodes": s.vcf_breaker_pns_nodes,
        "vcf_breaker_time_s": s.vcf_breaker_time_s,
        "probe_threads": s.probe_threads,
        "evaluator": s.evaluator.name(),
        "move_generator": s.move_generator.name(),
    })
}

/// The first field Python accepted that the Rust port rejects, in
/// Python's field order.
fn first_not_ported(valid: &Json) -> Option<&'static str> {
    let set = |field: &str| match &valid[field] {
        Json::Number(n) if field == "probe_threads" => n.as_u64() != Some(1),
        Json::Number(n) => n.as_f64() != Some(0.0),
        Json::String(s) => !s.is_empty(),
        other => panic!("{field}: {other}"),
    };
    ["opening_book", "probe_threads"]
        .into_iter()
        .find(|field| set(field))
}

/// The field a Rust error is about, without the alias prefix.
fn error_field(error: &BrainError) -> String {
    match error {
        BrainError::InvalidSetting { field, .. } => field
            .strip_prefix("brains.alias.")
            .unwrap_or(field)
            .to_owned(),
        BrainError::UnknownEvaluator { .. } => "evaluator".to_owned(),
        BrainError::UnknownMoveGenerator { .. } => "move_generator".to_owned(),
        other => panic!("unexpected error {other:?}"),
    }
}

#[test]
fn alphabeta_settings_verdicts_match_python() {
    let fixture = common::load("alphabeta_settings.json");
    let cases = common::rows(&fixture, "cases");
    assert_eq!(cases.len(), 147);
    let (mut accepted, mut not_ported, mut rejected) = (0, 0, 0);
    for case in cases {
        let mut alias = Table::new();
        alias.insert("type".into(), Value::String("alphabeta".into()));
        for (key, value) in case["settings"].as_object().expect("settings") {
            alias.insert(key.clone(), to_toml(value));
        }
        let brains = Table::from_iter([("alias".to_owned(), Value::Table(alias))]);
        let resolved = resolve_spec("alias", &brains);
        let valid = &case["valid"];
        if valid.is_null() {
            let errors = case["errors"].as_array().expect("errors");
            let err = resolved.expect_err(&case.to_string());
            let field = error_field(&err);
            assert!(
                errors.iter().any(|e| e == field.as_str()),
                "{case}: Rust rejected {field} ({err})"
            );
            rejected += 1;
        } else if let Some(field) = first_not_ported(valid) {
            assert_eq!(
                resolved,
                Err(BrainError::InvalidSetting {
                    field: format!("brains.alias.{field}"),
                    reason: NOT_PORTED.to_owned(),
                }),
                "{case}"
            );
            not_ported += 1;
        } else {
            let Ok(BrainSpec::AlphaBeta(settings)) = &resolved else {
                panic!("{case}: Rust gave {resolved:?}");
            };
            assert_eq!(&dump(settings), valid, "{case}");
            accepted += 1;
        }
    }
    println!("{accepted} accepted, {not_ported} not ported, {rejected} rejected");
    // Exact counts: a case changing category shows. The three tables with
    // only `time_limit_s` not ported moved to "accepted" with #20. With #33
    // six tables with only VCF/PNS fields not ported (both shipped aliases
    // among them) moved to "accepted", and two with `probe_threads` above 1
    // moved from "accepted" to "not ported".
    assert_eq!((accepted, not_ported, rejected), (83, 3, 61));
}

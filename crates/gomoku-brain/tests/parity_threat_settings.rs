//! `threat` settings validation against Python's pydantic model
//! (`threat_settings.json`, #32).
//!
//! A table Python accepts must give the same settings, unless it sets a
//! feature not ported yet: `probe_threads` above 1, then the fallback's
//! file `opening_book` or `probe_threads` above 1 (in Python's order),
//! rejected with [`NOT_PORTED`].
//! A table Python rejects must fail on one of Python's error fields (the
//! dotted path of a nested table).

mod common;

use gomoku_brain::{
    AlphaBetaSettings, BrainError, BrainSpec, NOT_PORTED, ThreatAttack, ThreatSettings,
    resolve_spec,
};
use serde_json::{Value as Json, json};

fn attack(a: ThreatAttack) -> Json {
    json!({
        "fours": a.fours,
        "split_fours": a.split_fours,
        "threes": a.threes,
        "split_threes": a.split_threes,
    })
}

/// The fallback as Python's `model_dump()` names it (`opening_book` is not
/// stored: only `""` is accepted).
fn fallback(s: &AlphaBetaSettings) -> Json {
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

/// Rust's settings as Python's `model_dump()` names them.
fn dump(s: &ThreatSettings) -> Json {
    let d = &s.threats.defence;
    json!({
        "defence_policy": s.defence_policy.name(),
        "depth": s.depth,
        "vcf_depth": s.vcf_depth,
        "vct_depth": s.vct_depth,
        "threat_search": s.threat_search.name(),
        "pns_nodes": s.pns_nodes,
        "time_limit_s": s.time_limit_s,
        "pns_time_s": s.pns_time_s,
        "probe_threads": s.probe_threads,
        "threats": {
            "own": attack(s.threats.own),
            "opponent": attack(s.threats.opponent),
            "defence": {
                "block_fours": d.block_fours,
                "block_threes": d.block_threes,
                "counter_fours": d.counter_fours,
                "split_counter_fours": d.split_counter_fours,
                "counter_threes": d.counter_threes,
                "split_counter_threes": d.split_counter_threes,
                "unblockable_four_defences": d.unblockable_four_defences,
            },
            "forks": {"split": s.threats.forks.split},
        },
        "fallback": s.fallback.as_ref().map_or(Json::Null, fallback),
    })
}

/// The first field Python accepted that the Rust port rejects, in
/// Python's field order.
fn first_not_ported(valid: &Json) -> Option<String> {
    if valid["probe_threads"].as_u64() != Some(1) {
        return Some("probe_threads".to_owned());
    }
    let fallback = &valid["fallback"];
    if fallback.is_null() {
        return None;
    }
    let set = |field: &str| match &fallback[field] {
        Json::Number(n) if field == "probe_threads" => n.as_u64() != Some(1),
        Json::Number(n) => n.as_f64() != Some(0.0),
        Json::String(s) => !s.is_empty(),
        other => panic!("{field}: {other}"),
    };
    ["opening_book", "probe_threads"]
        .into_iter()
        .find(|field| set(field))
        .map(|field| format!("fallback.{field}"))
}

/// The field a Rust error is about, without the alias prefix.
fn error_field(error: &BrainError) -> String {
    match error {
        BrainError::InvalidSetting { field, .. } => field
            .strip_prefix("brains.alias.")
            .unwrap_or(field)
            .to_owned(),
        BrainError::UnknownEvaluator { .. } => "fallback.evaluator".to_owned(),
        BrainError::UnknownMoveGenerator { .. } => "fallback.move_generator".to_owned(),
        other => panic!("unexpected error {other:?}"),
    }
}

#[test]
fn threat_settings_verdicts_match_python() {
    let fixture = common::load("threat_settings.json");
    let cases = common::rows(&fixture, "cases");
    assert_eq!(cases.len(), 72);
    let (mut accepted, mut not_ported, mut rejected) = (0, 0, 0);
    for case in cases {
        let resolved = resolve_spec("alias", &common::alias_table("threat", &case["settings"]));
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
            let Ok(BrainSpec::Threat(settings)) = &resolved else {
                panic!("{case}: Rust gave {resolved:?}");
            };
            assert_eq!(&dump(settings), valid, "{case}");
            accepted += 1;
        }
    }
    println!("{accepted} accepted, {not_ported} not ported, {rejected} rejected");
    // Exact counts: a case changing category shows. The three tables with
    // only fallback VCF/PNS fields not ported moved to "accepted" with #33.
    assert_eq!((accepted, not_ported, rejected), (40, 3, 29));
}

#[test]
fn the_fallback_depth_follows_pythons_resolve_brain() {
    // No table: the top-level depth.
    let plain = common::threat_settings(&json!({"depth": 6}));
    assert_eq!(plain.fallback_settings().depth, 6);
    // A table without depth: its default 4, as Python's resolve_brain
    // passes the table's full model_dump().
    let table = common::threat_settings(&json!({"depth": 6, "fallback": {"max_candidates": 12}}));
    assert_eq!(table.fallback_settings().depth, 4);
    assert_eq!(table.fallback_settings().max_candidates, 12);
    let set = common::threat_settings(&json!({"depth": 6, "fallback": {"depth": 2}}));
    assert_eq!(set.fallback_settings().depth, 2);
}

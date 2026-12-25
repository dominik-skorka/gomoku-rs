//! Brain settings validation against Python's pydantic models (`brain_settings.json`).

mod common;

use gomoku_brain::{BrainSpec, resolve_spec};
use serde_json::Value as Json;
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

#[test]
fn settings_verdicts_match_python() {
    let fixture = common::load("brain_settings.json");
    let cases = common::rows(&fixture, "cases");
    assert!(cases.len() > 60);
    for case in cases {
        let brain = case["brain"].as_str().expect("brain");
        let mut alias = Table::new();
        alias.insert("type".into(), Value::String(brain.into()));
        for (key, value) in case["settings"].as_object().expect("settings") {
            alias.insert(key.clone(), to_toml(value));
        }
        let mut brains = Table::new();
        brains.insert("alias".into(), Value::Table(alias));
        let resolved = resolve_spec("alias", &brains);
        let expected = &case["valid"];
        match (&resolved, expected) {
            (Err(_), Json::Null) | (Ok(BrainSpec::Random), Json::Object(_))
                if brain == "random" => {}
            (Err(_), Json::Null) => {}
            (Ok(BrainSpec::Minimax(s) | BrainSpec::Negamax(s)), Json::Object(_)) => {
                assert_eq!(resolved.as_ref().unwrap().brain_type(), brain, "{case}");
                assert_eq!(
                    u64::from(s.search.depth()),
                    expected["depth"].as_u64().unwrap(),
                    "{case}"
                );
                assert_eq!(s.search.evaluator.name(), expected["evaluator"], "{case}");
                assert_eq!(
                    s.search.move_generator.name(),
                    expected["move_generator"],
                    "{case}"
                );
            }
            _ => panic!("{case}: Rust gave {resolved:?}"),
        }
    }
}

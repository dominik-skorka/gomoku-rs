//! The published JSON Schemas against the parser of `gomoku.toml`: what a
//! schema allows is accepted and stored, what lies just outside is refused.

use gomoku_brain::{
    AVAILABLE_TYPES, resolve_spec, server_only_settings, setting_names, settings_schema,
};
use serde_json::Value as Json;
use toml::{Table, Value};

/// The settings of a `brain_type` brain with only the setting at `path` set.
fn resolved(brain_type: &str, path: &[String], value: &Value) -> Option<Json> {
    let mut value = value.clone();
    for key in path.iter().rev() {
        value = Value::Table(Table::from_iter([(key.clone(), value)]));
    }
    let mut alias = value.as_table().unwrap().clone();
    alias.insert("type".to_owned(), brain_type.into());
    let brains = Table::from_iter([("alias".to_owned(), Value::Table(alias))]);
    let settings = resolve_spec("alias", &brains).ok()?.settings_json();
    Some(settings.into())
}

fn accepts(brain_type: &str, path: &[String], value: &Value) {
    let settings = resolved(brain_type, path, value)
        .unwrap_or_else(|| panic!("{brain_type} {path:?} refuses {value}"));
    let stored = settings.pointer(&format!("/{}", path.join("/"))).unwrap();
    assert_eq!(
        stored,
        &serde_json::to_value(value).unwrap(),
        "{brain_type} {path:?}"
    );
}

fn refuses(brain_type: &str, path: &[String], value: &Value) {
    assert_eq!(
        resolved(brain_type, path, value),
        None,
        "{brain_type} {path:?} accepts {value}"
    );
}

/// Checks every setting of `table`, a schema of an object. Returns how many.
fn check(brain_type: &str, root: &Json, table: &Json, path: &mut Vec<String>) -> usize {
    let mut count = 0;
    let properties = table["properties"].as_object().unwrap();
    for (name, setting) in properties {
        path.push(name.clone());
        let reference = setting
            .get("$ref")
            .or_else(|| setting.pointer("/anyOf/0/$ref"));
        let setting = match reference {
            Some(reference) => {
                let pointer = reference.as_str().unwrap().trim_start_matches('#');
                root.pointer(pointer).unwrap()
            }
            None => setting,
        };
        let own = &properties[name];
        match setting["type"].as_str().unwrap() {
            "object" => count += check(brain_type, root, setting, path),
            kind => {
                count += 1;
                check_value(brain_type, path, kind, own);
            }
        }
        path.pop();
    }
    path.push("no_such_setting".to_owned());
    refuses(brain_type, path, &Value::Integer(1));
    path.pop();
    count
}

fn check_value(brain_type: &str, path: &[String], kind: &str, setting: &Json) {
    let default = &setting["default"];
    match kind {
        "integer" => {
            let limit = |key: &str| setting[key].as_i64().unwrap();
            let (min, max) = (limit("minimum"), limit("maximum"));
            for value in [default.as_i64().unwrap(), min, max] {
                accepts(brain_type, path, &Value::Integer(value));
            }
            for value in [min - 1, max + 1] {
                refuses(brain_type, path, &Value::Integer(value));
            }
        }
        "number" => {
            let limit = |key: &str| setting[key].as_f64().unwrap();
            let (min, max) = (limit("minimum"), limit("maximum"));
            for value in [default.as_f64().unwrap(), min, max] {
                accepts(brain_type, path, &Value::Float(value));
            }
            for value in [min.next_down(), max.next_up()] {
                refuses(brain_type, path, &Value::Float(value));
            }
        }
        "boolean" => {
            assert!(default.is_boolean());
            for value in [false, true] {
                accepts(brain_type, path, &Value::Boolean(value));
            }
            refuses(brain_type, path, &Value::Integer(2));
        }
        "string" => {
            let default = default.as_str().unwrap();
            let names = setting["pattern"]
                .as_str()
                .map_or(vec![default], |pattern| {
                    let names = pattern.strip_prefix("^(").unwrap();
                    names.strip_suffix(")$").unwrap().split('|').collect()
                });
            assert!(names.contains(&default));
            for name in names {
                accepts(brain_type, path, &Value::String(name.to_owned()));
            }
            refuses(brain_type, path, &Value::String("no_such_name".to_owned()));
        }
        other => panic!("{path:?} has type {other}"),
    }
}

#[test]
fn schemas_state_what_the_parser_accepts() {
    let counts = AVAILABLE_TYPES.map(|brain_type| {
        let schema = settings_schema(brain_type).unwrap();
        check(brain_type, &schema, &schema, &mut Vec::new())
    });
    // Without the server-only settings: 3 of alphabeta, 2 + 3 of threat.
    // threat has 8 of its own, 16 threat flags and the 25 of its fallback.
    assert_eq!(counts, [25, 3, 4, 4, 0, 49, 1]);
}

#[test]
fn schema_defaults_are_the_settings_of_a_brain_without_a_table() {
    for brain_type in AVAILABLE_TYPES {
        let schema = settings_schema(brain_type).unwrap();
        let settings = resolve_spec(brain_type, &Table::new())
            .unwrap()
            .settings_json();
        for (name, setting) in schema["properties"].as_object().unwrap() {
            // `threats` has no default of its own, only its fields have.
            if let Some(default) = setting.get("default") {
                assert_eq!(default, &settings[name], "{brain_type} {name}");
            }
        }
    }
}

#[test]
fn names_and_server_only_settings_follow_the_tables() {
    for brain_type in AVAILABLE_TYPES {
        let settings = resolve_spec(brain_type, &Table::new())
            .unwrap()
            .settings_json();
        let names: Vec<&str> = settings.keys().map(String::as_str).collect();
        assert_eq!(setting_names(brain_type, &[]), Some(names));
    }
    assert_eq!(
        server_only_settings("threat"),
        [
            vec!["defence_policy"],
            vec!["defence_search_time_s"],
            vec!["fallback", "defence_policy"],
            vec!["fallback", "top_candidates"],
            vec!["fallback", "opening_book"],
        ]
    );
    assert_eq!(
        server_only_settings("alphabeta"),
        [["defence_policy"], ["top_candidates"], ["opening_book"]]
    );
    for brain_type in ["alphabeta_basic", "minimax", "negamax", "random", "mcts"] {
        assert_eq!(server_only_settings(brain_type), Vec::<Vec<&str>>::new());
    }
    assert_eq!(setting_names("mcts", &[]), None);
    assert_eq!(settings_schema("mcts"), None);
}

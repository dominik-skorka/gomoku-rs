//! `[api]` settings from environment variables, with Python's names.

use gomoku_core::settings::{ApiSettings, Settings, env_name};

/// The `[api]` settings of `toml` with these variables on top.
fn api(toml: &str, variables: &[(&str, &str)]) -> Result<ApiSettings, String> {
    let api = Settings::from_toml_str(toml).unwrap().api;
    let value = |name: &str| {
        let variable = variables.iter().find(|(key, _)| *key == name);
        variable.map(|(_, value)| (*value).to_owned())
    };
    api.with_env(value).map_err(|error| error.to_string())
}

const FILE: &str = "[api]\nmax_time_limit_s = 5\nrate_limit_default = \"7/minute\"\n\
                    cors_origins = [\"http://a\"]\ntrusted_proxies = [\"192.0.2.1\"]\n";

#[test]
fn a_variable_overrides_its_setting_only() {
    let file = api(FILE, &[]).unwrap();
    assert_eq!(file, Settings::from_toml_str(FILE).unwrap().api);
    assert_eq!(file.trusted_proxies, ["192.0.2.1"]);

    let changed = api(
        FILE,
        &[
            ("GOMOKU_API__MAX_TIME_LIMIT_S", "2.5"),
            ("GOMOKU_API__RATE_LIMIT_COMPUTE", "60/minute"),
            ("GOMOKU_API__TRUSTED_PROXIES", r#"["10.0.0.0/8", "::1"]"#),
            // Settings of Python's logging, and no settings at all.
            ("GOMOKU_API__LOGFIRE_SEND", "true"),
            ("GOMOKU_GAME__BOARD_SIZE", "9"),
        ],
    );
    let expected = ApiSettings {
        max_time_limit_s: 2.5,
        rate_limit_compute: "60/minute".to_owned(),
        trusted_proxies: vec!["10.0.0.0/8".to_owned(), "::1".to_owned()],
        ..file
    };
    assert_eq!(changed, Ok(expected));
}

#[test]
fn an_empty_variable_is_a_value() {
    let changed = api(FILE, &[("GOMOKU_API__RATE_LIMIT_DEFAULT", "")]).unwrap();
    assert_eq!(changed.rate_limit_default, "");
    let changed = api(FILE, &[("GOMOKU_API__CORS_ORIGINS", "[]")]).unwrap();
    assert_eq!(changed.cors_origins, [""; 0]);
}

#[test]
fn an_error_names_the_variable() {
    for (name, value) in [
        ("GOMOKU_API__MAX_TIME_LIMIT_S", "601"),
        ("GOMOKU_API__MAX_TIME_LIMIT_S", "soon"),
        ("GOMOKU_API__MAX_TIME_LIMIT_S", ""),
        ("GOMOKU_API__CORS_ORIGINS", "http://a"),
        ("GOMOKU_API__CORS_ORIGINS", ""),
        ("GOMOKU_API__TRUSTED_PROXIES", "[1]"),
        ("GOMOKU_API__TRUSTED_PROXIES", r#"{"a": 1}"#),
    ] {
        let error = api(FILE, &[(name, value)]).unwrap_err();
        assert!(error.contains(name), "{value:?}: {error}");
    }
    assert_eq!(env_name("api.cors_origins"), "GOMOKU_API__CORS_ORIGINS");
}

#[test]
fn trusted_proxies_are_a_list_of_strings() {
    assert_eq!(ApiSettings::default().trusted_proxies, [""; 0]);
    for bad in ["\"192.0.2.1\"", "[1]", "true"] {
        let error = Settings::from_toml_str(&format!("[api]\ntrusted_proxies = {bad}\n"));
        assert_eq!(error.unwrap_err().field(), Some("api.trusted_proxies"));
    }
}

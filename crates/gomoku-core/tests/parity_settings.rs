//! `gomoku.toml` parsing against Python's `GomokuSettings` (settings.json),
//! and the Python repository's own `gomoku.toml`.

mod common;

use std::path::Path;

use common::{fixture_dir, load, num};
use gomoku_core::settings::Settings;

#[test]
fn settings_match_python() {
    let fixture = load("settings.json");
    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let parsed = Settings::from_toml_str(case["toml"].as_str().expect("toml"));
        if name == "board_size below range" {
            // 4x4 is a board in Rust (docs/PARITY.md).
            assert_eq!(parsed.expect(name).game.board_size, 4);
        } else if let Some(field) = case.get("error_field") {
            let error = parsed.expect_err(name);
            assert_eq!(error.field(), field.as_str(), "{name}: {error}");
        } else {
            let settings = parsed.unwrap_or_else(|e| panic!("{name}: {e}"));
            let expected = &case["result"];
            assert_eq!(
                settings.game.board_size,
                num(&expected["board_size"]),
                "{name}"
            );
            assert_eq!(
                settings.game.win_length,
                num(&expected["win_length"]),
                "{name}"
            );
            assert_eq!(
                settings.recording.enabled,
                expected["recording_enabled"].as_bool().unwrap(),
                "{name}"
            );
            assert_eq!(
                settings.recording.directory,
                Path::new(expected["recording_directory"].as_str().unwrap()),
                "{name}"
            );
        }
    }
}

#[test]
fn python_repository_config_loads() {
    let settings = Settings::from_file(&fixture_dir().join("settings/gomoku.toml"))
        .expect("Python gomoku.toml loads");
    assert_eq!(
        settings
            .game
            .config()
            .expect("valid game config")
            .board_size(),
        15
    );
    let aliases: Vec<&str> = settings.brains.keys().map(String::as_str).collect();
    assert_eq!(
        aliases,
        [
            "alphabeta",
            "alphabeta_depth_6",
            "mcts",
            "minimax",
            "negamax",
            "threat"
        ]
    );
}

//! Python recordings load in Rust, and Rust writes the same JSON for them.

mod common;

use std::fs;

use common::fixture_dir;
use gomoku_core::recorder::{GameRecord, load_record, md5_hex, to_json};
use gomoku_core::{Move, Stone};

#[test]
fn every_python_recording_loads_and_reserializes_identically() {
    let dir = fixture_dir().join("recordings");
    let mut count = 0;
    for entry in fs::read_dir(&dir).expect("recordings dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let record = load_record(&path).unwrap_or_else(|e| panic!("{e}"));
        let original = fs::read_to_string(&path).unwrap();
        assert_eq!(
            to_json(&record),
            original,
            "{} re-serialized differently",
            path.display()
        );
        let sum = path.with_extension("md5sum");
        if sum.exists() {
            let name = path.file_name().unwrap().to_str().unwrap();
            assert_eq!(
                fs::read_to_string(&sum).unwrap(),
                format!("{}  {name}\n", md5_hex(original.as_bytes()))
            );
        }
        count += 1;
    }
    assert_eq!(count, 3);
}

#[test]
fn a_recording_without_a_format_version_has_version_1() {
    let text = r#"{
        "started_at": "2026-04-05T15:00:00Z",
        "game_config": {"board_size": 15, "win_length": 5},
        "players": []
    }"#;
    let record: GameRecord = serde_json::from_str(text).unwrap();
    assert_eq!(record.format_version, 1);
}

#[test]
fn finished_python_recording_has_expected_content() {
    let record =
        load_record(&fixture_dir().join("recordings/gomoku_20260405_143012.json")).unwrap();
    assert_eq!(record.format_version, 1);
    assert_eq!(record.game_config.board_size(), 15);
    assert_eq!(record.players[0].provider, "alphabeta");
    assert_eq!(record.players[0].settings["depth"], 4);
    let keys: Vec<_> = record.players[0]
        .settings
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        ["depth", "time_limit_s", "evaluator", "move_generator"],
        "key order kept"
    );
    assert_eq!(record.moves.len(), 9);
    assert_eq!(record.moves[0].mv, Move::new(7, 7));
    assert_eq!(record.moves[1].think_time_ms, 1500);
    let result = record.result.expect("finished");
    assert_eq!(result.winner, Some(Stone::Black));
    assert_eq!(result.winning_moves.expect("line").len(), 5);
    assert!(record.ended_at.is_some());
}

#[test]
fn partial_python_recording_loads() {
    let record =
        load_record(&fixture_dir().join("recordings/gomoku_20260405_164501.json")).unwrap();
    assert!(record.result.is_none());
    assert!(record.ended_at.is_none());
    assert_eq!(record.moves.len(), 3);
}

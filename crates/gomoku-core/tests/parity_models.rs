//! Move notation and configuration validation against Python
//! (notation.json, config.json).

mod common;

use common::{coord, load, num};
use gomoku_core::{GameConfig, Move, Stone};

#[test]
fn notation_matches_python_for_every_cell() {
    let fixture = load("notation.json");
    let cells = fixture["cells"].as_array().expect("cells");
    assert_eq!(cells.len(), 625);
    for cell in cells {
        let mv = Move::new(coord(&cell[0]), coord(&cell[1]));
        assert_eq!(mv.position(), cell[2].as_str().expect("notation"), "{cell}");
    }
}

#[test]
fn config_validation_matches_python() {
    let fixture = load("config.json");
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() > 700);
    let mut only_in_rust = Vec::new();
    for case in cases {
        let (size, length): (usize, usize) = (num(&case["board_size"]), num(&case["win_length"]));
        let result = GameConfig::new(size, length);
        let valid = case["valid"].as_bool().expect("valid");
        if result.is_ok() && !valid {
            only_in_rust.push((size, length));
        } else {
            assert_eq!(result.is_ok(), valid, "{case}: {result:?}");
        }
    }
    // Python's smallest board is 5x5 (docs/PARITY.md).
    assert_eq!(only_in_rust, [(3, 3), (4, 3), (4, 4)]);
}

#[test]
fn stones_have_the_codes_of_the_recordings() {
    let codes = [Stone::Empty, Stone::Black, Stone::White].map(Some);
    assert_eq!([0, 1, 2].map(Stone::from_code), codes);
    assert_eq!(Stone::from_code(3), None);
}

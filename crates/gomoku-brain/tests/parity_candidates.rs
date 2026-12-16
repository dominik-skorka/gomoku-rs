//! `radius` candidates against Python (`candidates.json`).

mod common;

use gomoku_brain::candidates::{DEFAULT_RADIUS, radius};

#[test]
fn radius_candidates_match_python() {
    let positions = common::positions();
    let fixture = common::load("candidates.json");
    let rows = common::rows(&fixture, "positions");
    assert_eq!(rows.len(), positions.len());
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let expected: Vec<_> = row["candidates"]
            .as_array()
            .expect("candidates")
            .iter()
            .map(common::mv)
            .collect();
        assert_eq!(
            radius(&positions[id].board, DEFAULT_RADIUS),
            expected,
            "{id}"
        );
    }
}

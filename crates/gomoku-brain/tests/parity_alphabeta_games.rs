//! Whole games with `alphabeta` against Python (`alphabeta_games.json`,
//! #19): `alphabeta` against `negamax` in both colours and against itself.

mod common;

use gomoku_brain::{AlphaBetaBrain, AlphaBetaSettings, NegamaxBrain, SearchSettings};
use gomoku_core::{Game, GameConfig, Player, Stone};
use serde_json::Value;

fn brain(player: &Value) -> Box<dyn Player> {
    let depth = u8::try_from(common::num(&player["depth"])).expect("depth");
    match player["brain"].as_str().expect("brain") {
        "alphabeta" => Box::new(AlphaBetaBrain::new(AlphaBetaSettings {
            depth,
            ..AlphaBetaSettings::default()
        })),
        "negamax" => Box::new(NegamaxBrain::new(
            SearchSettings::with_depth(depth).expect("valid depth"),
        )),
        other => panic!("unexpected brain {other}"),
    }
}

#[test]
fn alphabeta_games_match_python() {
    let fixture = common::load("alphabeta_games.json");
    let games = common::rows(&fixture, "games");
    assert_eq!(games.len(), 10);
    for record in games {
        let mut black = brain(&record["black"]);
        let mut white = brain(&record["white"]);
        let config = GameConfig::new(common::num(&record["board_size"]), 5).expect("config");
        let mut game = Game::new(config, black.as_mut(), white.as_mut(), Vec::new());
        let result = game.play().expect("game ends");
        let moves: Vec<_> = game.history().iter().map(|(_, m)| *m).collect();
        let expected: Vec<_> = record["moves"]
            .as_array()
            .expect("moves")
            .iter()
            .map(common::mv)
            .collect();
        let label = format!(
            "{} vs {} on {}",
            record["black"]["brain"], record["white"]["brain"], record["board_size"]
        );
        assert_eq!(moves, expected, "{label}");
        let winner = record["result"]["winner"]
            .as_u64()
            .map(|c| Stone::from_code(c).expect("stone"));
        assert_eq!(result.winner, winner, "{label}");
    }
}

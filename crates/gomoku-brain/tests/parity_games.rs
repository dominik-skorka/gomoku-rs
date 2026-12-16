//! Whole minimax vs negamax games against Python (`brain_games.json`).

mod common;

use gomoku_brain::{MinimaxBrain, NegamaxBrain, SearchSettings};
use gomoku_core::{Game, GameConfig, Player, Stone};

fn brain(name: &str, depth: u8) -> Box<dyn Player> {
    let settings = SearchSettings::with_depth(depth).expect("valid depth");
    match name {
        "minimax" => Box::new(MinimaxBrain::new(settings)),
        "negamax" => Box::new(NegamaxBrain::new(settings)),
        other => panic!("unexpected brain {other}"),
    }
}

#[test]
fn games_match_python() {
    let fixture = common::load("brain_games.json");
    for record in common::rows(&fixture, "games") {
        let depth = u8::try_from(common::num(&record["depth"])).expect("depth");
        let mut black = brain(record["black"].as_str().expect("black"), depth);
        let mut white = brain(record["white"].as_str().expect("white"), depth);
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
        assert_eq!(
            moves, expected,
            "{} vs {} on {}",
            record["black"], record["white"], record["board_size"]
        );
        let winner = record["result"]["winner"]
            .as_u64()
            .map(|c| Stone::from_code(c).expect("stone"));
        assert_eq!(result.winner, winner);
    }
}

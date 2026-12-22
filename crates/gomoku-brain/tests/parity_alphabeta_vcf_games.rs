//! Whole games with Python's shipped `alphabeta` aliases against Python
//! (`alphabeta_vcf_games.json`, #33): `[brains.alphabeta]` and
//! `[brains.alphabeta_depth_6]` against `negamax` and `threat` on 9x9 and
//! 15x15, with one counting clock per game shared by every brain that
//! reads it.

mod common;

use std::cell::Cell;

use gomoku_brain::search_budget::Clock;
use gomoku_brain::{AlphaBetaBrain, NegamaxBrain, SearchSettings, ThreatBrain};
use gomoku_core::{Board, Game, GameConfig, Move, Player, Stone};
use serde_json::Value;

/// Seconds per clock read (Python's `TICK_S`).
const TICK_S: f64 = 1.0 / 4096.0;

/// A brain on the game's counting clock.
enum Counted<'c> {
    AlphaBeta(AlphaBetaBrain, Clock<'c>),
    Threat(ThreatBrain, Clock<'c>),
}

impl Player for Counted<'_> {
    fn name(&self) -> &'static str {
        match self {
            Self::AlphaBeta(..) => "alphabeta",
            Self::Threat(..) => "threat",
        }
    }

    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        match self {
            Self::AlphaBeta(brain, clock) => {
                brain
                    .search_with_clock(board, stone, *clock)
                    .expect("a move")
                    .best_move
            }
            Self::Threat(brain, clock) => brain
                .choose_with_clock(board, stone, *clock)
                .expect("a move"),
        }
    }
}

fn brain<'c>(player: &Value, clock: Clock<'c>) -> Box<dyn Player + 'c> {
    let params = &player["params"];
    match player["brain"].as_str().expect("brain") {
        "alphabeta" => Box::new(Counted::AlphaBeta(
            AlphaBetaBrain::new(common::alphabeta_spec(params)),
            clock,
        )),
        "threat" => Box::new(Counted::Threat(
            ThreatBrain::new(common::threat_settings(params)),
            clock,
        )),
        "negamax" => Box::new(NegamaxBrain::new(
            SearchSettings::with_depth(u8::try_from(common::num(&params["depth"])).expect("depth"))
                .expect("valid depth"),
        )),
        other => panic!("unexpected brain {other}"),
    }
}

#[test]
fn alphabeta_vcf_games_match_python() {
    let fixture = common::load("alphabeta_vcf_games.json");
    let games = common::rows(&fixture, "games");
    assert_eq!(games.len(), 8);
    for record in games {
        let reads = Cell::new(0_u64);
        let clock = || {
            reads.set(reads.get() + 1);
            u32::try_from(reads.get()).map_or(f64::INFINITY, f64::from) * TICK_S
        };
        let mut black = brain(&record["black"], &clock);
        let mut white = brain(&record["white"], &clock);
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
            record["black"]["params"], record["white"]["params"], record["board_size"]
        );
        assert_eq!(moves, expected, "{label}");
        let winner = record["result"]["winner"]
            .as_u64()
            .map(|c| Stone::from_code(c).expect("stone"));
        assert_eq!(result.winner, winner, "{label}");
        assert_eq!(
            reads.get(),
            record["reads"].as_u64().expect("reads"),
            "{label}"
        );
    }
}

//! Plays a short scripted game and records it, for the Rust-to-Python
//! recording round trip described in `docs/PARITY.md`.
//!
//! ```bash
//! cargo run -p gomoku-core --example record_scripted_game -- /tmp/gomoku-rs-roundtrip
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use gomoku_core::recorder::{GameRecorder, PlayerInfo};
use gomoku_core::{Board, Game, GameConfig, Move, Player, Stone};

struct Scripted(std::vec::IntoIter<Move>);

impl Player for Scripted {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn get_move(&mut self, _board: &Board, _stone: Stone) -> Move {
        self.0.next().expect("the script has a move for every turn")
    }
}

fn script(cells: &[(u8, u8)]) -> Scripted {
    Scripted(
        cells
            .iter()
            .map(|&(r, c)| Move::new(r, c))
            .collect::<Vec<_>>()
            .into_iter(),
    )
}

fn main() -> ExitCode {
    let Some(directory) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: record_scripted_game <directory>");
        return ExitCode::FAILURE;
    };
    let mut settings = serde_json::Map::new();
    settings.insert("depth".into(), 3.into());
    let players = vec![
        PlayerInfo {
            stone: Stone::Black,
            provider: "scripted".into(),
            settings,
        },
        PlayerInfo {
            stone: Stone::White,
            provider: "scripted".into(),
            settings: serde_json::Map::new(),
        },
    ];
    let config = GameConfig::default();
    let mut recorder = match GameRecorder::new(config, players, Some(&directory)) {
        Ok(recorder) => recorder,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut black = script(&[(7, 7), (7, 8), (7, 9), (7, 10), (7, 11)]);
    let mut white = script(&[(8, 7), (8, 8), (8, 9), (8, 10)]);
    let outcome = Game::new(config, &mut black, &mut white, vec![&mut recorder]).play();
    match outcome {
        Ok(result) => {
            println!(
                "{:?} wins; recording: {}",
                result.winner,
                recorder
                    .path()
                    .map_or_else(String::new, |p| p.display().to_string())
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

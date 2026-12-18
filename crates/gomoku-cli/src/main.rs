//! Command-line interface of the Gomoku engine (binary `gomoku`).
//!
//! Port of the phase 1 subset of the Python `gomoku-cli` package:
//! `gomoku play` and `gomoku playback`.

mod display;
mod engine;
mod keyboard;
mod play;
mod match_cmd;
mod playback;
mod pyfmt;
mod spec;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{CommandFactory, Parser, Subcommand};

/// An error of a command.
#[derive(Debug)]
pub enum CliError {
    /// An invalid option value: printed with usage, exit code 2 (like click).
    Usage {
        option: &'static str,
        message: String,
    },
    /// Anything else: printed on stderr, exit code 1.
    Failure(String),
}

/// Gomoku (Five in a Row) — play from the terminal.
#[derive(Debug, Parser)]
#[command(name = "gomoku", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
#[allow(clippy::doc_markdown, reason = "doc comments are the --help text")]
enum Command {
    /// Start a Gomoku game
    ///
    /// Brain settings can be changed for one game after the brain's name:
    ///   gomoku play --black minimax,depth=2 --white negamax,evaluator=pattern_open3
    /// Values are TOML values (8, true, "text") or plain words.
    /// Unknown keys are an error.
    #[command(verbatim_doc_comment)]
    Play(PlayArgs),
    /// Replay a recorded game from a JSON file.
    ///
    /// In a terminal: → next, ← previous, q quit. When stdin is not a
    /// terminal, lines n (next), p (previous) and q (quit); end of input quits.
    Playback(PlaybackArgs),
    /// Run one brain as a worker for match and review (JSON lines on
    /// stdin and stdout).
    #[command(hide = true)]
    Engine(EngineArgs),
}

#[derive(Debug, clap::Args)]
struct EngineArgs {
    /// Brain type or alias.
    #[arg(long, value_name = "NAME")]
    brain: String,
    /// Board size (N x N).
    #[arg(long, value_name = "N", default_value_t = 15)]
    size: usize,
    /// Path to gomoku.toml config file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Brain settings to change, as a JSON object.
    #[arg(long, value_name = "JSON")]
    overrides: Option<String>,
}

#[derive(Debug, clap::Args)]
#[allow(clippy::doc_markdown, reason = "doc comments are the --help text")]
struct PlayArgs {
    /// Move provider for Black: a brain name or alias from gomoku.toml,
    /// optionally with settings changed, e.g. minimax,depth=2.
    #[arg(long, value_name = "SPEC", default_value = "keyboard")]
    black: String,
    /// Move provider for White, in the same form as --black.
    #[arg(long, value_name = "SPEC", default_value = "random")]
    white: String,
    /// Board size (NxN) [default: from config].
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u8).range(5..=25))]
    board_size: Option<u8>,
    /// Path to gomoku.toml config file.
    #[arg(long, value_name = "PATH", value_parser = existing_file)]
    config: Option<PathBuf>,
    /// Record the game to a JSON file [default: from config].
    #[arg(long, overrides_with = "no_record")]
    record: bool,
    /// Do not record the game.
    #[arg(long, overrides_with = "record")]
    no_record: bool,
    /// Directory for recordings [default: from config].
    #[arg(long, value_name = "DIR")]
    record_dir: Option<PathBuf>,
    /// Seed random players (Black with N, White with N+1) to repeat a game
    /// (Rust only).
    #[arg(long, value_name = "N")]
    seed: Option<u64>,
}

#[derive(Debug, clap::Args)]
struct PlaybackArgs {
    /// The recording (JSON) to replay.
    #[arg(value_parser = existing_file)]
    file: PathBuf,
    /// Start playback from this move number.
    #[arg(
        long,
        value_name = "N",
        default_value_t = 1,
        allow_negative_numbers = true
    )]
    from_move: i64,
}

/// An existing file, as click's `Path(exists=True, dir_okay=False)`.
fn existing_file(value: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(value);
    if !path.exists() {
        Err(format!("Path '{value}' does not exist."))
    } else if path.is_dir() {
        Err(format!("File '{value}' is a directory."))
    } else {
        Ok(path)
    }
}

fn usage_error(subcommand: &str, option: &str, message: &str) -> ! {
    let mut command = Cli::command();
    command.build();
    let text = format!("invalid value for '{option}': {message}");
    match command.find_subcommand_mut(subcommand) {
        Some(sub) => sub.error(ErrorKind::ValueValidation, text).exit(),
        None => command.error(ErrorKind::ValueValidation, text).exit(),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let (subcommand, result) = match cli.command {
        Command::Play(args) => {
            let options = play::PlayOptions {
                black: args.black,
                white: args.white,
                board_size: args.board_size.map(usize::from),
                config: args.config,
                record: if args.record {
                    Some(true)
                } else if args.no_record {
                    Some(false)
                } else {
                    None
                },
                record_dir: args.record_dir,
                seed: args.seed,
            };
            ("play", play::run(&options))
        }
        Command::Playback(args) => {
            let result = gomoku_core::recorder::load_record(&args.file)
                .map_err(|e| CliError::Failure(e.to_string()))
                .and_then(|record| playback::run(&record, args.from_move));
            ("playback", result)
        }
        Command::Engine(args) => {
            let options = engine::worker::WorkerOptions {
                brain: args.brain,
                size: args.size,
                config: args.config,
                overrides: args.overrides,
            };
            let result =
                engine::worker::run(&options).map_err(|e| CliError::Failure(e.to_string()));
            ("engine", result)
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage { option, message }) => usage_error(subcommand, option, &message),
        Err(CliError::Failure(message)) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

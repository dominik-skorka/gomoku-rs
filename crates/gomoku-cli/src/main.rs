//! Command-line interface of the Gomoku engine (binary `gomoku`).
//!
//! Port of a subset of the Python `gomoku-cli` package: `gomoku play`,
//! `gomoku playback`, `gomoku match` and `gomoku review`.

mod display;
mod engine;
mod keyboard;
mod match_cmd;
mod play;
mod playback;
mod pyfmt;
mod review;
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
    Failure(Box<dyn std::error::Error + Send + Sync>),
    /// Exit code 1 after the command printed why (`match --fail-if-weaker`,
    /// a failed `review`).
    Silent,
}

/// Any error, or a message (`String` or `&str`), is a [`CliError::Failure`].
impl<E: Into<Box<dyn std::error::Error + Send + Sync>>> From<E> for CliError {
    fn from(error: E) -> Self {
        Self::Failure(error.into())
    }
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
    /// Play engine A against engine B and report who is stronger.
    ///
    /// Every opening is played twice with colours swapped. Use rev= to pit
    /// a git revision against the working tree, or config= to compare
    /// settings:
    ///
    ///   gomoku match --a brain=threat,rev=main --b brain=threat --games 40
    #[command(verbatim_doc_comment)]
    Match(MatchArgs),
    /// Play a few games and check every move for tactical blunders.
    ///
    /// A quick gate before a long match: A is the baseline, B the
    /// candidate. Each blunder is retried with larger settings and marked
    /// TUNING (a setting fixes it, at the cost shown) or BUG (the logic
    /// needs a fix). Exits with status 1 when B has more BUG blunders
    /// than A:
    ///
    ///   gomoku review --a brain=threat,rev=main,probe_threads=1 \
    ///     --b brain=threat,probe_threads=1 --oracle-nodes 1000000 --games 6 --jobs 3
    #[command(verbatim_doc_comment)]
    Review(ReviewArgs),
    /// Run one brain as a worker for match and review (JSON lines on
    /// stdin and stdout).
    #[command(hide = true)]
    Engine(EngineArgs),
}

#[derive(Debug, clap::Args)]
#[allow(clippy::doc_markdown, reason = "doc comments are the --help text")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent command-line flags"
)]
#[allow(
    rustdoc::broken_intra_doc_links,
    reason = "doc comments are the --help text, with Python's [,KEY=VALUE] syntax"
)]
struct MatchArgs {
    /// Engine A: brain=NAME[,rev=GIT_REV][,config=PATH][,KEY=VALUE...];
    /// KEY=VALUE changes a brain setting, as in play --black.
    #[arg(long = "a", value_name = "TEXT")]
    spec_a: String,
    /// Engine B, same format. Without rev= the working tree is used.
    #[arg(long = "b", value_name = "TEXT")]
    spec_b: String,
    /// Games to play (even).
    #[arg(long, value_name = "N", default_value_t = 20,
          value_parser = clap::value_parser!(u16).range(2..=10_000))]
    games: u16,
    /// Seed for the generated openings.
    #[arg(long, value_name = "N", default_value_t = 1)]
    seed: u64,
    /// Games played in parallel.
    #[arg(long, value_name = "N", default_value_t = 1,
          value_parser = clap::value_parser!(u8).range(1..=64))]
    jobs: u8,
    /// Board size (N x N).
    #[arg(long, value_name = "N", default_value_t = 15,
          value_parser = clap::value_parser!(u8).range(5..=25))]
    board_size: u8,
    /// Draw after this many moves.
    #[arg(long, value_name = "N", default_value_t = 150,
          value_parser = clap::value_parser!(u16).range(10..=625))]
    max_moves: u16,
    /// Stones per opening.
    #[arg(long, value_name = "N", default_value_t = 7,
          value_parser = clap::value_parser!(u8).range(0..=12))]
    opening_stones: u8,
    /// Radius around centre.
    #[arg(long, value_name = "N", default_value_t = 3,
          value_parser = clap::value_parser!(u8).range(1..=6))]
    opening_spread: u8,
    /// Reject openings where either colour already has a forced win
    /// [default].
    #[arg(long, overrides_with = "any_openings")]
    quiet_openings: bool,
    /// Keep openings where a colour already has a forced win.
    #[arg(long, overrides_with = "quiet_openings")]
    any_openings: bool,
    /// Seconds before an engine is failed.
    #[arg(long, value_name = "SECONDS", default_value_t = 600.0)]
    move_timeout: f64,
    /// Write all games as JSON.
    #[arg(long = "out", value_name = "PATH")]
    out: Option<PathBuf>,
    /// Exit with status 1 when B is significantly weaker than A (A's 95%
    /// score interval above 50%).
    #[arg(long)]
    fail_if_weaker: bool,
}

#[derive(Debug, clap::Args)]
#[allow(clippy::doc_markdown, reason = "doc comments are the --help text")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent command-line flags"
)]
#[allow(
    rustdoc::broken_intra_doc_links,
    reason = "doc comments are the --help text, with Python's [,KEY=VALUE] syntax"
)]
struct ReviewArgs {
    /// Baseline engine: brain=NAME[,rev=GIT_REV][,config=PATH][,KEY=VALUE...];
    /// KEY=VALUE changes a brain setting, as in play --black.
    #[arg(long = "a", value_name = "TEXT")]
    spec_a: String,
    /// Candidate engine, same format. Without rev= the working tree.
    #[arg(long = "b", value_name = "TEXT")]
    spec_b: String,
    /// Games to play (even).
    #[arg(long, value_name = "N", default_value_t = 6,
          value_parser = clap::value_parser!(u8).range(2..=200))]
    games: u8,
    /// Seed for the generated openings.
    #[arg(long, value_name = "N", default_value_t = 1)]
    seed: u64,
    /// Games reviewed in parallel.
    #[arg(long, value_name = "N", default_value_t = 1,
          value_parser = clap::value_parser!(u8).range(1..=64))]
    jobs: u8,
    /// Board size (N x N).
    #[arg(long, value_name = "N", default_value_t = 15,
          value_parser = clap::value_parser!(u8).range(5..=25))]
    board_size: u8,
    /// Draw after this many.
    #[arg(long, value_name = "N", default_value_t = 150,
          value_parser = clap::value_parser!(u16).range(10..=625))]
    max_moves: u16,
    /// Stones per opening.
    #[arg(long, value_name = "N", default_value_t = 7,
          value_parser = clap::value_parser!(u8).range(0..=12))]
    opening_stones: u8,
    /// Radius around centre.
    #[arg(long, value_name = "N", default_value_t = 3,
          value_parser = clap::value_parser!(u8).range(1..=6))]
    opening_spread: u8,
    /// Git revision whose proof search judges the moves, or 'worktree'
    /// (default: A's revision). Use worktree when B changes threat
    /// detection: an older oracle cannot see B's new threats.
    #[arg(long, value_name = "TEXT")]
    oracle_rev: Option<String>,
    /// Re-judge each blunder with B's own search; blunders the two
    /// disagree on are DISPUTED, not BUG [default].
    #[arg(long, overrides_with = "no_second_oracle")]
    second_oracle: bool,
    /// Do not re-judge blunders with B's own search.
    #[arg(long, overrides_with = "second_oracle")]
    no_second_oracle: bool,
    /// The oracle's node limit; set it above the brains' own limits.
    #[arg(long, value_name = "N", default_value_t = 200_000,
          value_parser = clap::value_parser!(u64).range(1_000..=10_000_000))]
    oracle_nodes: u64,
    /// The oracle's time limit, in seconds (0.1 to 600).
    #[arg(long, value_name = "SECONDS", default_value_t = 30.0, value_parser = oracle_time)]
    oracle_time: f64,
    /// Retry each blunder with larger settings to tell tuning issues from
    /// bugs [default].
    #[arg(long, overrides_with = "no_escalate")]
    escalate: bool,
    /// Do not retry blunders.
    #[arg(long, overrides_with = "escalate")]
    no_escalate: bool,
    /// Seconds allowed per retried move.
    #[arg(long, value_name = "SECONDS", default_value_t = 300.0)]
    escalate_timeout: f64,
    /// Seconds before an engine is failed.
    #[arg(long, value_name = "SECONDS", default_value_t = 600.0)]
    move_timeout: f64,
    /// Draw the position of each blunder in the report [default].
    #[arg(long, overrides_with = "no_boards")]
    boards: bool,
    /// Do not draw the positions.
    #[arg(long, overrides_with = "boards")]
    no_boards: bool,
    /// Write the review as JSON.
    #[arg(long = "out", value_name = "PATH")]
    out: Option<PathBuf>,
}

/// `--oracle-time`: a float from 0.1 to 600, as click's
/// `FloatRange(0.1, 600.0)`.
fn oracle_time(value: &str) -> Result<f64, String> {
    let seconds: f64 = value
        .trim()
        .parse()
        .map_err(|_| format!("'{value}' is not a valid float."))?;
    if (0.1..=600.0).contains(&seconds) {
        Ok(seconds)
    } else {
        Err(format!("{value} is not in the range 0.1<=x<=600.0."))
    }
}

#[derive(Debug, clap::Args)]
struct EngineArgs {
    /// Brain type or alias; without it the engine answers only status
    /// requests (the review oracle).
    #[arg(long, value_name = "NAME")]
    brain: Option<String>,
    /// Board size (N x N).
    #[arg(long, value_name = "N", default_value_t = 15)]
    size: usize,
    /// Path to gomoku.toml config file.
    #[arg(long, value_name = "PATH", requires = "brain")]
    config: Option<PathBuf>,
    /// Brain settings to change, as a JSON object.
    #[arg(long, value_name = "JSON", requires = "brain")]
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
                .map_err(CliError::from)
                .and_then(|record| playback::run(&record, args.from_move));
            ("playback", result)
        }
        Command::Match(args) => {
            let options = match_cmd::MatchOptions {
                a: args.spec_a,
                b: args.spec_b,
                games: usize::from(args.games),
                seed: args.seed,
                jobs: usize::from(args.jobs),
                board_size: usize::from(args.board_size),
                max_moves: usize::from(args.max_moves),
                opening_stones: usize::from(args.opening_stones),
                opening_spread: usize::from(args.opening_spread),
                quiet_openings: !args.any_openings,
                move_timeout: args.move_timeout,
                out: args.out,
                fail_if_weaker: args.fail_if_weaker,
            };
            ("match", match_cmd::run(&options))
        }
        Command::Review(args) => {
            let options = review::ReviewOptions {
                a: args.spec_a,
                b: args.spec_b,
                games: usize::from(args.games),
                seed: args.seed,
                jobs: usize::from(args.jobs),
                board_size: usize::from(args.board_size),
                max_moves: usize::from(args.max_moves),
                opening_stones: usize::from(args.opening_stones),
                opening_spread: usize::from(args.opening_spread),
                oracle_rev: args.oracle_rev,
                second_oracle: !args.no_second_oracle,
                oracle_nodes: args.oracle_nodes,
                oracle_time: args.oracle_time,
                escalate: !args.no_escalate,
                escalate_timeout: args.escalate_timeout,
                move_timeout: args.move_timeout,
                boards: !args.no_boards,
                out: args.out,
            };
            ("review", review::run(&options))
        }
        Command::Engine(args) => {
            let options = engine::worker::WorkerOptions {
                brain: args.brain,
                size: args.size,
                config: args.config,
                overrides: args.overrides,
            };
            let result = engine::worker::run(&options).map_err(CliError::from);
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
        Err(CliError::Silent) => ExitCode::FAILURE,
    }
}

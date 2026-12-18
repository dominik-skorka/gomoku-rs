//! `gomoku match`: engine against engine over generated openings (port of
//! Python's `gomoku_cli/match.py`, the playing and statistics half).
//!
//! Every opening is played twice with colours swapped. [`openings`]
//! draws the openings, [`game`] plays one game, [`schedule`] runs the
//! games on worker threads, [`stats`] and [`report`] summarise them.

mod erf;
pub mod game;
pub mod openings;
pub mod report;
pub mod schedule;
pub mod stats;

use std::path::PathBuf;
use std::time::Duration;

use crate::CliError;
use crate::engine::client::Engine;
use crate::engine::source::{describe_rev, find_repo, resolve_program};
use crate::engine::spec::EngineSpec;
use game::GameRules;
use openings::OpeningRules;

/// Options of `gomoku match`.
#[derive(Debug, Clone)]
pub struct MatchOptions {
    /// Engine A's spec (`brain=NAME[,rev=REV][,config=PATH][,KEY=VALUE...]`).
    pub a: String,
    /// Engine B's spec.
    pub b: String,
    /// Games to play, rounded up to whole opening pairs.
    pub games: usize,
    /// Seed of the openings.
    pub seed: u64,
    /// Games played in parallel.
    pub jobs: usize,
    /// Board size.
    pub board_size: usize,
    /// A game is drawn after this many moves.
    pub max_moves: usize,
    /// Stones per opening.
    pub opening_stones: usize,
    /// Radius of the opening square around the centre.
    pub opening_spread: usize,
    /// Drop openings in which either colour has a proved win.
    pub quiet_openings: bool,
    /// Seconds an engine may think before it is failed.
    pub move_timeout: f64,
    /// Write every game as JSON here.
    pub out: Option<PathBuf>,
    /// Exit 1 when B is significantly weaker than A.
    pub fail_if_weaker: bool,
}

/// Run `gomoku match`: print the engines, play, print the report.
///
/// # Errors
///
/// A bad spec or timeout (usage errors); an unknown revision, a failed
/// build, impossible openings or a failed engine; an unwritable `--out`;
/// and, with `--fail-if-weaker`, a significantly weaker B (silent).
pub fn run(options: &MatchOptions) -> Result<(), CliError> {
    let usage = |option, message: String| CliError::Usage { option, message };
    let spec_a = EngineSpec::parse(&options.a).map_err(|m| usage("--a", m))?;
    let spec_b = EngineSpec::parse(&options.b).map_err(|m| usage("--b", m))?;
    let move_timeout = Duration::try_from_secs_f64(options.move_timeout).map_err(|_| {
        usage(
            "--move-timeout",
            format!("{} is not a number of seconds.", options.move_timeout),
        )
    })?;
    let (label_a, label_b) = (spec_a.label(), spec_b.label());

    let repo = find_repo();
    for (key, spec, label) in [("A", &spec_a, &label_a), ("B", &spec_b, &label_b)] {
        let commit = describe_rev(spec, repo.as_deref()).map_err(CliError::Failure)?;
        println!("{key}: {label}  ({commit})");
    }
    println!("Starting engines (first start of a revision compiles)...");

    let pairs = options.games.div_ceil(2);
    let rules = OpeningRules {
        size: options.board_size,
        stones: options.opening_stones,
        spread: options.opening_spread,
        quiet: options.quiet_openings,
    };
    let openings =
        openings::generate_openings(pairs, options.seed, rules).map_err(CliError::Failure)?;
    let program_a = resolve_program(&spec_a, repo.as_deref()).map_err(CliError::Failure)?;
    let program_b = resolve_program(&spec_b, repo.as_deref()).map_err(CliError::Failure)?;

    let size = options.board_size;
    let start = || {
        let a = Engine::start(&spec_a, &program_a, size, move_timeout)?;
        let b = Engine::start(&spec_b, &program_b, size, move_timeout)?;
        Ok((a, b))
    };
    let mut progress = report::Progress::new(2 * pairs);
    let records = schedule::play_schedule(
        start,
        &openings,
        0..pairs,
        GameRules {
            size,
            max_moves: options.max_moves,
        },
        options.jobs,
        |record| println!("{}", progress.line(record)),
    )
    .map_err(|e| CliError::Failure(e.0))?;

    let summary = stats::summarize(&records);
    println!();
    println!("{}", report::format_summary(&label_a, &label_b, &summary));
    if let Some(path) = &options.out {
        report::save_records(path, &label_a, &label_b, &records, &summary)
            .map_err(|e| CliError::Failure(format!("Cannot write {}: {e}", path.display())))?;
        println!("Games written to {}", path.display());
    }
    if options.fail_if_weaker && stats::b_is_significantly_weaker(&summary) {
        println!("B is significantly weaker than A.");
        return Err(CliError::Silent);
    }
    Ok(())
}

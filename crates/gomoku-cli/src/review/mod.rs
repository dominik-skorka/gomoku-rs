//! `gomoku review`: a quick tactical check before a long match (port of
//! Python's `gomoku_cli/review.py`).
//!
//! The command plays a few games between a baseline (A) and a candidate
//! (B), as `gomoku match` does, with decision paths. An *oracle* worker
//! then judges every engine move: a threat-space proof-number search with
//! a much larger budget than the brains get, run from a separate binary
//! (A's revision by default). [`judge`] finds the five blunder kinds,
//! re-judges them with B's own search (the second oracle) and retries
//! each blunder with larger settings to tell TUNING from BUG; [`report`]
//! prints and saves the result; [`rules`] holds the pure board helpers
//! and the escalation variants.
//!
//! The judge talks to the oracle and the engines through the traits
//! [`judge::Oracle`] and [`judge::Retry`], so the same logic runs on
//! worker processes here and on recorded answers in the parity test.

pub mod judge;
pub mod report;
pub mod rules;

#[cfg(test)]
mod parity;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use gomoku_core::Move;

use crate::CliError;
use crate::engine::client::{Engine, EngineError};
use crate::engine::source::{describe_rev, find_repo, resolve_program};
use crate::engine::spec::EngineSpec;
use crate::match_cmd::game::{GameRecord, GameRules, Side, play_game};
use crate::match_cmd::openings::{self, OpeningRules};
use crate::match_cmd::schedule::{run_schedule, schedule};
use judge::{EngineOracle, EngineSlot, OracleConfig, Settle};
use rules::Cell;

/// `--oracle-rev` value that runs the oracle from the working tree.
pub const WORKTREE: &str = "worktree";

/// An oracle verdict for the side to move (or the stone asked for).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The side has a forced win.
    Proved,
    /// No forced win in threat space.
    Disproved,
    /// The budget ran out.
    Unknown,
}

impl Status {
    /// `PROVED`, `DISPROVED` or `UNKNOWN`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proved => "PROVED",
            Self::Disproved => "DISPROVED",
            Self::Unknown => "UNKNOWN",
        }
    }

    /// The status named `text`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "PROVED" => Some(Self::Proved),
            "DISPROVED" => Some(Self::Disproved),
            "UNKNOWN" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// An oracle answer: the status and, for a proved win, its first move.
pub type Answer = (Status, Option<Cell>);

/// The kind of a blunder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A five or a proven win was there, and after the move it is gone.
    MissedWin,
    /// The opponent's only five was not blocked.
    MissedBlock,
    /// After the move the opponent wins by force; another move held.
    LosingMove,
    /// A claimed or oracle-proved win does not hold up.
    UnsoundProof,
    /// A claimed forced win the game did not bear out.
    UnconvertedWin,
}

impl Kind {
    /// All kinds, in Python's `KINDS` order.
    pub const ALL: [Self; 5] = [
        Self::MissedWin,
        Self::MissedBlock,
        Self::LosingMove,
        Self::UnsoundProof,
        Self::UnconvertedWin,
    ];

    /// `missed_win`, ... as JSON writes it.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::MissedWin => "missed_win",
            Self::MissedBlock => "missed_block",
            Self::LosingMove => "losing_move",
            Self::UnsoundProof => "unsound_proof",
            Self::UnconvertedWin => "unconverted_win",
        }
    }

    /// `missed win`, ... as the report writes it.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::MissedWin => "missed win",
            Self::MissedBlock => "missed block",
            Self::LosingMove => "losing move",
            Self::UnsoundProof => "unsound proof",
            Self::UnconvertedWin => "unconverted win",
        }
    }
}

/// How a blunder was classified (Python's `Blunder.verdict`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    /// A larger setting (or a second try) finds a good move.
    Tuning,
    /// No setting tried helps: the brain's logic needs a fix.
    Bug,
    /// The second oracle sees it differently.
    Disputed,
    /// Escalation was off, or the oracle cannot tell.
    Unclassified,
}

impl Grade {
    /// `tuning`, `bug`, `disputed` or `unclassified`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Tuning => "tuning",
            Self::Bug => "bug",
            Self::Disputed => "disputed",
            Self::Unclassified => "unclassified",
        }
    }

    /// `TUNING`, `BUG`, `DISPUTED` or `?`, as the report writes it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Tuning => "TUNING",
            Self::Bug => "BUG",
            Self::Disputed => "DISPUTED",
            Self::Unclassified => "?",
        }
    }
}

/// The engine re-asked a blunder position under a variant's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    /// `repeat` or an escalation name.
    pub variant: String,
    /// The settings changed for the retry.
    pub overrides: serde_json::Map<String, serde_json::Value>,
    /// The move, `None` when the retry timed out.
    pub mv: Option<Cell>,
    /// Think time in milliseconds, `None` when timed out.
    pub ms: Option<f64>,
    /// Whether the move is good; `None` when timed out or not judged.
    pub good: Option<bool>,
    /// The retry's decision path.
    pub path: Option<String>,
}

/// One blunder.
#[derive(Debug, Clone, PartialEq)]
pub struct Blunder {
    /// Game number in the schedule.
    pub game: usize,
    /// Index into the game's moves; the move number is `ply + 1`.
    pub ply: usize,
    /// The engine that played it.
    pub engine: Side,
    /// Its colour.
    pub stone: gomoku_core::Stone,
    /// What went wrong.
    pub kind: Kind,
    /// The move played.
    pub played: Cell,
    /// A better move, when one is known.
    pub better: Option<Cell>,
    /// Why it is a blunder.
    pub detail: String,
    /// The move's decision path.
    pub path: Option<String>,
    /// The move's think time in milliseconds.
    pub ms: f64,
    /// Escalation retries.
    pub attempts: Vec<Attempt>,
    /// The classification.
    pub verdict: Grade,
    /// What to do about it.
    pub remedy: String,
    /// `unconverted_win`: the ply whose move first claimed the win.
    pub claim_ply: Option<usize>,
}

/// One reviewed game.
#[derive(Debug, Clone, PartialEq)]
pub struct GameReview {
    /// Game number in the schedule.
    pub index: usize,
    /// The game.
    pub record: GameRecord,
    /// Oracle verdict for the side to move before each ply, from the end of
    /// the opening; `None` for the final position of a won game.
    pub statuses: Vec<Option<Answer>>,
    /// The blunders found.
    pub blunders: Vec<Blunder>,
    /// Board size.
    pub size: usize,
}

/// Options of `gomoku review`.
#[derive(Debug, Clone)]
pub struct ReviewOptions {
    /// Baseline engine spec.
    pub a: String,
    /// Candidate engine spec.
    pub b: String,
    /// Games to play, rounded up to whole opening pairs.
    pub games: usize,
    /// Seed of the openings.
    pub seed: u64,
    /// Games reviewed in parallel.
    pub jobs: usize,
    /// Board size.
    pub board_size: usize,
    /// A game is drawn after this many moves.
    pub max_moves: usize,
    /// Stones per opening.
    pub opening_stones: usize,
    /// Radius of the opening square around the centre.
    pub opening_spread: usize,
    /// The oracle's revision, [`WORKTREE`], or `None` for A's.
    pub oracle_rev: Option<String>,
    /// Re-judge each blunder with B's own search.
    pub second_oracle: bool,
    /// The oracle's node limit.
    pub oracle_nodes: u64,
    /// The oracle's time limit in seconds.
    pub oracle_time: f64,
    /// Retry each blunder with larger settings.
    pub escalate: bool,
    /// Seconds allowed per retried move.
    pub escalate_timeout: f64,
    /// Seconds before an engine is failed.
    pub move_timeout: f64,
    /// Draw each blunder's position in the report.
    pub boards: bool,
    /// Write the review as JSON here.
    pub out: Option<PathBuf>,
}

/// A thread's engines: A, B and the oracle.
type Slots = (EngineSlot, EngineSlot, EngineSlot);

/// The binaries of A, B and the oracle (Python's `resolve_source` calls
/// in `run_review`).
struct Programs {
    a: PathBuf,
    b: PathBuf,
    oracle_spec: EngineSpec,
    oracle: PathBuf,
    use_second: bool,
}

impl Programs {
    fn resolve(
        spec_a: &EngineSpec,
        spec_b: &EngineSpec,
        options: &ReviewOptions,
        repo: Option<&std::path::Path>,
    ) -> Result<Self, CliError> {
        let a = resolve_program(spec_a, repo).map_err(CliError::Failure)?;
        let b = resolve_program(spec_b, repo).map_err(CliError::Failure)?;
        let oracle_spec = EngineSpec {
            brain: "random".to_owned(),
            rev: match options.oracle_rev.as_deref() {
                Some(WORKTREE) => None,
                Some(rev) => Some(rev.to_owned()),
                None => spec_a.rev.clone(),
            },
            config: None,
            overrides: Vec::new(),
        };
        let oracle = resolve_program(&oracle_spec, repo).map_err(CliError::Failure)?;
        // The second oracle also runs when B is the oracle's code configured
        // to search differently (config= with its own threat space).
        let use_second = options.second_oracle && (b != oracle || spec_b.config.is_some());
        Ok(Self {
            a,
            b,
            oracle_spec,
            oracle,
            use_second,
        })
    }
}

/// One scheduled game.
struct Game<'a> {
    number: usize,
    index: usize,
    a_is_black: bool,
    opening: &'a [Move],
}

/// Play one game with diagnostics and review it (Python's `play` in
/// `run_review`).
fn play_and_review(
    (slot_a, slot_b, slot_oracle): &mut Slots,
    game: &Game<'_>,
    rules: GameRules,
    config: OracleConfig,
    use_second: bool,
    settle: Settle,
) -> Result<GameReview, EngineError> {
    let record = play_game(
        &mut slot_a.engine,
        &mut slot_b.engine,
        game.opening,
        game.index,
        game.a_is_black,
        rules,
        true,
    )?;
    let mut oracle = EngineOracle::new(&mut slot_oracle.engine, config, false);
    let mut review = {
        let mut second = use_second.then(|| EngineOracle::new(&mut slot_b.engine, config, true));
        judge::review_game(
            game.number,
            record,
            game.opening.len(),
            &mut oracle,
            second.as_mut().map(|s| s as &mut dyn judge::Oracle),
            rules.size,
        )?
    };
    judge::settle(&mut review, &mut oracle, slot_a, slot_b, settle)?;
    Ok(review)
}

/// Run `gomoku review`: print the engines, play and review the games,
/// print the report.
///
/// # Errors
///
/// A bad spec or timeout (usage errors); an unknown revision, a failed
/// build, impossible openings or a failed engine; an unwritable `--out`;
/// and a FAIL verdict (silent, after the report).
pub fn run(options: &ReviewOptions) -> Result<(), CliError> {
    let usage = |option, message: String| CliError::Usage { option, message };
    let spec_a = EngineSpec::parse(&options.a).map_err(|m| usage("--a", m))?;
    let spec_b = EngineSpec::parse(&options.b).map_err(|m| usage("--b", m))?;
    let seconds = |option, value: f64| {
        Duration::try_from_secs_f64(value)
            .map_err(|_| usage(option, format!("{value} is not a number of seconds.")))
    };
    let move_timeout = seconds("--move-timeout", options.move_timeout)?;
    let escalate_timeout = seconds("--escalate-timeout", options.escalate_timeout)?;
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
        quiet: true,
    };
    let openings =
        openings::generate_openings(pairs, options.seed, rules).map_err(CliError::Failure)?;
    let programs = Programs::resolve(&spec_a, &spec_b, options, repo.as_deref())?;
    let Programs {
        a: program_a,
        b: program_b,
        oracle_spec,
        oracle: program_oracle,
        use_second,
    } = programs;

    let size = options.board_size;
    let config = OracleConfig {
        nodes: options.oracle_nodes,
        time_s: options.oracle_time,
        ..OracleConfig::default()
    };
    let start = || -> Result<Slots, EngineError> {
        let slot = |spec: &EngineSpec, program: &PathBuf| {
            let (spec, program) = (spec.clone(), program.clone());
            EngineSlot::new(Box::new(move || {
                Engine::start(&spec, &program, size, move_timeout)
            }))
        };
        Ok((
            slot(&spec_a, &program_a)?,
            slot(&spec_b, &program_b)?,
            slot(&oracle_spec, &program_oracle)?,
        ))
    };
    let games = schedule(0..pairs, openings.len()).map_err(|e| CliError::Failure(e.0))?;
    let game_rules = GameRules {
        size,
        max_moves: options.max_moves,
    };
    let settle = Settle {
        escalate: options.escalate,
        timeout: escalate_timeout,
    };
    let progress = Mutex::new(0_usize);
    let total = games.len();
    let reviews = run_schedule(
        start,
        &games,
        options.jobs,
        |slots: &mut Slots, number, &(index, a_is_black)| {
            let game = Game {
                number,
                index,
                a_is_black,
                opening: &openings[index],
            };
            play_and_review(slots, &game, game_rules, config, use_second, settle)
        },
        |review| {
            let mut done = progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *done += 1;
            println!("{}", report::game_line(review, *done, total));
        },
    )
    .map_err(|e| CliError::Failure(e.0))?;

    println!();
    println!(
        "{}",
        report::format_report(&label_a, &label_b, &reviews, options.boards)
    );
    if let Some(path) = &options.out {
        std::fs::write(path, report::review_json(&label_a, &label_b, &reviews))
            .map_err(|e| CliError::Failure(format!("Cannot write {}: {e}", path.display())))?;
        println!("Review written to {}", path.display());
    }
    if report::verdict(&report::tally(&reviews)).0 == report::Verdict::Fail {
        return Err(CliError::Silent);
    }
    Ok(())
}

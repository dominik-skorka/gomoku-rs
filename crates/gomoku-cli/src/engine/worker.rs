//! The hidden `gomoku engine` subcommand: one brain over JSON lines
//! (Python's `match_worker.py`; protocol in [`super::protocol`]).
//!
//! Without `--brain` the worker is status-only (the `review` oracle, #61):
//! it answers `status` as a worker with a brain does (the default threat
//! space), reads no config file, and answers every other op with an error.
//! Python starts its oracle as a `random` engine instead.
//!
//! Only protocol lines go to stdout. Python warms its brain up first
//! (JIT compilation); Rust has nothing to warm up, so `ready` comes at
//! once.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::Instant;

use gomoku_brain::pns::{PnsLimits, PnsStatus, pns_threat_status};
use gomoku_brain::search_budget::{SearchBudget, monotonic_clock};
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_brain::{BrainSpec, Choice, Decide, SearchState};
use gomoku_core::settings::Settings;
use gomoku_core::{Board, ConfigError, GameConfig, Move, Stone};
use serde::Serialize;
use serde_json::{Map, Value as Json};
use toml::Value;

use super::protocol::{
    ErrorReply, Ready, Request, STATUS_NODES, STATUS_TIME_S, SettingsReply, StatusReply,
    ThinkReply, ValueError, overrides_from_json,
};
use crate::spec::{self, PlayerSpec, ResolveError, Resolved, py_repr};

/// Why the worker could not start or answer a request; sent as
/// `{"error": ...}` with this text.
#[derive(Debug, thiserror::Error)]
enum WorkerError {
    /// The config file could not be loaded.
    #[error(transparent)]
    Settings(#[from] gomoku_core::settings::SettingsError),
    /// The board size is invalid.
    #[error(transparent)]
    Board(#[from] ConfigError),
    /// `--overrides` is not a JSON object.
    #[error("--overrides is not a JSON object: {0}")]
    OverridesNotObject(#[source] serde_json::Error),
    /// An override value is not a setting value.
    #[error(transparent)]
    Value(#[from] ValueError),
    /// The brain is not a brain type or alias.
    #[error("Unknown brain {}. Available: {}", py_repr(.name), .available.join(", "))]
    UnknownBrain {
        /// The name given.
        name: String,
        /// The brains that exist, sorted.
        available: Vec<String>,
    },
    /// The name is a keyboard alias.
    #[error("{} is not a brain", py_repr(.0))]
    NotABrain(String),
    /// The brain is for another game than five in a row on this board.
    #[error("{} does not play five in a row on a {size}x{size} board", py_repr(.name))]
    WrongGame {
        /// The name given.
        name: String,
        /// The board size.
        size: usize,
    },
    /// The brain with its overrides is invalid.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// The request line is not a valid request.
    #[error("invalid request: {0}")]
    InvalidRequest(#[source] serde_json::Error),
    /// An `op` the worker does not know.
    #[error("unknown op {}", py_repr(.0))]
    UnknownOp(String),
    /// A move or status request without `moves`.
    #[error("missing 'moves'")]
    MissingMoves,
    /// A move off the coordinate range.
    #[error("invalid move [{row}, {col}]")]
    InvalidMove {
        /// The row given.
        row: i64,
        /// The column given.
        col: i64,
    },
    /// A move that cannot be placed.
    #[error(transparent)]
    Move(#[from] gomoku_core::MoveError),
    /// No side is to move.
    #[error("no side to move")]
    NoSideToMove,
    /// A move request on a full board.
    #[error("the board is full")]
    BoardFull,
    /// A `stone` other than 1 or 2.
    #[error("invalid stone {0}")]
    InvalidStone(u8),
    /// A request other than `status` to a status-only worker.
    #[error("no brain: this engine answers only status requests")]
    NoBrain,
    /// A reply could not be serialized.
    #[error(transparent)]
    Reply(serde_json::Error),
}

/// Options of `gomoku engine`.
#[derive(Debug, Clone)]
pub struct WorkerOptions {
    /// Brain type or alias; `None` starts a status-only worker, which
    /// ignores `config` and `overrides`.
    pub brain: Option<String>,
    /// Board size.
    pub size: usize,
    /// Config file; `None` loads the default one, as `play` does.
    pub config: Option<PathBuf>,
    /// Brain settings to change, as a JSON object.
    pub overrides: Option<String>,
}

/// The board size and, unless status-only, the brain.
struct Worker {
    size: usize,
    brain: Option<BrainWorker>,
}

/// The brain and everything a request needs to rebuild it with overrides.
struct BrainWorker {
    name: String,
    size: usize,
    settings: Settings,
    base_overrides: Vec<(String, Value)>,
    base: BrainSpec,
    brains: HashMap<String, Box<dyn Decide>>,
}

/// Run the worker on stdin and stdout until an empty line or the end of
/// input.
///
/// A worker that cannot start writes `{"error": ...}` and returns `Ok`, as
/// Python's worker exits normally.
///
/// # Errors
///
/// Reading stdin or writing stdout failed.
pub fn run(options: &WorkerOptions) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut worker = match Worker::start(options) {
        Ok(worker) => worker,
        Err(error) => {
            return write_line(
                &mut out,
                &ErrorReply {
                    error: error.to_string(),
                },
            );
        }
    };
    write_line(
        &mut out,
        &Ready {
            ready: true,
            brain: options.brain.clone(),
        },
    )?;
    for line in stdin.lock().lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        match worker.handle(line) {
            Ok(reply) => write_line(&mut out, &reply)?,
            Err(error) => write_line(
                &mut out,
                &ErrorReply {
                    error: error.to_string(),
                },
            )?,
        }
    }
    Ok(())
}

/// The size must be one for five in a row, the only game of `match` and
/// `review`.
fn game(size: usize) -> Result<GameConfig, ConfigError> {
    GameConfig::new(size, GameConfig::default().win_length())
}

fn write_line(out: &mut impl Write, reply: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_string(reply).map_err(io::Error::other)?;
    writeln!(out, "{text}")?;
    out.flush()
}

fn json<T: Serialize>(reply: &T) -> Result<Json, WorkerError> {
    serde_json::to_value(reply).map_err(WorkerError::Reply)
}

impl Worker {
    fn start(options: &WorkerOptions) -> Result<Self, WorkerError> {
        let Some(name) = &options.brain else {
            game(options.size)?;
            return Ok(Self {
                size: options.size,
                brain: None,
            });
        };
        Ok(Self {
            size: options.size,
            brain: Some(BrainWorker::start(name, options)?),
        })
    }

    fn handle(&mut self, line: &str) -> Result<Json, WorkerError> {
        let request: Request = serde_json::from_str(line).map_err(WorkerError::InvalidRequest)?;
        let op = request.op.as_deref().unwrap_or("move");
        if op == "status" {
            return status(self.size, self.brain.as_ref().map(|b| b.base), &request);
        }
        let brain = self.brain.as_mut().ok_or(WorkerError::NoBrain)?;
        match op {
            "move" => brain.think(&request),
            "settings" => json(&SettingsReply {
                brain_type: brain.base.brain_type().to_owned(),
                settings: Resolved::Brain(brain.base).settings_json(),
            }),
            other => Err(WorkerError::UnknownOp(other.to_owned())),
        }
    }
}

impl BrainWorker {
    fn start(name: &str, options: &WorkerOptions) -> Result<Self, WorkerError> {
        let settings = match &options.config {
            Some(path) => Settings::from_file(path),
            None => Settings::load(),
        }?;
        let game = game(options.size)?;
        let base_overrides = match &options.overrides {
            Some(text) => {
                let map: Map<String, Json> =
                    serde_json::from_str(text).map_err(WorkerError::OverridesNotObject)?;
                overrides_from_json(&map)?
            }
            None => Vec::new(),
        };
        let available = spec::available_names(&settings.brains);
        if name == spec::KEYBOARD || !available.iter().any(|n| n == name) {
            return Err(WorkerError::UnknownBrain {
                name: name.to_owned(),
                available: available
                    .into_iter()
                    .filter(|n| n != spec::KEYBOARD)
                    .collect(),
            });
        }
        let mut worker = Self {
            name: name.to_owned(),
            size: options.size,
            settings,
            base_overrides,
            // Replaced below; a placeholder needs no validation.
            base: BrainSpec::Random,
            brains: HashMap::new(),
        };
        worker.base = worker.resolve(&[])?;
        if !worker.base.plays(game) {
            return Err(WorkerError::WrongGame {
                name: worker.name,
                size: worker.size,
            });
        }
        Ok(worker)
    }

    /// The brain with the start-up overrides, then `extra`, merged into
    /// its alias (nested tables key by key) and validated as in `play`.
    fn resolve(&self, extra: &[(String, Value)]) -> Result<BrainSpec, WorkerError> {
        let spec = PlayerSpec {
            name: self.name.clone(),
            overrides: self.base_overrides.iter().chain(extra).cloned().collect(),
        };
        match spec::resolve(
            &spec,
            &self.settings.brains,
            self.settings.diagnostics.top_candidates,
        )? {
            Resolved::Brain(brain) => Ok(brain),
            Resolved::Keyboard => Err(WorkerError::NotABrain(self.name.clone())),
        }
    }

    fn think(&mut self, request: &Request) -> Result<Json, WorkerError> {
        let (board, stone) = position(self.size, request)?;
        if board.is_full() {
            return Err(WorkerError::BoardFull);
        }
        let overrides = request.overrides.clone().unwrap_or_default();
        let key = Json::Object(sorted(&overrides)).to_string();
        if !self.brains.contains_key(&key) {
            let brain = self.resolve(&overrides_from_json(&overrides)?)?;
            self.brains.insert(key.clone(), brain.build(None));
        }
        let brain = self
            .brains
            .get_mut(&key)
            .expect("the brain for this key was inserted above");
        let started = Instant::now();
        let Choice { mv, path } = brain.decide(&board, stone);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        json(&ThinkReply {
            mv: [mv.row, mv.col],
            ms,
            path: request
                .diagnostics
                .then(|| path.map(|path| path.as_str().to_owned())),
        })
    }
}

/// The board after `moves` (Black first) and the side to move.
fn position(size: usize, request: &Request) -> Result<(Board, Stone), WorkerError> {
    let moves = request.moves.as_ref().ok_or(WorkerError::MissingMoves)?;
    let mut board = Board::new(size)?;
    let mut stone = Stone::Black;
    for &[row, col] in moves {
        let mv = match (u8::try_from(row), u8::try_from(col)) {
            (Ok(row), Ok(col)) => Move::new(row, col),
            _ => return Err(WorkerError::InvalidMove { row, col }),
        };
        board = board.place_stone(mv, stone)?;
        stone = stone.opponent().ok_or(WorkerError::NoSideToMove)?;
    }
    Ok((board, stone))
}

/// A threat-space proof-number search for the side to move or
/// `request.stone`; `space: "brain"` uses `brain`'s own space when it is a
/// `threat` brain, the default space otherwise (and without a brain).
fn status(size: usize, brain: Option<BrainSpec>, request: &Request) -> Result<Json, WorkerError> {
    let (board, to_move) = position(size, request)?;
    let stone = match request.stone {
        None => to_move,
        Some(1) => Stone::Black,
        Some(2) => Stone::White,
        Some(other) => return Err(WorkerError::InvalidStone(other)),
    };
    let space = match (&request.space, brain) {
        (Some(space), Some(BrainSpec::Threat(settings))) if space == "brain" => {
            settings.threats.own_space()
        }
        _ => ThreatSpace::default(),
    };
    let limits = PnsLimits {
        max_nodes: usize::try_from(request.nodes.unwrap_or(STATUS_NODES)).unwrap_or(usize::MAX),
        max_time_s: request.time_s.unwrap_or(STATUS_TIME_S),
        ..PnsLimits::default()
    };
    let clock = monotonic_clock();
    let budget = SearchBudget::start(0.0, &clock);
    let mut state = SearchState::from_board(&board, stone);
    let (status, mv) = match pns_threat_status(&mut state, stone, &limits, &space, budget) {
        PnsStatus::Proved(mv) => ("PROVED", Some([mv.row, mv.col])),
        PnsStatus::Disproved => ("DISPROVED", None),
        PnsStatus::Unknown => ("UNKNOWN", None),
    };
    json(&StatusReply {
        status: status.to_owned(),
        mv,
    })
}

/// `map` with keys sorted at every level (Python's `sort_keys=True`), so
/// equal overrides share one brain.
fn sorted(map: &Map<String, Json>) -> Map<String, Json> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort_unstable();
    keys.into_iter()
        .map(|k| {
            let value = match &map[k] {
                Json::Object(nested) => Json::Object(sorted(nested)),
                other => other.clone(),
            };
            (k.clone(), value)
        })
        .collect()
}

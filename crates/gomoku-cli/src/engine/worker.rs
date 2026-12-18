//! The hidden `gomoku engine` subcommand: one brain over JSON lines
//! (Python's `match_worker.py`; protocol in [`super::protocol`]).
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
use gomoku_core::{Board, Move, Stone};
use serde::Serialize;
use serde_json::{Map, Value as Json};
use toml::Value;

use super::protocol::{
    ErrorReply, Ready, Request, STATUS_NODES, STATUS_TIME_S, SettingsReply, StatusReply,
    ThinkReply, overrides_from_json,
};
use crate::spec::{self, PlayerSpec, Resolved, py_repr};

/// Options of `gomoku engine`.
#[derive(Debug, Clone)]
pub struct WorkerOptions {
    /// Brain type or alias.
    pub brain: String,
    /// Board size.
    pub size: usize,
    /// Config file; `None` loads the default one, as `play` does.
    pub config: Option<PathBuf>,
    /// Brain settings to change, as a JSON object.
    pub overrides: Option<String>,
}

/// The brain and everything a request needs to rebuild it with overrides.
struct Worker {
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
        Err(error) => return write_line(&mut out, &ErrorReply { error }),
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
            Err(error) => write_line(&mut out, &ErrorReply { error })?,
        }
    }
    Ok(())
}

fn write_line(out: &mut impl Write, reply: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_string(reply).map_err(io::Error::other)?;
    writeln!(out, "{text}")?;
    out.flush()
}

fn json<T: Serialize>(reply: &T) -> Result<Json, String> {
    serde_json::to_value(reply).map_err(|e| e.to_string())
}

impl Worker {
    fn start(options: &WorkerOptions) -> Result<Self, String> {
        let settings = match &options.config {
            Some(path) => Settings::from_file(path),
            None => Settings::load(),
        }
        .map_err(|e| e.to_string())?;
        Board::new(options.size).map_err(|e| e.to_string())?;
        let base_overrides = match &options.overrides {
            Some(text) => {
                let map: Map<String, Json> = serde_json::from_str(text)
                    .map_err(|e| format!("--overrides is not a JSON object: {e}"))?;
                overrides_from_json(&map)?
            }
            None => Vec::new(),
        };
        let available = spec::available_names(&settings.brains);
        if options.brain == spec::KEYBOARD || !available.contains(&options.brain) {
            let names: Vec<&String> = available.iter().filter(|n| *n != spec::KEYBOARD).collect();
            return Err(format!(
                "Unknown brain {}. Available: {}",
                py_repr(&options.brain),
                names
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let mut worker = Self {
            name: options.brain.clone(),
            size: options.size,
            settings,
            base_overrides,
            // Replaced below; a placeholder needs no validation.
            base: BrainSpec::Random,
            brains: HashMap::new(),
        };
        worker.base = worker.resolve(&[])?;
        Ok(worker)
    }

    /// The brain with the start-up overrides, then `extra`, merged into
    /// its alias (nested tables key by key) and validated as in `play`.
    fn resolve(&self, extra: &[(String, Value)]) -> Result<BrainSpec, String> {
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
            Resolved::Keyboard => Err(format!("{} is not a brain", py_repr(&self.name))),
        }
    }

    fn handle(&mut self, line: &str) -> Result<Json, String> {
        let request: Request =
            serde_json::from_str(line).map_err(|e| format!("invalid request: {e}"))?;
        match request.op.as_deref().unwrap_or("move") {
            "move" => self.think(&request),
            "settings" => json(&SettingsReply {
                brain_type: self.base.brain_type().to_owned(),
                settings: Resolved::Brain(self.base).settings_json(),
            }),
            "status" => self.status(&request),
            other => Err(format!("unknown op {}", py_repr(other))),
        }
    }

    /// The board after `moves` (Black first) and the side to move.
    fn position(&self, request: &Request) -> Result<(Board, Stone), String> {
        let moves = request.moves.as_ref().ok_or("missing 'moves'")?;
        let mut board = Board::new(self.size).map_err(|e| e.to_string())?;
        let mut stone = Stone::Black;
        for &[row, col] in moves {
            let mv = match (u8::try_from(row), u8::try_from(col)) {
                (Ok(row), Ok(col)) => Move::new(row, col),
                _ => return Err(format!("invalid move [{row}, {col}]")),
            };
            board = board.place_stone(mv, stone).map_err(|e| e.to_string())?;
            stone = stone.opponent().ok_or("no side to move")?;
        }
        Ok((board, stone))
    }

    fn think(&mut self, request: &Request) -> Result<Json, String> {
        let (board, stone) = self.position(request)?;
        if board.is_full() {
            return Err("the board is full".to_owned());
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

    fn status(&self, request: &Request) -> Result<Json, String> {
        let (board, to_move) = self.position(request)?;
        let stone = match request.stone {
            None => to_move,
            Some(1) => Stone::Black,
            Some(2) => Stone::White,
            Some(other) => return Err(format!("invalid stone {other}")),
        };
        let space = match (&request.space, self.base) {
            (Some(space), BrainSpec::Threat(settings)) if space == "brain" => {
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

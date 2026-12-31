//! A brain running in a worker process (Python's `Engine`).

use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use gomoku_core::Move;
use serde_json::{Map, Value as Json};

use super::protocol::{Request, ThinkReply, overrides_to_json};
use super::spec::{EngineSpec, OracleSpec};

/// How long a worker may take to start (Python's 600 s).
pub const START_TIMEOUT: Duration = Duration::from_secs(600);

/// Why a game, a match or a review stopped (Python's `EngineError`): an
/// engine process died, timed out or broke the protocol, or the schedule
/// around the engines failed. Engine variants name the engine's label.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The worker process could not be started.
    #[error("Engine {label} could not start: {source}")]
    Start {
        /// The engine's label.
        label: String,
        /// The operating system's error.
        source: std::io::Error,
    },
    /// The worker answered `{"error": ...}` (an unknown brain, an invalid
    /// setting, a bad request).
    #[error("Engine {label}: {message}")]
    Reply {
        /// The engine's label.
        label: String,
        /// The worker's message.
        message: String,
    },
    /// The worker's input is closed.
    #[error("Engine {label} is not accepting input")]
    NotAcceptingInput {
        /// The engine's label.
        label: String,
    },
    /// The worker's output could not be read.
    #[error("Engine {label} could not be read: {source}")]
    Unreadable {
        /// The engine's label.
        label: String,
        /// The read error.
        source: std::io::Error,
    },
    /// The worker did not answer in time; it has been killed.
    #[error("Engine {label} did not answer within {:.0}s", .timeout.as_secs_f64())]
    Timeout {
        /// The engine's label.
        label: String,
        /// How long it had.
        timeout: Duration,
    },
    /// The worker exited; `None` when it was killed by a signal.
    #[error("Engine {label} exited (code {})", exit_code(*.code))]
    Exited {
        /// The engine's label.
        label: String,
        /// Its exit code.
        code: Option<i32>,
    },
    /// The worker sent something that is not a valid reply.
    #[error("Engine {label} broke the protocol: {detail}")]
    Protocol {
        /// The engine's label.
        label: String,
        /// What was wrong.
        detail: String,
    },
    /// An opening could not be placed on the board.
    #[error("Invalid opening {index}: {reason}")]
    InvalidOpening {
        /// The opening's index.
        index: usize,
        /// Why it is invalid.
        reason: String,
    },
    /// The schedule names an opening that does not exist.
    #[error("No opening {0}")]
    MissingOpening(usize),
    /// A game of the schedule has no result.
    #[error("Game {0} was not played")]
    NotPlayed(usize),
    /// A worker thread panicked while playing a game.
    #[error("{game} failed: a worker thread panicked")]
    Panicked {
        /// The game, as the schedule names it.
        game: String,
    },
    /// A brain's settings cannot be escalated in a review.
    #[error("Cannot escalate {brain_type}: {source}")]
    Escalation {
        /// The brain type.
        brain_type: String,
        /// The missing or invalid setting.
        source: crate::review::rules::EscalationError,
    },
}

/// An exit code as Python prints it: the number, or `None`.
fn exit_code(code: Option<i32>) -> String {
    code.map_or_else(|| "None".to_owned(), |c| c.to_string())
}

/// An engine's answer to a move request.
#[derive(Debug, Clone, PartialEq)]
pub struct Thought {
    /// The move.
    pub mv: Move,
    /// Think time in milliseconds.
    pub ms: f64,
    /// The decision path, when diagnostics were asked for and the brain
    /// reports one.
    pub path: Option<String>,
}

/// Moves as the protocol's `[row, col]` pairs.
#[must_use]
pub fn cells(moves: &[Move]) -> Vec<[i64; 2]> {
    moves
        .iter()
        .map(|m| [i64::from(m.row), i64::from(m.col)])
        .collect()
}

/// A brain in a worker process; dropping it kills the process.
pub struct Engine {
    label: String,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<std::io::Result<String>>,
    timeout: Duration,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("label", &self.label)
            .field("pid", &self.child.id())
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Start `program engine` for `spec` on a `size` board and wait for it
    /// to be ready; each later request may take up to `move_timeout`.
    ///
    /// # Errors
    ///
    /// The process could not start, did not answer within
    /// [`START_TIMEOUT`], or reported an error (unknown brain or setting).
    pub fn start(
        spec: &EngineSpec,
        program: &Path,
        size: usize,
        move_timeout: Duration,
    ) -> Result<Self, EngineError> {
        Self::start_with(spec, program, size, move_timeout, START_TIMEOUT)
    }

    /// [`Engine::start`] with a start-up timeout of its own.
    ///
    /// # Errors
    ///
    /// As [`Engine::start`].
    pub fn start_with(
        spec: &EngineSpec,
        program: &Path,
        size: usize,
        move_timeout: Duration,
        start_timeout: Duration,
    ) -> Result<Self, EngineError> {
        let mut command = Command::new(program);
        command
            .arg("engine")
            .args(["--brain", &spec.brain, "--size", &size.to_string()]);
        if let Some(config) = &spec.config {
            let config = config.canonicalize().unwrap_or_else(|_| config.clone());
            command.arg("--config").arg(config);
        }
        if !spec.overrides.is_empty() {
            let overrides = Json::Object(overrides_to_json(&spec.overrides));
            command.args(["--overrides", &overrides.to_string()]);
        }
        Self::spawn(spec.label(), command, move_timeout, start_timeout)
    }

    /// Start the `review` oracle: a status-only worker (`gomoku engine`
    /// without `--brain`) and wait for it to be ready.
    ///
    /// A binary built before status-only workers existed (#61) requires
    /// `--brain` and exits with a usage error (exit code 2) before `ready`;
    /// it is then started once more with `--brain random`, whose brain the
    /// oracle never asks for a move.
    ///
    /// # Errors
    ///
    /// As [`Engine::start`].
    pub fn start_oracle(
        spec: &OracleSpec,
        program: &Path,
        size: usize,
        move_timeout: Duration,
    ) -> Result<Self, EngineError> {
        let command = |legacy: bool| {
            let mut command = Command::new(program);
            command.arg("engine");
            if legacy {
                command.args(["--brain", "random"]);
            }
            command.args(["--size", &size.to_string()]);
            command
        };
        match Self::spawn(spec.label(), command(false), move_timeout, START_TIMEOUT) {
            Err(EngineError::Exited { code: Some(2), .. }) => {
                Self::spawn(spec.label(), command(true), move_timeout, START_TIMEOUT)
            }
            started => started,
        }
    }

    /// Run `command` as a worker labelled `label` and wait up to
    /// `start_timeout` for its `ready` line.
    fn spawn(
        label: String,
        mut command: Command,
        move_timeout: Duration,
        start_timeout: Duration,
    ) -> Result<Self, EngineError> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| EngineError::Start {
                label: label.clone(),
                source,
            })?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .expect("stdout is piped, so the child has one");
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut engine = Self {
            label,
            child,
            stdin,
            lines,
            timeout: move_timeout,
        };
        let ready = engine.read(start_timeout)?;
        if let Some(error) = ready.get("error") {
            engine.close();
            return Err(EngineError::Reply {
                label: engine.label.clone(),
                message: text(error),
            });
        }
        Ok(engine)
    }

    /// The engine's label ([`EngineSpec::label`] or [`OracleSpec::label`]).
    #[cfg(test)]
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The move for the position after `moves` (Black first) and the think
    /// time; with `diagnostics`, also the decision path.
    ///
    /// # Errors
    ///
    /// As [`Engine::query`], or a reply without a valid move.
    pub fn think(&mut self, moves: &[Move], diagnostics: bool) -> Result<Thought, EngineError> {
        let request = Request {
            moves: Some(cells(moves)),
            diagnostics,
            ..Request::default()
        };
        let reply = self.query(&request, None)?;
        self.thought(reply)
    }

    /// A move reply as a [`Thought`].
    ///
    /// # Errors
    ///
    /// The reply has no valid `move` or `ms`.
    pub fn thought(&self, reply: Map<String, Json>) -> Result<Thought, EngineError> {
        let reply: ThinkReply = serde_json::from_value(Json::Object(reply))
            .map_err(|e| self.protocol_error(&e.to_string()))?;
        Ok(Thought {
            mv: Move::new(reply.mv[0], reply.mv[1]),
            ms: reply.ms,
            path: reply.path.flatten(),
        })
    }

    /// Send one request and return the reply, waiting up to `timeout` (the
    /// move timeout when `None`).
    ///
    /// # Errors
    ///
    /// The worker is not accepting input, did not answer in time (it is
    /// then killed), exited, sent something that is not a JSON object, or
    /// answered `{"error": ...}`.
    pub fn query(
        &mut self,
        request: &Request,
        timeout: Option<Duration>,
    ) -> Result<Map<String, Json>, EngineError> {
        let line =
            serde_json::to_string(request).map_err(|e| self.protocol_error(&e.to_string()))?;
        let sent = match self.stdin.as_mut() {
            Some(stdin) => writeln!(stdin, "{line}").and_then(|()| stdin.flush()),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        };
        if sent.is_err() {
            return Err(EngineError::NotAcceptingInput {
                label: self.label.clone(),
            });
        }
        let reply = self.read(timeout.unwrap_or(self.timeout))?;
        if let Some(error) = reply.get("error") {
            return Err(EngineError::Reply {
                label: self.label.clone(),
                message: text(error),
            });
        }
        Ok(reply)
    }

    /// Whether the worker process is still running.
    #[cfg(test)]
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Kill the worker (if it still runs) and reap it.
    pub fn close(&mut self) {
        self.stdin = None;
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }

    fn read(&mut self, timeout: Duration) -> Result<Map<String, Json>, EngineError> {
        match self.lines.recv_timeout(timeout) {
            Ok(Ok(line)) => match serde_json::from_str(&line) {
                Ok(Json::Object(map)) => Ok(map),
                _ => Err(self.protocol_error(&format!("unexpected line {line:?}"))),
            },
            Ok(Err(source)) => Err(EngineError::Unreadable {
                label: self.label.clone(),
                source,
            }),
            Err(RecvTimeoutError::Timeout) => {
                self.close();
                Err(EngineError::Timeout {
                    label: self.label.clone(),
                    timeout,
                })
            }
            Err(RecvTimeoutError::Disconnected) => {
                let code = self.child.wait().ok().and_then(|status| status.code());
                Err(EngineError::Exited {
                    label: self.label.clone(),
                    code,
                })
            }
        }
    }

    /// A [`EngineError::Protocol`] of this engine.
    pub fn protocol_error(&self, detail: &str) -> EngineError {
        EngineError::Protocol {
            label: self.label.clone(),
            detail: detail.to_owned(),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.close();
    }
}

/// A JSON error value as text (a string without quotes).
fn text(value: &Json) -> String {
    match value {
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::time::Instant;

    use super::*;

    /// The `gomoku` binary of the code under test: built once per test
    /// run with the test profile (cheap, the libraries are already built),
    /// since unit tests of a binary get no `CARGO_BIN_EXE_gomoku`.
    pub(crate) fn program() -> PathBuf {
        static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
        PROGRAM
            .get_or_init(|| {
                let output = Command::new(env!("CARGO"))
                    .args(["build", "--profile", "test", "--bin", "gomoku"])
                    .args(["--message-format", "json-render-diagnostics"])
                    .arg("--manifest-path")
                    .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
                    .output()
                    .expect("cargo runs");
                // Only after a failure: it would land inside the lines of
                // other tests, which CI reads (tools/test_results).
                assert!(
                    output.status.success(),
                    "cargo build of gomoku failed:\n{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Json>(line).ok())
                    .filter_map(|msg| msg["executable"].as_str().map(PathBuf::from))
                    .next_back()
                    .expect("cargo reports the gomoku executable")
            })
            .clone()
    }

    fn spec(text: &str) -> EngineSpec {
        EngineSpec::parse(text).unwrap()
    }

    #[test]
    fn an_engine_plays_and_answers_queries() {
        let mut engine = Engine::start(
            &spec("minimax,depth=1"),
            &program(),
            15,
            Duration::from_secs(60),
        )
        .unwrap();
        assert_eq!(engine.label(), "minimax(depth=1)");
        let thought = engine.think(&[Move::new(7, 7)], false).unwrap();
        assert!(thought.mv.row < 15 && thought.mv.col < 15 && thought.ms >= 0.0);
        assert_eq!(thought.path, None);
        let settings = engine
            .query(
                &Request {
                    op: Some("settings".into()),
                    ..Request::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(settings["type"], "minimax");
        assert!(engine.alive());
        engine.close();
        assert!(!engine.alive());
        let err = engine.think(&[], false).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Engine minimax(depth=1) is not accepting input"
        );
    }

    #[test]
    fn an_error_reply_names_the_engine() {
        let mut engine =
            Engine::start(&spec("minimax"), &program(), 15, Duration::from_secs(60)).unwrap();
        let err = engine
            .think(&[Move::new(7, 7), Move::new(7, 7)], false)
            .unwrap_err();
        assert!(err.to_string().starts_with("Engine minimax: "), "{err}");
        // The engine carries on.
        assert!(engine.think(&[], true).is_ok());
    }

    #[test]
    fn a_bad_brain_fails_at_start() {
        let err =
            Engine::start(&spec("nonsense"), &program(), 15, Duration::from_secs(60)).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Engine nonsense: Unknown brain"),
            "{err}"
        );
        let err = Engine::start(
            &spec("minimax,dept=1"),
            &program(),
            15,
            Duration::from_secs(60),
        )
        .unwrap_err();
        assert!(
            err.to_string().starts_with("Engine minimax(dept=1): "),
            "{err}"
        );
    }

    #[test]
    fn a_slow_engine_is_killed_after_the_timeout() {
        let mut engine = Engine::start(
            &spec("alphabeta,depth=10"),
            &program(),
            15,
            Duration::from_millis(200),
        )
        .unwrap();
        let moves = [
            Move::new(7, 7),
            Move::new(6, 8),
            Move::new(8, 6),
            Move::new(6, 6),
            Move::new(7, 9),
            Move::new(9, 7),
        ];
        let started = Instant::now();
        let err = engine.think(&moves, false).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            err.to_string(),
            "Engine alphabeta(depth=10) did not answer within 0s"
        );
        assert!(!engine.alive());
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_is_not_a_worker_exits_or_breaks_the_protocol() {
        let timeout = Duration::from_secs(5);
        let err = Engine::start(&spec("minimax"), Path::new("true"), 15, timeout).unwrap_err();
        assert_eq!(err.to_string(), "Engine minimax exited (code 0)");
        let err = Engine::start(&spec("minimax"), Path::new("echo"), 15, timeout).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Engine minimax broke the protocol"),
            "{err}"
        );
        let missing = Path::new("/nonexistent/gomoku");
        let err = Engine::start(&spec("minimax"), missing, 15, timeout).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Engine minimax could not start"),
            "{err}"
        );
    }

    fn status_request() -> Request {
        Request {
            op: Some("status".into()),
            moves: Some(cells(&[Move::new(7, 5), Move::new(0, 0), Move::new(7, 6)])),
            ..Request::default()
        }
    }

    #[test]
    fn the_oracle_is_a_status_only_engine() {
        let spec = OracleSpec { rev: None };
        let mut oracle =
            Engine::start_oracle(&spec, &program(), 15, Duration::from_secs(60)).unwrap();
        assert_eq!(oracle.label(), "oracle");
        let reply = oracle.query(&status_request(), None).unwrap();
        assert!(reply["status"].is_string(), "{reply:?}");
        let err = oracle.think(&[], false).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Engine oracle: no brain: this engine answers only status requests"
        );
        assert_eq!(
            OracleSpec {
                rev: Some("main".into())
            }
            .label(),
            "oracle@main"
        );
    }

    /// A binary from before #61 requires `--brain`: the oracle falls back
    /// to `--brain random`.
    #[cfg(unix)]
    #[test]
    fn an_oracle_from_an_older_revision_starts_with_a_random_brain() {
        use std::os::unix::fs::PermissionsExt;
        // ETXTBSY ("text file busy") on Linux and macOS.
        const ETXTBSY: i32 = 26;

        let dir = std::env::temp_dir().join(format!("gomoku-legacy-oracle-{}", std::process::id()));
        // A directory left by an earlier crashed run with the same pid
        // would carry an old call log.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("calls.log");
        let stub = dir.join("gomoku-legacy");
        // Written under another name and renamed into place, so that the
        // write handle is open as briefly as possible.
        let draft = dir.join("gomoku-legacy.tmp");
        std::fs::write(
            &draft,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{log}'\ncase \" $* \" in\n  *\" --brain \"*) exec '{real}' \"$@\" ;;\n  *) echo 'error: the following required arguments were not provided: --brain' >&2; exit 2 ;;\nesac\n",
                log = log.display(),
                real = program().display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&draft, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&draft, &stub).unwrap();

        let spec = OracleSpec {
            rev: Some("old".into()),
        };
        // Another test thread may fork while the stub's write handle is
        // open, and the forked child holds it until its own exec, so the
        // stub's exec can briefly fail with ETXTBSY: retry.
        let mut attempts = 0;
        let mut oracle = loop {
            match Engine::start_oracle(&spec, &stub, 15, Duration::from_secs(60)) {
                Err(EngineError::Start { source, .. })
                    if source.raw_os_error() == Some(ETXTBSY) && attempts < 50 =>
                {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                started => break started.unwrap(),
            }
        };
        let reply = oracle.query(&status_request(), None).unwrap();
        assert!(reply["status"].is_string(), "{reply:?}");
        oracle.close();
        // A retried start may have logged an extra status-only attempt
        // first; the last two calls are the attempt and its fallback.
        let calls = std::fs::read_to_string(&log).unwrap();
        let calls: Vec<_> = calls.lines().collect();
        assert!(calls.len() >= 2, "{calls:?}");
        assert_eq!(
            calls[calls.len() - 2..],
            ["engine --size 15", "engine --brain random --size 15"]
        );
        assert!(
            calls[..calls.len() - 2]
                .iter()
                .all(|call| *call == "engine --size 15"),
            "{calls:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

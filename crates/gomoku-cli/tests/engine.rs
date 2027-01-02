//! Black-box tests of the hidden `gomoku engine` worker: the built binary
//! is run with `std::process::Command` and driven with Python's JSON-lines
//! protocol (`match_worker.py`).

use std::fs;
use std::io::{BufRead, BufReader, Lines, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use gomoku_brain::{DecisionPath, resolve_spec};
use gomoku_core::{Board, Move, Stone};
use serde_json::{Value, json};
use toml::Table;

/// A scratch directory with an empty config, so no developer
/// `gomoku.toml` is picked up.
fn scratch(name: &str, config: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gomoku-cli-engine-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).expect("temp dir is writable");
    fs::write(dir.join("gomoku.toml"), config).expect("temp dir is writable");
    dir
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Worker {
    fn start(dir: &Path, args: &[&str]) -> Self {
        let config = dir.join("gomoku.toml");
        let config = config.to_str().expect("the scratch path is UTF-8");
        Self::spawn(dir, &[args, &["--config", config]].concat())
    }

    /// `gomoku engine ARGS` run in `dir`, with no `--config` added.
    fn spawn(dir: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gomoku"))
            .arg("engine")
            .args(args)
            .current_dir(dir)
            .env_remove("GOMOKU_CONFIG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the gomoku binary starts");
        let stdin = child.stdin.take().expect("stdin is piped");
        let lines = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
        Self {
            child,
            stdin,
            lines,
        }
    }

    /// The next line, which must be a JSON object.
    fn read(&mut self) -> Value {
        let line = self
            .lines
            .next()
            .expect("the worker answers")
            .expect("stdout is readable");
        let value: Value = serde_json::from_str(&line).expect("every stdout line is JSON");
        assert!(value.is_object(), "{line}");
        value
    }

    fn ask(&mut self, request: &Value) -> Value {
        writeln!(self.stdin, "{request}").expect("the worker reads stdin");
        self.stdin.flush().expect("the worker reads stdin");
        self.read()
    }

    /// End the session with an empty line; the worker must exit with 0.
    fn finish(mut self) {
        writeln!(self.stdin).expect("the worker reads stdin");
        let status = self.child.wait().expect("the worker exits");
        assert!(status.success(), "{status}");
        assert!(
            self.lines.next().is_none(),
            "nothing after the session ends"
        );
    }
}

#[test]
fn a_worker_answers_move_settings_and_status() {
    let dir = scratch("ops", "");
    let mut worker = Worker::start(
        &dir,
        &["--brain", "alphabeta", "--overrides", r#"{"depth": 2}"#],
    );
    assert_eq!(worker.read(), json!({"ready": true, "brain": "alphabeta"}));

    let reply = worker.ask(&json!({"moves": [[7, 7]]}));
    assert_eq!(reply["move"].as_array().map(Vec::len), Some(2), "{reply}");
    assert!(reply["ms"].as_f64().is_some_and(|ms| ms >= 0.0), "{reply}");
    assert!(reply.get("path").is_none(), "{reply}");

    // The opening book answers the first move; a later move is searched.
    let reply = worker.ask(&json!({"moves": [[7, 7]], "diagnostics": true}));
    assert_eq!(reply["path"], "opening_book", "{reply}");
    let reply =
        worker.ask(&json!({"moves": [[7, 7], [0, 0], [7, 8], [0, 14]], "diagnostics": true}));
    assert_eq!(reply["path"], "alphabeta", "{reply}");

    let reply = worker.ask(&json!({"op": "settings"}));
    assert_eq!(reply["type"], "alphabeta");
    assert_eq!(reply["settings"]["depth"], 2);

    // Black has an open three and moves: a forced win in threat space.
    let three = json!([[7, 5], [0, 0], [7, 6], [0, 2], [7, 7], [0, 4]]);
    let reply =
        worker.ask(&json!({"op": "status", "moves": three, "nodes": 10000, "time_s": 10.0}));
    assert_eq!(reply["status"], "PROVED", "{reply}");
    assert!(reply["move"].is_array(), "{reply}");
    // White to move instead: White has nothing.
    let reply = worker.ask(&json!({"op": "status", "moves": three, "stone": 2}));
    assert_eq!(reply["status"], "DISPROVED", "{reply}");
    assert_eq!(reply["move"], Value::Null);
    worker.finish();
}

#[test]
fn bad_requests_get_an_error_and_the_worker_carries_on() {
    let dir = scratch("errors", "");
    let mut worker = Worker::start(&dir, &["--brain", "minimax"]);
    worker.read();
    for request in [
        json!({"op": "profile", "positions": []}),
        json!({"moves": [[7, 7], [7, 7]]}),
        json!({"moves": [[-1, 0]]}),
        json!({"op": "move"}),
        json!({"moves": [], "overrides": {"dept": 1}}),
        json!({"moves": [], "overrides": {"depth": null}}),
        json!({"op": "status", "moves": [], "stone": 3}),
    ] {
        let reply = worker.ask(&request);
        assert!(reply["error"].is_string(), "{request} -> {reply}");
    }
    writeln!(worker.stdin, "not json").unwrap();
    assert!(worker.read()["error"].is_string());
    // Still answers.
    let reply = worker.ask(&json!({"moves": [[7, 7]], "overrides": {"depth": 1}}));
    assert!(reply["move"].is_array(), "{reply}");
    worker.finish();
}

#[test]
fn a_worker_that_cannot_start_reports_an_error_and_exits() {
    let dir = scratch("start", "[brains.deep]\ntype = \"minimax\"\ndepth = 2\n");
    for args in [
        &["--brain", "nonsense"][..],
        &["--brain", "keyboard"],
        &["--brain", "minimax", "--overrides", r#"{"dept": 1}"#],
        &["--brain", "minimax", "--overrides", "[1]"],
        &["--brain", "minimax", "--size", "3"],
        &["--brain", "tictactoe"],
    ] {
        let mut worker = Worker::start(&dir, args);
        let reply = worker.read();
        assert!(reply["error"].is_string(), "{args:?}: {reply}");
        let status = worker.child.wait().unwrap();
        assert!(status.success(), "{args:?}: {status}");
    }
    // An alias from the config works.
    let mut worker = Worker::start(&dir, &["--brain", "deep"]);
    assert_eq!(worker.read()["ready"], true);
    assert_eq!(
        worker.ask(&json!({"op": "settings"}))["settings"]["depth"],
        2
    );
    worker.finish();
}

#[test]
fn the_end_of_input_ends_the_worker() {
    let dir = scratch("eof", "");
    let mut worker = Worker::start(&dir, &["--brain", "random"]);
    worker.read();
    let Worker {
        mut child,
        stdin,
        mut lines,
    } = worker;
    drop(stdin);
    assert!(child.wait().unwrap().success());
    assert!(lines.next().is_none());
}

/// Positions of 3-12 stones near the centre, from a fixed LCG.
fn positions() -> Vec<Vec<Move>> {
    let mut state: u64 = 12_345;
    let mut next = |n: u64| -> u8 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u8::try_from((state >> 33) % n).expect("n is at most 10")
    };
    (0..20)
        .map(|_| {
            let stones = 3 + next(10);
            let mut moves: Vec<Move> = Vec::new();
            while moves.len() < usize::from(stones) {
                let mv = Move::new(4 + next(7), 4 + next(7));
                if !moves.contains(&mv) {
                    moves.push(mv);
                }
            }
            moves
        })
        .collect()
}

#[test]
fn a_worker_plays_the_brain_s_own_moves() {
    let dir = scratch("moves", "");
    for (name, overrides) in [
        ("minimax", r#"{"depth": 2}"#),
        ("negamax", r#"{"depth": 2}"#),
        ("alphabeta_basic", r#"{"depth": 2}"#),
        ("alphabeta", r#"{"depth": 2}"#),
        ("threat", r#"{"depth": 2}"#),
    ] {
        let mut worker = Worker::start(&dir, &["--brain", name, "--overrides", overrides]);
        worker.read();
        let alias: Table = format!("[{name}]\ntype = \"{name}\"\ndepth = 2\n")
            .parse()
            .unwrap();
        let mut brain = resolve_spec(name, &alias).unwrap().build(None);
        let mut paths = Vec::new();
        for moves in positions() {
            let mut board = Board::new(15).unwrap();
            let mut stone = Stone::Black;
            for &mv in &moves {
                board = board.place_stone(mv, stone).unwrap();
                stone = stone.opponent().unwrap();
            }
            let expected = brain.decide(&board, stone);
            let request: Vec<[u8; 2]> = moves.iter().map(|m| [m.row, m.col]).collect();
            let reply = worker.ask(&json!({ "moves": request }));
            let mv = json!([expected.mv.row, expected.mv.col]);
            assert_eq!(reply["move"], mv, "{name} after {request:?}");
            assert!(reply.get("path").is_none(), "{reply}");
            let reply = worker.ask(&json!({ "moves": request, "diagnostics": true }));
            assert_eq!(reply["move"], mv, "{name} after {request:?}");
            let path = expected.path.map(DecisionPath::as_str);
            assert_eq!(reply["path"], json!(path), "{name} after {request:?}");
            paths.push(path);
        }
        // Only `alphabeta` and `threat` report paths.
        let reported = paths.iter().any(Option::is_some);
        assert_eq!(
            reported,
            matches!(name, "alphabeta" | "threat"),
            "{name}: {paths:?}"
        );
        worker.finish();
    }
}

#[test]
fn a_status_only_worker_answers_status_like_a_random_engine() {
    // A broken config in the working directory: the status-only worker
    // must not read it (#61).
    let broken = scratch("status-only", "this is [not toml");
    let mut oracle = Worker::spawn(&broken, &["--size", "15"]);
    assert_eq!(oracle.read(), json!({"ready": true}));
    let clean = scratch("status-random", "");
    let mut random = Worker::start(&clean, &["--brain", "random"]);
    random.read();
    for moves in positions() {
        let moves: Vec<[u8; 2]> = moves.iter().map(|mv| [mv.row, mv.col]).collect();
        for extra in [
            json!({}),
            json!({"stone": 1}),
            json!({"stone": 2}),
            json!({"space": "brain"}),
        ] {
            let mut request =
                json!({"op": "status", "moves": moves, "nodes": 2000, "time_s": 30.0});
            for (key, value) in extra.as_object().expect("an object") {
                request[key] = value.clone();
            }
            assert_eq!(oracle.ask(&request), random.ask(&request), "{request}");
        }
    }
    for request in [
        json!({"moves": [[7, 7]]}),
        json!({"op": "move", "moves": []}),
        json!({"op": "settings"}),
    ] {
        let reply = oracle.ask(&request);
        assert_eq!(
            reply["error"], "no brain: this engine answers only status requests",
            "{request}"
        );
    }
    let reply = oracle.ask(&json!({"op": "status", "moves": [], "stone": 3}));
    assert!(reply["error"].is_string(), "{reply}");
    oracle.finish();
    random.finish();
}

#[test]
fn a_status_only_worker_takes_no_config_or_overrides() {
    let dir = scratch("status-only-usage", "");
    for args in [&["--config", "gomoku.toml"][..], &["--overrides", "{}"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_gomoku"))
            .arg("engine")
            .args(args)
            .current_dir(&dir)
            .env_remove("GOMOKU_CONFIG")
            .output()
            .expect("the gomoku binary starts");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
    // An invalid size is reported on the protocol, as with a brain.
    let mut worker = Worker::spawn(&dir, &["--size", "3"]);
    assert!(worker.read()["error"].is_string());
    assert!(worker.child.wait().unwrap().success());
}

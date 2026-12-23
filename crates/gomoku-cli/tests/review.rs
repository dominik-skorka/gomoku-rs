//! End-to-end tests of `gomoku review`: the built binary plays real games
//! between engine worker processes and an oracle worker judges them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// A scratch directory with an empty `gomoku.toml`, so the engines (which
/// inherit the working directory) read no developer config.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gomoku-cli-review-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir is writable");
    fs::write(dir.join("gomoku.toml"), "").expect("temp dir is writable");
    dir.canonicalize().expect("temp dir exists")
}

fn gomoku_review(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .arg("review")
        .args(args)
        .current_dir(dir)
        .env_remove("GOMOKU_CONFIG")
        .output()
        .expect("the gomoku binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Processes whose working directory is `dir`: workers that outlived the
/// review (Linux only; elsewhere nothing is found).
fn processes_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter(|e| fs::read_link(e.path().join("cwd")).is_ok_and(|cwd| cwd == dir))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

const SMALL: [&str; 6] = [
    "--board-size",
    "9",
    "--oracle-nodes",
    "2000",
    "--oracle-time",
    "1",
];

#[test]
fn a_review_prints_progress_a_report_and_writes_json() {
    let dir = scratch("random");
    let mut args = vec!["--a", "random", "--b", "random", "--games", "2"];
    args.extend(SMALL);
    args.extend(["--out", "review.json"]);
    let output = gomoku_review(&dir, &args);
    let text = stdout(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "A: random  (working tree)");
    assert_eq!(lines[1], "B: random  (working tree)");
    assert_eq!(
        lines[2],
        "Starting engines (first start of a revision compiles)..."
    );
    assert!(lines[3].starts_with("[1/2] opening 0 (A "), "{text}");
    assert!(lines[4].starts_with("[2/2] opening 0 (A "), "{text}");
    assert_eq!(lines[5], "");
    assert!(lines[6].starts_with("Reviewed 2 games, "), "{text}");
    assert!(text.contains("\nVerdict: "), "{text}");
    assert_eq!(lines.last(), Some(&"Review written to review.json"));

    let payload: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("review.json")).unwrap()).unwrap();
    let status = payload["verdict"]["status"].as_str().unwrap();
    assert_eq!(
        output.status.code(),
        Some(i32::from(status == "FAIL")),
        "{text}\n{}",
        stderr(&output)
    );
    let games = payload["games"].as_array().unwrap();
    assert_eq!(games.len(), 2);
    for game in games {
        for key in ["game", "record", "oracle", "blunders"] {
            assert!(game.get(key).is_some(), "{key}");
        }
        let moves = game["record"]["moves"].as_array().unwrap().len();
        // The random brain reports no decision paths, but every engine move
        // has an entry; one oracle verdict per position from the opening on.
        assert_eq!(game["record"]["paths"].as_array().unwrap().len(), moves - 7);
        assert_eq!(game["oracle"].as_array().unwrap().len(), moves - 7 + 1);
    }
    assert!(
        processes_in(&dir).is_empty(),
        "workers left: {:?}",
        processes_in(&dir)
    );
}

#[test]
fn retries_that_time_out_restart_the_engine_and_leave_no_workers() {
    let dir = scratch("timeout");
    let mut args = vec![
        "--a",
        "minimax,depth=2",
        "--b",
        "minimax,depth=2",
        "--games",
        "2",
        "--escalate-timeout",
        "0.000001",
        "--no-second-oracle",
        "--no-boards",
    ];
    args.extend(SMALL);
    let output = gomoku_review(&dir, &args);
    let text = stdout(&output);
    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "{text}\n{}",
        stderr(&output)
    );
    // Every retry times out: a depth-2 search takes tens of milliseconds,
    // much longer than a busy machine delays noticing the timeout (a
    // depth-1 search takes under one, and sometimes answered first, #88).
    // The restarted engines play the second game and get the later retries.
    assert!(text.contains("[2/2] opening 0"), "{text}");
    assert!(
        text.contains("retried: repeat ? - (timeout) | deeper ? - (timeout)"),
        "{text}"
    );
    assert!(!text.contains(" ok "), "{text}");
    assert!(
        processes_in(&dir).is_empty(),
        "workers left: {:?}",
        processes_in(&dir)
    );
}

#[test]
fn bad_specs_and_options_are_usage_errors() {
    let dir = scratch("usage");
    for args in [
        &["--a", "brain=random,rev", "--b", "random"][..],
        &["--a", "random", "--b", "config=x.toml"],
        &["--a", "random", "--b", "random", "--games", "1"],
        &["--a", "random", "--b", "random", "--games", "201"],
        &["--a", "random", "--b", "random", "--jobs", "65"],
        &["--a", "random", "--b", "random", "--board-size", "4"],
        &["--a", "random", "--b", "random", "--oracle-nodes", "999"],
        &["--a", "random", "--b", "random", "--oracle-time", "0.05"],
        &["--a", "random", "--b", "random", "--oracle-time", "601"],
        &["--a", "random", "--b", "random", "--escalate-timeout", "-1"],
        &["--a", "random", "--b", "random", "--move-timeout", "nan"],
    ] {
        let output = gomoku_review(&dir, args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    let output = gomoku_review(
        &dir,
        &["--a", "random", "--b", "random", "--oracle-time", "0.05"],
    );
    assert!(
        stderr(&output).contains("0.05 is not in the range 0.1<=x<=600.0."),
        "{}",
        stderr(&output)
    );
}

#[test]
fn an_engine_that_fails_ends_the_review_and_leaves_no_workers() {
    let dir = scratch("failing");
    let output = gomoku_review(&dir, &["--a", "random", "--b", "random,no_such_setting=1"]);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stderr(&output).starts_with("error: Engine random(no_such_setting=1): "),
        "{}",
        stderr(&output)
    );
    let mut args = vec![
        "--a",
        "minimax,depth=2",
        "--b",
        "random",
        "--jobs",
        "3",
        "--move-timeout",
        "0",
    ];
    args.extend(SMALL);
    let output = gomoku_review(&dir, &args);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("did not answer within 0s"),
        "{}",
        stderr(&output)
    );
    assert!(
        processes_in(&dir).is_empty(),
        "workers left: {:?}",
        processes_in(&dir)
    );
}

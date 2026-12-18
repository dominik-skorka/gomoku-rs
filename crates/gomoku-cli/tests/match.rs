//! End-to-end tests of `gomoku match`: the built binary plays real games
//! between engine worker processes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// A scratch directory with an empty `gomoku.toml`, so the engines (which
/// inherit the working directory) read no developer config.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gomoku-cli-match-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir is writable");
    fs::write(dir.join("gomoku.toml"), "").expect("temp dir is writable");
    dir.canonicalize().expect("temp dir exists")
}

fn gomoku_match(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .arg("match")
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

/// Processes whose working directory is `dir`: engines that outlived the
/// match (Linux only; elsewhere nothing is found).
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

#[test]
fn a_match_prints_progress_and_a_report_and_writes_the_games() {
    let dir = scratch("random");
    let output = gomoku_match(
        &dir,
        &[
            "--a",
            "random",
            "--b",
            "random",
            "--games",
            "3",
            "--seed",
            "5",
            "--out",
            "games.json",
        ],
    );
    let text = stdout(&output);
    assert!(output.status.success(), "{text}\n{}", stderr(&output));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "A: random  (working tree)");
    assert_eq!(lines[1], "B: random  (working tree)");
    assert_eq!(
        lines[2],
        "Starting engines (first start of a revision compiles)..."
    );
    for (i, line) in lines[3..7].iter().enumerate() {
        assert!(
            line.starts_with(&format!("[{}/4] opening ", i + 1)),
            "{line}"
        );
        assert!(
            line.contains(" moves (") && line.contains("  \u{2014} A "),
            "{line}"
        );
    }
    assert_eq!(lines[7], "");
    assert_eq!(lines[8], "A: random");
    assert!(lines[11].starts_with("Games: 4   A wins "), "{}", lines[11]);
    assert!(
        lines[13].ends_with("from 2 opening pairs)"),
        "{}",
        lines[13]
    );
    assert_eq!(lines.last(), Some(&"Games written to games.json"));

    let saved = fs::read_to_string(dir.join("games.json")).expect("games.json is written");
    assert!(saved.starts_with(
        "{\n \"a\": \"random\",\n \"b\": \"random\",\n \"summary\": {\n  \"games\": 4,"
    ));
    let json: Value = serde_json::from_str(&saved).expect("games.json is JSON");
    let games = json["games"].as_array().expect("games");
    assert_eq!(games.len(), 4);
    let keys: Vec<&str> = games[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "opening",
            "a_is_black",
            "winner",
            "reason",
            "moves",
            "a_ms",
            "b_ms",
            "paths"
        ]
    );
    let order: Vec<(u64, bool)> = games
        .iter()
        .map(|g| {
            (
                g["opening"].as_u64().unwrap(),
                g["a_is_black"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(order, [(0, true), (0, false), (1, true), (1, false)]);
    for game in games {
        let opening: Vec<&Value> = game["moves"].as_array().unwrap().iter().take(7).collect();
        assert_eq!(opening.len(), 7, "seven opening stones by default");
    }
    assert_eq!(processes_in(&dir), Vec::<String>::new());
}

/// Moves, winner and reason of every game (think times differ per run).
fn outcomes(path: &Path) -> Vec<(Value, Value, Value)> {
    let json: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    json["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["moves"].clone(), g["winner"].clone(), g["reason"].clone()))
        .collect()
}

#[test]
fn parallel_games_equal_serial_games_for_deterministic_brains() {
    let dir = scratch("jobs");
    for (jobs, out) in [("1", "one.json"), ("2", "two.json")] {
        let output = gomoku_match(
            &dir,
            &[
                "--a",
                "minimax,depth=1",
                "--b",
                "negamax,depth=1",
                "--games",
                "4",
                "--board-size",
                "9",
                "--opening-spread",
                "2",
                "--max-moves",
                "40",
                "--jobs",
                jobs,
                "--out",
                out,
            ],
        );
        assert!(
            output.status.success(),
            "{}\n{}",
            stdout(&output),
            stderr(&output)
        );
    }
    assert_eq!(
        outcomes(&dir.join("one.json")),
        outcomes(&dir.join("two.json"))
    );
    assert_eq!(processes_in(&dir), Vec::<String>::new());
}

#[test]
fn bad_specs_and_options_are_usage_errors() {
    let dir = scratch("usage");
    for args in [
        &["--a", "brain=random,rev", "--b", "random"][..],
        &["--a", "random", "--b", "config=x.toml"],
        &["--a", "random", "--b", "random", "--games", "1"],
        &["--a", "random", "--b", "random", "--jobs", "65"],
        &["--a", "random", "--b", "random", "--move-timeout", "-1"],
        &["--a", "random", "--b", "random", "--seed", "-1"],
    ] {
        let output = gomoku_match(&dir, args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    let output = gomoku_match(&dir, &["--a", "brain=random,rev", "--b", "random"]);
    assert!(
        stderr(&output).contains("Invalid engine spec"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn an_engine_that_fails_ends_the_match_and_leaves_no_workers() {
    let dir = scratch("failing");
    // A starts; B rejects its setting, so A must be stopped too.
    let output = gomoku_match(&dir, &["--a", "random", "--b", "random,no_such_setting=1"]);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stderr(&output).starts_with("error: Engine random(no_such_setting=1): "),
        "{}",
        stderr(&output)
    );
    assert!(
        processes_in(&dir).is_empty(),
        "workers left: {:?}",
        processes_in(&dir)
    );

    // Engines that time out during games on four threads.
    let output = gomoku_match(
        &dir,
        &[
            "--a",
            "minimax,depth=2",
            "--b",
            "random",
            "--games",
            "8",
            "--jobs",
            "4",
            "--move-timeout",
            "0",
        ],
    );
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

    let output = gomoku_match(
        &dir,
        &["--a", "no_such_brain", "--b", "random", "--jobs", "4"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("Unknown brain 'no_such_brain'"),
        "{}",
        stderr(&output)
    );
    assert!(
        processes_in(&dir).is_empty(),
        "workers left: {:?}",
        processes_in(&dir)
    );
}

#[test]
fn fail_if_weaker_exits_1_only_for_a_significantly_weaker_b() {
    let dir = scratch("weaker");
    let strong_vs_random = [
        "--a",
        "minimax,depth=2",
        "--b",
        "random",
        "--games",
        "8",
        "--board-size",
        "9",
        "--opening-stones",
        "2",
        "--opening-spread",
        "1",
        "--fail-if-weaker",
    ];
    let output = gomoku_match(&dir, &strong_vs_random);
    let text = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{text}\n{}", stderr(&output));
    assert!(
        text.contains("Games: 8   A wins 8   B wins 0   draws 0"),
        "{text}"
    );
    assert!(
        text.ends_with("B is significantly weaker than A.\n"),
        "{text}"
    );
    assert_eq!(stderr(&output), "");

    let without_flag = &strong_vs_random[..strong_vs_random.len() - 1];
    let output = gomoku_match(&dir, without_flag);
    assert!(output.status.success());
    assert!(!stdout(&output).contains("significantly weaker"));
}

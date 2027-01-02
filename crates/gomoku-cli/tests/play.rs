//! Black-box tests of `gomoku play`: the built binary is run with
//! `std::process::Command`, in a scratch directory with an explicit
//! `--config`, so no `gomoku.toml` of the developer is picked up.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use gomoku_core::recorder::md5_hex;
use serde_json::Value;

/// A fresh, empty directory for one test, under `target/` so that it never
/// piles up in the system temporary directory.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gomoku-cli-play-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir is writable");
    // A project root marker: config discovery never walks above it.
    fs::create_dir_all(dir.join(".git")).expect("temp dir is writable");
    dir
}

/// Write `gomoku.toml` with `text` into `dir` and return its path.
fn config(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("gomoku.toml");
    fs::write(&path, text).expect("temp dir is writable");
    path
}

/// Run `gomoku play` with `args` in `dir`, feeding `stdin`.
fn play(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .arg("play")
        .args(args)
        .current_dir(dir)
        .env_remove("GOMOKU_CONFIG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the gomoku binary is built by cargo for integration tests");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(stdin.as_bytes())
        .expect("the binary reads stdin");
    child.wait_with_output().expect("the binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/parity")
        .join(name);
    let text = fs::read_to_string(&path).expect("parity fixture exists");
    serde_json::from_str(&text).expect("parity fixture is valid JSON")
}

/// The only `.json` recording in `dir`.
fn recording(dir: &Path) -> PathBuf {
    let files: Vec<PathBuf> = fs::read_dir(dir)
        .expect("recording directory exists")
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(files.len(), 1, "one recording in {}", dir.display());
    files[0].clone()
}

fn moves_of(record: &Value) -> Vec<(u64, u64)> {
    record["moves"]
        .as_array()
        .expect("moves is an array")
        .iter()
        .map(|m| {
            let mv = &m["move"];
            (mv["row"].as_u64().unwrap(), mv["col"].as_u64().unwrap())
        })
        .collect()
}

#[test]
fn cli_games_match_python_and_record_like_python() {
    let games = fixture("brain_games.json");
    for (index, game) in games["games"].as_array().unwrap().iter().enumerate() {
        let dir = scratch_dir(&format!("parity-{index}"));
        let cfg = config(&dir, "");
        let depth = game["depth"].as_u64().unwrap();
        let black = format!("{},depth={depth}", game["black"].as_str().unwrap());
        let white = format!("{},depth={depth}", game["white"].as_str().unwrap());
        let size = game["board_size"].as_u64().unwrap().to_string();
        let output = play(
            &dir,
            &[
                "--config",
                cfg.to_str().unwrap(),
                "--black",
                &black,
                "--white",
                &white,
                "--board-size",
                &size,
                "--record",
                "--record-dir",
                "rec",
            ],
            "",
        );
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

        let path = recording(&dir.join("rec"));
        let text = fs::read_to_string(&path).unwrap();
        let record: Value = serde_json::from_str(&text).unwrap();
        let expected: Vec<(u64, u64)> = game["moves"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m[0].as_u64().unwrap(), m[1].as_u64().unwrap()))
            .collect();
        assert_eq!(moves_of(&record), expected, "game {index}");
        assert_eq!(record["result"]["winner"], game["result"]["winner"]);

        let settings = serde_json::json!({"depth": depth, "evaluator": "pattern", "move_generator": "radius",
                "time_limit_s": 0.0});
        assert_eq!(
            record["players"][0]["provider"],
            Value::from(black.as_str())
        );
        assert_eq!(
            record["players"][1]["provider"],
            Value::from(white.as_str())
        );
        assert_eq!(record["players"][0]["settings"], settings);
        assert_eq!(record["players"][1]["settings"], settings);
        // Python's field order, as Python writes the file.
        assert!(text.contains(
            r#""depth": 2,
        "evaluator": "pattern",
        "move_generator": "radius""#
        ));

        let name = path.file_name().unwrap().to_str().unwrap();
        let sum = fs::read_to_string(path.with_extension("md5sum")).unwrap();
        assert_eq!(sum, format!("{}  {name}\n", md5_hex(text.as_bytes())));

        let out = stdout(&output);
        let shown = Path::new("rec").join(name).display().to_string();
        assert!(out.contains(&format!("  Recording to: {shown}\n")), "{out}");
        assert!(
            out.contains(&format!("\nGame recorded: {shown}\n")),
            "{out}"
        );
    }
}

/// Python's `AlphaBetaBrainSettings` fields, in the order it records them.
const ALPHABETA_FIELDS: [&str; 28] = [
    "defence_policy",
    "depth",
    "top_candidates",
    "vcf_depth",
    "qs_vcf_depth",
    "threat_ordering",
    "threat_extensions",
    "null_move_pruning",
    "null_move_reduction",
    "lmr",
    "lmr_threshold",
    "lmr_min_depth",
    "early_game_radius",
    "early_game_threshold",
    "early_game_max_candidates",
    "early_game_lmr_threshold",
    "early_game_futility_margin",
    "max_candidates",
    "futility_margin",
    "eval_ordering_depth",
    "time_limit_s",
    "opening_book",
    "selective_pns_nodes",
    "vcf_breaker_pns_nodes",
    "vcf_breaker_time_s",
    "probe_threads",
    "evaluator",
    "move_generator",
];

/// The `alphabeta` games of Python, played through the CLI: same moves,
/// and each player's recorded settings equal Python's `model_dump()`, in
/// Python's field order.
#[test]
fn cli_alphabeta_games_match_python() {
    let games = fixture("alphabeta_games.json");
    for (index, game) in games["games"].as_array().unwrap().iter().enumerate() {
        let dir = scratch_dir(&format!("alphabeta-{index}"));
        let cfg = config(&dir, "");
        let spec = |side: &str| {
            format!(
                "{},depth={}",
                game[side]["brain"].as_str().unwrap(),
                game[side]["depth"]
            )
        };
        let (black, white) = (spec("black"), spec("white"));
        let size = game["board_size"].as_u64().unwrap().to_string();
        let output = play(
            &dir,
            &[
                "--config",
                cfg.to_str().unwrap(),
                "--black",
                &black,
                "--white",
                &white,
                "--board-size",
                &size,
                "--record",
                "--record-dir",
                "rec",
            ],
            "",
        );
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let record: Value =
            serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap())
                .unwrap();
        let expected: Vec<(u64, u64)> = game["moves"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m[0].as_u64().unwrap(), m[1].as_u64().unwrap()))
            .collect();
        assert_eq!(moves_of(&record), expected, "game {index}");
        assert_eq!(record["result"]["winner"], game["result"]["winner"]);
        for (player, side) in [(0, "black"), (1, "white")] {
            let recorded = &record["players"][player]["settings"];
            let mut expected = game[side]["settings"].clone();
            if game[side]["brain"] == "negamax" {
                // Younger than the fixture (#146).
                expected["time_limit_s"] = Value::from(0.0);
            }
            assert_eq!(recorded, &expected, "game {index} {side}");
            if game[side]["brain"] == "alphabeta" {
                let keys: Vec<&str> = recorded
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect();
                assert_eq!(keys, ALPHABETA_FIELDS, "game {index} {side}");
            }
        }
    }
}

/// An `alphabeta` alias with Python's VCF and PNS features plays (#33),
/// and the recording carries `[diagnostics] top_candidates`.
#[test]
fn an_alphabeta_alias_with_vcf_plays_and_records_top_candidates() {
    let dir = scratch_dir("alphabeta-alias");
    let text = "[diagnostics]\ntop_candidates = 5\n\
                [brains.alphabeta]\ntype = \"alphabeta\"\ndepth = 2\nvcf_depth = 20\n\
                qs_vcf_depth = 12\nselective_pns_nodes = 1000\ntime_limit_s = 120.0\n";
    let cfg = config(&dir, text);
    let args = [
        "--config",
        cfg.to_str().unwrap(),
        "--board-size",
        "9",
        "--white",
        "negamax,depth=1",
        "--black",
        "alphabeta",
        "--record",
        "--record-dir",
        "rec",
    ];
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let record: Value =
        serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap()).unwrap();
    let settings = &record["players"][0]["settings"];
    assert_eq!(settings["depth"], 2);
    assert_eq!(settings["top_candidates"], 5);
    assert_eq!(settings["vcf_depth"], 20);
    assert_eq!(settings["qs_vcf_depth"], 12);
    assert_eq!(settings["selective_pns_nodes"], 1000);
    assert_eq!(settings["time_limit_s"], 120.0);
}

/// Python's shipped `[brains.alphabeta]` alias plays (#33), and the
/// recording holds Python's `model_dump()` of it in Python's key order.
#[test]
fn python_alphabeta_alias_plays_and_records_pythons_settings() {
    let dir = scratch_dir("alphabeta-shipped");
    let toml = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/parity/settings/gomoku.toml"),
    )
    .unwrap();
    let cfg = config(&dir, &toml);
    let args = [
        "--config",
        cfg.to_str().unwrap(),
        "--board-size",
        "9",
        "--black",
        "alphabeta",
        "--white",
        "negamax,depth=1",
        "--record",
        "--record-dir",
        "rec",
    ];
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let record: Value =
        serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap()).unwrap();
    let recorded = &record["players"][0]["settings"];
    let cases = fixture("alphabeta_settings.json");
    let alias = cases["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["settings"]["selective_pns_nodes"] == 200_000)
        .expect("the shipped alias is a settings case");
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    // The fixture's keys are sorted; Python's model_dump() follows the
    // field order of `AlphaBetaBrainSettings`.
    assert_eq!(
        keys(recorded),
        [
            "defence_policy",
            "depth",
            "top_candidates",
            "vcf_depth",
            "qs_vcf_depth",
            "threat_ordering",
            "threat_extensions",
            "null_move_pruning",
            "null_move_reduction",
            "lmr",
            "lmr_threshold",
            "lmr_min_depth",
            "early_game_radius",
            "early_game_threshold",
            "early_game_max_candidates",
            "early_game_lmr_threshold",
            "early_game_futility_margin",
            "max_candidates",
            "futility_margin",
            "eval_ordering_depth",
            "time_limit_s",
            "opening_book",
            "selective_pns_nodes",
            "vcf_breaker_pns_nodes",
            "vcf_breaker_time_s",
            "probe_threads",
            "evaluator",
            "move_generator"
        ]
    );
    let mut sorted = keys(recorded);
    sorted.sort();
    assert_eq!(sorted, keys(&alias["valid"]));
    for (key, value) in alias["valid"].as_object().unwrap() {
        if key != "top_candidates" {
            assert_eq!(&recorded[key], value, "{key}");
        }
    }
}

/// Python's shipped `[brains.threat]` alias plays (#32), and the recording
/// holds Python's `model_dump()` of it, nested tables and fallback included,
/// in Python's key order.
#[test]
fn python_threat_alias_plays_and_records_pythons_settings() {
    let dir = scratch_dir("threat-alias");
    let toml = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/parity/settings/gomoku.toml"),
    )
    .unwrap();
    let cfg = config(&dir, &toml);
    let args = [
        "--config",
        cfg.to_str().unwrap(),
        "--board-size",
        "9",
        "--black",
        "threat",
        "--white",
        "negamax,depth=1",
        "--record",
        "--record-dir",
        "rec",
    ];
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let record: Value =
        serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap()).unwrap();
    let recorded = &record["players"][0]["settings"];
    let cases = fixture("threat_settings.json");
    let alias = cases["cases"].as_array().unwrap().last().unwrap();
    // Python has no `defence_search_time_s` (#113).
    let mut python = recorded.clone();
    let rust_only = python
        .as_object_mut()
        .unwrap()
        .remove("defence_search_time_s");
    assert_eq!(rust_only, Some(Value::from(0.0)));
    assert_eq!(python, alias["valid"], "Python's model_dump() of the alias");
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(
        keys(recorded),
        [
            "defence_policy",
            "depth",
            "vcf_depth",
            "vct_depth",
            "threat_search",
            "pns_nodes",
            "time_limit_s",
            "pns_time_s",
            "defence_search_time_s",
            "probe_threads",
            "threats",
            "fallback"
        ]
    );
    assert_eq!(
        keys(&recorded["threats"]),
        ["own", "opponent", "defence", "forks"]
    );
    assert_eq!(
        keys(&recorded["threats"]["own"]),
        ["fours", "split_fours", "threes", "split_threes"]
    );
    assert_eq!(
        keys(&recorded["fallback"])[..3],
        ["defence_policy", "depth", "top_candidates"]
    );
}

/// A time limit is ported (#20): the game is played and the limit
/// recorded.
#[test]
fn alphabeta_plays_with_a_time_limit() {
    let dir = scratch_dir("alphabeta-time-limit");
    let args = [
        "--board-size",
        "9",
        "--black",
        "alphabeta,time_limit_s=0.2",
        "--white",
        "negamax",
        "--record",
        "--record-dir",
        "rec",
    ];
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let record: Value =
        serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap()).unwrap();
    assert!(
        moves_of(&record).len() >= 9,
        "a game needs at least 9 moves to end"
    );
    assert_eq!(record["players"][0]["settings"]["time_limit_s"], 0.2);
}

/// `alphabeta_basic` in place of negamax plays the same games, and its
/// recording names it with negamax's settings.
#[test]
fn alphabeta_basic_replays_the_negamax_games() {
    let games = fixture("brain_games.json");
    for (index, game) in games["games"].as_array().unwrap().iter().enumerate() {
        let dir = scratch_dir(&format!("alphabeta-basic-{index}"));
        let cfg = config(&dir, "[brains.pruned]\ntype = \"alphabeta_basic\"\n");
        let depth = game["depth"].as_u64().unwrap();
        let spec = |side: &str| {
            let brain = game[side].as_str().unwrap();
            let brain = if brain == "negamax" {
                "alphabeta_basic"
            } else {
                brain
            };
            format!("{brain},depth={depth}")
        };
        let (black, white) = (spec("black"), spec("white"));
        let size = game["board_size"].as_u64().unwrap().to_string();
        let output = play(
            &dir,
            &[
                "--config",
                cfg.to_str().unwrap(),
                "--black",
                &black,
                "--white",
                &white,
                "--board-size",
                &size,
                "--record",
                "--record-dir",
                "rec",
            ],
            "",
        );
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let record: Value =
            serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap())
                .unwrap();
        let expected: Vec<(u64, u64)> = game["moves"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m[0].as_u64().unwrap(), m[1].as_u64().unwrap()))
            .collect();
        assert_eq!(moves_of(&record), expected, "game {index}");
        assert_eq!(record["result"]["winner"], game["result"]["winner"]);
        let pruned = usize::from(game["black"] != "negamax");
        assert_eq!(
            record["players"][pruned]["provider"],
            Value::from(format!("alphabeta_basic,depth={depth}"))
        );
        assert_eq!(
            record["players"][pruned]["settings"],
            serde_json::json!({"depth": depth, "evaluator": "pattern", "move_generator": "radius"})
        );
    }
}

#[test]
fn output_shows_turns_board_and_win() {
    let dir = scratch_dir("keyboard-win");
    let cfg = config(&dir, "");
    // Bad format, off-board and occupied cells are asked again.
    let script = "a1\nb1\nzz\nA2\nZ9\nB2\nA3\na1\nB3\nA4\nB4\nA5\n";
    let output = play(
        &dir,
        &[
            "--config",
            cfg.to_str().unwrap(),
            "--black",
            "keyboard",
            "--white",
            "keyboard",
            "--board-size",
            "5",
        ],
        script,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(
        out.starts_with("\nGomoku 5x5\n  Black: keyboard\n  White: keyboard\n\n"),
        "{out}"
    );
    assert!(
        out.contains("\nMove #1 — Black to play\nBlack — enter move (e.g. H8): "),
        "{out}"
    );
    assert!(
        out.contains("Invalid format. Use letter + number, e.g. H8\n"),
        "{out}"
    );
    assert!(out.contains("Out of bounds. Board is 5x5\n"), "{out}");
    assert!(
        out.contains("Cell already occupied. Choose another.\n"),
        "{out}"
    );
    let final_board = "    A B C D E\n \
                       1  ● ○ · · ·  1\n \
                       2  ● ○ · · ·  2\n \
                       3  ● ○ · · ·  3\n \
                       4  ● ○ · · ·  4\n \
                       5  ● · · · ·  5\n    \
                       A B C D E\n";
    assert!(
        out.ends_with(&format!(
            "\nMove #9 — Black to play\nBlack — enter move (e.g. H8): {final_board}\n\
             Black wins after 9 moves!\nWinning line: A1, A2, A3, A4, A5\n"
        )),
        "{out}"
    );
    assert!(
        !out.contains('\x1b'),
        "no colours when stdout is not a terminal"
    );
    assert!(!out.contains("Recording to"), "recording is off by default");
}

#[test]
fn output_shows_draw() {
    let dir = scratch_dir("keyboard-draw");
    let cfg = config(&dir, "");
    let moves = "D5 B3 C1 E3 B5 E5 B1 C3 A1 D4 C4 D2 C2 A4 E1 C5 B2 E4 D3 B4 A3 D1 E2 A5 A2";
    let script = format!("{}\n", moves.replace(' ', "\n"));
    let output = play(
        &dir,
        &[
            "--config",
            cfg.to_str().unwrap(),
            "--black",
            "keyboard",
            "--white",
            "keyboard",
            "--board-size",
            "5",
        ],
        &script,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("\nMove #25 — Black to play\n"), "{out}");
    assert!(
        out.ends_with("\nDraw! Board filled after 25 moves.\n"),
        "{out}"
    );
}

#[test]
fn closed_keyboard_input_is_an_error() {
    let dir = scratch_dir("keyboard-eof");
    let cfg = config(&dir, "");
    let output = play(
        &dir,
        &[
            "--config",
            cfg.to_str().unwrap(),
            "--white",
            "minimax,depth=1",
        ],
        "H8\n",
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "error: keyboard input closed before the game ended\n"
    );
}

fn assert_usage_error(args: &[&str], cfg_text: &str, expected: &str) {
    let dir = scratch_dir("usage");
    let cfg = config(&dir, cfg_text);
    let mut all = vec!["--config", cfg.to_str().unwrap()];
    all.extend_from_slice(args);
    let output = play(&dir, &all, "");
    assert_eq!(
        output.status.code(),
        Some(2),
        "{args:?}: {}",
        stderr(&output)
    );
    let err = stderr(&output);
    assert!(err.contains(expected), "{args:?}: {err}");
    assert!(err.contains("Usage: gomoku play"), "{err}");
    assert!(stdout(&output).is_empty(), "nothing is played");
}

#[test]
fn player_spec_errors_are_usage_errors() {
    let aliases = "[brains.fast]\ntype = \"minimax\"\ndepth = 1\n";
    assert_usage_error(
        &["--black", "foo"],
        aliases,
        "invalid value for '--black': Unknown provider 'foo'. Available: alphabeta, alphabeta_basic, fast, keyboard, mcts, minimax, negamax, random, threat, tictactoe",
    );
    assert_usage_error(
        &["--white", "fast,dept=2"],
        aliases,
        "invalid value for '--white': --white fast: unknown setting 'dept'; valid here: depth, evaluator, move_generator",
    );
    assert_usage_error(
        &["--black", "minimax,depth=0"],
        "",
        "--black minimax: depth: must be 1-10",
    );
    assert_usage_error(
        &["--black", "minimax,evaluator=nope"],
        "",
        "--black minimax: unknown evaluator \"nope\"",
    );
    assert_usage_error(
        &["--black", "negamax,fallback.depth=8"],
        "",
        "--black negamax: unknown setting 'fallback'",
    );
    assert_usage_error(
        &["--black", "minimax,depth"],
        "",
        "Invalid brain 'minimax,depth': expected KEY=VALUE, got 'depth'",
    );
    assert_usage_error(
        &["--black", "alphabeta_basic,depth=11"],
        "",
        "--black alphabeta_basic: depth: must be 1-10",
    );
    assert_usage_error(
        &["--black", "alphabeta_basic,time_limit_s=1"],
        "",
        "invalid value for '--black': --black alphabeta_basic: unknown setting 'time_limit_s'; valid here: depth, evaluator, move_generator",
    );
    assert_usage_error(
        &["--black", "mcts"],
        "",
        "--black mcts: brain type \"mcts\" is not available in the Rust port yet",
    );
    assert_usage_error(
        &["--black", "threat,probe_threads=65"],
        "",
        "--black threat: probe_threads: must be 1-64",
    );
    assert_usage_error(
        &["--black", "threat,threats.own.five=true"],
        "",
        "--black threat: unknown setting 'threats.own.five'; valid here: fours, split_fours, split_threes, threes",
    );
    assert_usage_error(
        &["--board-size", "6"],
        "[game]\nwin_length = 7\n",
        "invalid value for '--board-size'",
    );
}

#[test]
fn a_brain_plays_only_five_in_a_row() {
    for brain in [
        "random",
        "minimax",
        "negamax",
        "alphabeta_basic",
        "alphabeta",
        "threat",
    ] {
        for (size, length) in [(3, 3), (9, 4)] {
            assert_usage_error(
                &["--black", "keyboard", "--white", brain],
                &format!("[game]\nboard_size = {size}\nwin_length = {length}\n"),
                &format!(
                    "--white {brain}: does not play {length} in a row on a {size}x{size} board"
                ),
            );
        }
    }
}

#[test]
fn tictactoe_plays_itself_to_a_draw_and_no_other_game() {
    let dir = scratch_dir("tictactoe-brain");
    config(&dir, "[game]\nboard_size = 3\nwin_length = 3\n");
    let args = ["--black", "tictactoe", "--white", "tictactoe,strength=hard"];
    let output = play(&dir, &args, "");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("Draw"), "{}", stdout(&output));
    assert_usage_error(
        &["--black", "keyboard", "--white", "tictactoe"],
        "",
        "--white tictactoe: does not play 5 in a row on a 15x15 board",
    );
}

#[test]
fn two_people_play_tic_tac_toe_and_see_it_again() {
    let dir = scratch_dir("tic-tac-toe");
    config(&dir, "[game]\nboard_size = 3\nwin_length = 3\n");
    let args = ["--black", "keyboard", "--white", "keyboard", "--record"];
    let output = play(&dir, &args, "A1\nB1\nB2\nC1\nC3\n");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("Winning line: A1, B2, C3"));

    let shown = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .arg("playback")
        .arg(recording(&dir.join("recordings")))
        .args(["--from-move", "5"])
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs");
    assert!(shown.status.success(), "{}", stderr(&shown));
    assert!(stdout(&shown).contains("Gomoku 3x3"));
    assert!(stdout(&shown).contains("Black wins after 5 moves!"));
}

#[test]
fn board_size_out_of_range_is_a_usage_error() {
    let dir = scratch_dir("board-size");
    for size in ["2", "26", "x"] {
        let output = play(&dir, &["--board-size", size], "");
        assert_eq!(output.status.code(), Some(2), "{size}");
        assert!(
            stderr(&output).contains("--board-size"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn missing_config_is_a_usage_error() {
    let dir = scratch_dir("missing-config");
    let output = play(&dir, &["--config", "nope.toml"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("Path 'nope.toml' does not exist."));
}

#[test]
fn invalid_config_is_an_error() {
    let dir = scratch_dir("invalid-config");
    let cfg = config(&dir, "[game\n");
    let output = play(&dir, &["--config", cfg.to_str().unwrap()], "");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error: "),
        "{}",
        stderr(&output)
    );
}

#[test]
fn aliases_and_overrides_from_config_are_recorded() {
    let dir = scratch_dir("alias");
    let cfg = config(
        &dir,
        "[brains.fast]\ntype = \"negamax\"\ndepth = 3\nevaluator = \"pattern_open3\"\n",
    );
    let output = play(
        &dir,
        &[
            "--config",
            cfg.to_str().unwrap(),
            "--black",
            "fast,depth=1",
            "--white",
            "random",
            "--board-size",
            "5",
            "--seed",
            "3",
            "--record",
            "--record-dir",
            "rec",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let record: Value =
        serde_json::from_str(&fs::read_to_string(recording(&dir.join("rec"))).unwrap()).unwrap();
    assert_eq!(record["players"][0]["provider"], "fast,depth=1");
    assert_eq!(
        record["players"][0]["settings"],
        serde_json::json!({"depth": 1, "evaluator": "pattern_open3", "move_generator": "radius",
            "time_limit_s": 0.0})
    );
    assert_eq!(record["players"][1]["provider"], "random");
    assert_eq!(record["players"][1]["settings"], serde_json::json!({}));
}

#[test]
fn recording_follows_config_defaults() {
    let fast = [
        "--black",
        "minimax,depth=1",
        "--white",
        "negamax,depth=1",
        "--board-size",
        "5",
    ];

    // Enabled in the config: recorded into the configured directory.
    let dir = scratch_dir("record-on");
    let cfg = config(&dir, "[recording]\nenabled = true\ndirectory = \"games\"\n");
    let mut args = vec!["--config", cfg.to_str().unwrap()];
    args.extend_from_slice(&fast);
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let path = recording(&dir.join("games"));
    assert!(stdout(&output).contains(&format!(
        "Recording to: {}",
        Path::new("games").join(path.file_name().unwrap()).display()
    )));

    // --no-record wins over the config.
    let dir = scratch_dir("record-off");
    let cfg = config(&dir, "[recording]\nenabled = true\ndirectory = \"games\"\n");
    let mut args = vec!["--config", cfg.to_str().unwrap(), "--no-record"];
    args.extend_from_slice(&fast);
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(!dir.join("games").exists());
    assert!(!stdout(&output).contains("Recording to"));

    // --record with the default directory `recordings`; the last flag wins.
    let dir = scratch_dir("record-default-dir");
    let cfg = config(&dir, "");
    let mut args = vec!["--config", cfg.to_str().unwrap(), "--no-record", "--record"];
    args.extend_from_slice(&fast);
    let output = play(&dir, &args, "");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    recording(&dir.join("recordings"));
}

#[test]
fn seed_repeats_games_with_random_players() {
    let dir = scratch_dir("seed");
    let cfg = config(&dir, "");
    let run = |seed: &str| {
        let output = play(
            &dir,
            &[
                "--config",
                cfg.to_str().unwrap(),
                "--black",
                "random",
                "--white",
                "random",
                "--board-size",
                "9",
                "--seed",
                seed,
            ],
            "",
        );
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        stdout(&output)
    };
    let first = run("7");
    assert_eq!(first, run("7"));
    assert_ne!(first, run("8"));
}

//! Black-box tests of `gomoku playback`, driven by line commands on a pipe.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// The recording exported from Python in #3 (alphabeta vs random, 9 moves).
fn parity_recording() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/parity/recordings/gomoku_20260405_143012.json")
}

/// A fresh, empty directory for one test, under `target/` so that it never
/// piles up in the system temporary directory. Its `.git` marker stops the
/// config walk-up there, so the repository's own `gomoku.toml` is not read.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gomoku-cli-playback-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).expect("temp dir is writable");
    dir
}

fn run(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .args(args)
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

fn playback(file: &Path, extra: &[&str], stdin: &str) -> (String, String, Option<i32>) {
    let mut args = vec!["playback", file.to_str().unwrap()];
    args.extend_from_slice(extra);
    let output = run(&args, stdin);
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

/// The move lines in the order they were shown.
fn steps(out: &str) -> Vec<String> {
    out.lines()
        .filter(|l| l.starts_with("  Move ") || l.starts_with("  Start"))
        .map(str::to_owned)
        .collect()
}

const FOOTER: &str = "\n  n next  |  p previous  |  q quit\n";

/// Python's `render_playback_info`, `render_board`, the move line and
/// `render_result` for the last move of the parity recording (printed by
/// the Python CLI code at the reference commit; Rich wraps the long player
/// line at 80 columns, which this port does not).
const PYTHON_FINAL_SCREEN: &str = "
Gomoku 15x15 — Playback
  Black: alphabeta (depth=4, time_limit_s=0.4, evaluator=pattern_open3, move_generator=radius)
  White: random
  Played: 2026-04-05 14:30:12 → 2026-04-05 14:30:15
  Moves: 9  |  Result: Black wins

    A B C D E F G H I J K L M N O
 1  · · · · · · · · · · · · · · ·  1
 2  · · · · · · · · · · · · · · ·  2
 3  · · · · · · · · · · · · · · ·  3
 4  · · · · · · · · · · · · · · ·  4
 5  · · · · · · · · · · · · · · ·  5
 6  · · · · · ○ · · · · · · · · ·  6
 7  · · · · · · · ● ○ · · · · · ·  7
 8  · · · · · · · ● ○ · · · · · ·  8
 9  · · · · · · · ● ○ · · · · · ·  9
10  · · · · · · · ● · · · · · · ·  10
11  · · · · · · · ● · · · · · · ·  11
12  · · · · · · · · · · · · · · ·  12
13  · · · · · · · · · · · · · · ·  13
14  · · · · · · · · · · · · · · ·  14
15  · · · · · · · · · · · · · · ·  15
    A B C D E F G H I J K L M N O
  Move 9/9: Black → H11  (think: 250ms)

Black wins after 9 moves!
Winning line: H7, H8, H9, H10, H11
";

#[test]
fn final_position_matches_python_output() {
    let (out, err, code) = playback(&parity_recording(), &["--from-move", "9"], "q\n");
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out, format!("{PYTHON_FINAL_SCREEN}{FOOTER}"));
}

#[test]
fn steps_forward_and_back_and_clamps_at_both_ends() {
    let script = format!("{}{}q\n", "n\n".repeat(10), "p\n".repeat(11));
    let (out, err, code) = playback(&parity_recording(), &[], &script);
    assert_eq!(code, Some(0), "{err}");
    let shown = steps(&out);
    let mut expected: Vec<String> = Vec::new();
    let line = |n: usize| {
        if n == 0 {
            "  Start — move 0/9".to_owned()
        } else {
            let found = out
                .lines()
                .find(|l| l.starts_with(&format!("  Move {n}/9: ")))
                .expect("every move is shown");
            found.to_owned()
        }
    };
    // Starts at move 1, ten steps forward stop at 9, eleven back stop at 0.
    let mut current = 1_usize;
    expected.push(line(current));
    for _ in 0..10 {
        current = (current + 1).min(9);
        expected.push(line(current));
    }
    for _ in 0..11 {
        current = current.saturating_sub(1);
        expected.push(line(current));
    }
    assert_eq!(shown, expected);
    assert_eq!(shown[1], "  Move 2/9: White → I8  (think: 1500ms)");
    // The result is shown only at the last move (three times: 9, 9, 9).
    assert_eq!(out.matches("Black wins after 9 moves!").count(), 3);
    assert_eq!(out.matches("Moves: 9  |  Result: Black wins").count(), 1);
}

#[test]
fn from_move_is_clamped_and_end_of_input_quits() {
    for (from, first) in [
        ("0", "  Start — move 0/9"),
        ("-3", "  Start — move 0/9"),
        ("4", "  Move 4/9: "),
        ("99", "  Move 9/9: "),
    ] {
        let (out, err, code) = playback(&parity_recording(), &["--from-move", from], "");
        assert_eq!(code, Some(0), "{err}");
        let shown = steps(&out);
        assert_eq!(shown.len(), 1, "{from}: {out}");
        assert!(shown[0].starts_with(first), "{from}: {}", shown[0]);
    }
}

#[test]
fn other_input_shows_the_position_again() {
    let (out, _, code) = playback(&parity_recording(), &[], "x\n\nq\n");
    assert_eq!(code, Some(0));
    assert_eq!(steps(&out).len(), 3);
    assert!(steps(&out).iter().all(|l| l.starts_with("  Move 1/9: ")));
}

#[test]
fn replays_a_recording_made_by_the_cli() {
    let dir = scratch_dir("own");
    fs::write(dir.join("gomoku.toml"), "").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .args([
            "play",
            "--config",
            "gomoku.toml",
            "--black",
            "random",
            "--white",
            "random",
            "--board-size",
            "5",
            "--seed",
            "11",
            "--record",
            "--record-dir",
            "rec",
        ])
        .current_dir(&dir)
        .env_remove("GOMOKU_CONFIG")
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs");
    assert_eq!(output.status.code(), Some(0));
    let file = fs::read_dir(dir.join("rec"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .expect("a recording was written");
    let played = String::from_utf8_lossy(&output.stdout).into_owned();
    let total = played.matches("\nMove #").count();
    let (out, err, code) = playback(&file, &["--from-move", "999"], "");
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains(&format!("  Moves: {total}  |  Result: ")),
        "{out}"
    );
    assert!(out.contains("  Black: random\n  White: random\n"), "{out}");
}

#[test]
fn bad_files_are_errors_not_panics() {
    let dir = scratch_dir("bad");

    let (_, err, code) = playback(&dir.join("missing.json"), &[], "");
    assert_eq!(code, Some(2));
    assert!(err.contains("does not exist"), "{err}");

    let (_, err, code) = playback(&dir, &[], "");
    assert_eq!(code, Some(2));
    assert!(err.contains("is a directory"), "{err}");

    let broken = dir.join("broken.json");
    fs::write(&broken, "{not json").unwrap();
    let (_, err, code) = playback(&broken, &[], "");
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("error: ") && err.contains("invalid recording"),
        "{err}"
    );

    // A legal file with an illegal game: the second move takes the first cell.
    let text = fs::read_to_string(parity_recording()).unwrap();
    let mut record: serde_json::Value = serde_json::from_str(&text).unwrap();
    record["moves"][1]["move"] = record["moves"][0]["move"].clone();
    let illegal = dir.join("illegal.json");
    fs::write(&illegal, record.to_string()).unwrap();
    let (out, err, code) = playback(&illegal, &[], "");
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("error: invalid recording: move 2 (H8): "),
        "{err}"
    );
    assert!(out.is_empty(), "nothing is shown for an illegal game");
}

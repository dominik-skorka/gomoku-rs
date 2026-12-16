//! Black-box test of `gomoku --version`.

use std::process::Command;

#[test]
fn prints_version_and_exits_successfully() {
    let output = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .arg("--version")
        .output()
        .expect("the gomoku binary is built by cargo for integration tests");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("gomoku {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn without_a_command_prints_help_and_fails() {
    let output = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .output()
        .expect("the gomoku binary is built by cargo for integration tests");

    assert_eq!(output.status.code(), Some(2));
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(help.contains("play"), "{help}");
    assert!(help.contains("playback"), "{help}");
}

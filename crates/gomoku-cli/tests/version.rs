//! Black-box test of the `gomoku` binary.

use std::process::Command;

#[test]
fn prints_version_and_exits_successfully() {
    let output = Command::new(env!("CARGO_BIN_EXE_gomoku"))
        .output()
        .expect("the gomoku binary is built by cargo for integration tests");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("gomoku {}\n", env!("CARGO_PKG_VERSION"))
    );
}

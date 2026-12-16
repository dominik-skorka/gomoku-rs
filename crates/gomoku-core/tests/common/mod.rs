//! Helpers shared by the parity tests.

// Each test binary includes this module and uses a different subset.
#![allow(dead_code, reason = "shared by several test binaries")]

use std::path::PathBuf;

/// `tests/fixtures/parity` at the workspace root.
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/parity")
}

/// A parsed JSON fixture.
pub fn load(name: &str) -> serde_json::Value {
    let path = fixture_dir().join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A JSON number as `usize`.
pub fn num(value: &serde_json::Value) -> usize {
    usize::try_from(
        value
            .as_u64()
            .expect("fixture numbers are non-negative integers"),
    )
    .expect("fits usize")
}

/// A JSON number as `u8`.
pub fn coord(value: &serde_json::Value) -> u8 {
    u8::try_from(num(value)).expect("coordinates fit u8")
}

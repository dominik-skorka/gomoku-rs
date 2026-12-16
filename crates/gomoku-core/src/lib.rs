//! Core of the Gomoku (Five in a Row) engine: board, rules, settings and
//! game recordings.
//!
//! Rust port of the `gomoku` package of the Python reference implementation
//! (<https://github.com/dominik-skorka/gomoku>).

/// Returns the version of this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(gomoku_core::version(), env!("CARGO_PKG_VERSION"));
/// ```
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

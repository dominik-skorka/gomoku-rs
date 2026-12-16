//! Brains of the Gomoku engine: search, evaluation and move generation.
//!
//! Rust port of the `gomoku-brain` package of the Python reference
//! implementation (<https://github.com/dominik-skorka/gomoku>).

/// Returns the version of this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(gomoku_brain::version(), env!("CARGO_PKG_VERSION"));
/// ```
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

//! The repository's own `gomoku.toml` (#59): it loads, every alias in it
//! resolves to a brain, it equals the Python reference implementation's
//! file (the parity fixture) apart from the documented differences, and
//! the CLI's walk-up from inside the repository finds it.

use std::path::{Path, PathBuf};

use gomoku_brain::resolve_spec;
use gomoku_core::settings::{Settings, find_config_file_with};

/// The repository root (two levels above this crate).
fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root exists")
}

fn repository_config() -> Settings {
    Settings::from_file(&repository_root().join("gomoku.toml"))
        .expect("the repository gomoku.toml loads")
}

#[test]
fn every_alias_resolves() {
    let settings = repository_config();
    let aliases: Vec<&str> = settings.brains.keys().map(String::as_str).collect();
    assert_eq!(aliases, ["alphabeta", "minimax", "negamax", "threat"]);
    for alias in aliases {
        resolve_spec(alias, &settings.brains).unwrap_or_else(|e| panic!("{alias}: {e}"));
    }
}

#[test]
fn equals_python_config_without_the_left_out_aliases() {
    let fixture = repository_root().join("tests/fixtures/parity/settings/gomoku.toml");
    let mut python = Settings::from_file(&fixture).expect("Python gomoku.toml loads");
    // mcts is not ported; [evaluation] and [bitboard] are not interpreted.
    assert!(python.brains.remove("mcts").is_some(), "Python ships mcts");
    // Removed from this repository's file by decision (#81).
    assert!(
        python.brains.remove("alphabeta_depth_6").is_some(),
        "Python ships alphabeta_depth_6"
    );
    assert_eq!(repository_config(), python);
}

#[test]
fn walk_up_from_a_crate_finds_the_repository_config() {
    let found = find_config_file_with(None, Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .expect("a gomoku.toml above the crate");
    assert_eq!(found, repository_root().join("gomoku.toml"));
}

//! The repository's own `gomoku.toml` (#59): it loads, every alias in it
//! resolves to a brain, it equals the Python reference implementation's
//! file (the parity fixture) apart from the documented differences and the
//! values tuned in Rust ([`TUNED`]), and the CLI's walk-up from inside the
//! repository finds it.

use std::path::{Path, PathBuf};

use gomoku_brain::resolve_spec;
use gomoku_core::settings::{Settings, find_config_file_with};
use toml::Value;

/// The brain settings tuned for the Rust engine (#69, #82): alias, key,
/// Python's value (`None` where its file leaves the default) and ours. Every
/// other value must equal Python's.
const TUNED: [(&str, &str, Option<Value>, Value); 5] = [
    (
        "alphabeta",
        "depth",
        Some(Value::Integer(4)),
        Value::Integer(6),
    ),
    (
        "alphabeta",
        "qs_vcf_depth",
        Some(Value::Integer(12)),
        Value::Integer(6),
    ),
    (
        "alphabeta",
        "time_limit_s",
        Some(Value::Float(120.0)),
        Value::Float(10.0),
    ),
    (
        "threat",
        "pns_nodes",
        Some(Value::Integer(120_000)),
        Value::Integer(480_000),
    ),
    ("threat", "probe_threads", None, Value::Integer(4)),
];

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
fn equals_python_config_apart_from_left_out_and_tuned_aliases() {
    let fixture = repository_root().join("tests/fixtures/parity/settings/gomoku.toml");
    let mut python = Settings::from_file(&fixture).expect("Python gomoku.toml loads");
    // mcts is not ported; [evaluation] and [bitboard] are not interpreted.
    assert!(python.brains.remove("mcts").is_some(), "Python ships mcts");
    // Removed from this repository's file by decision (#81).
    assert!(
        python.brains.remove("alphabeta_depth_6").is_some(),
        "Python ships alphabeta_depth_6"
    );
    for (alias, key, theirs, ours) in TUNED {
        let table = python.brains[alias].as_table_mut().expect("a table");
        let old = table.insert(key.to_owned(), ours);
        assert_eq!(old, theirs, "Python's {alias}.{key}");
    }
    assert_eq!(repository_config(), python);
}

#[test]
fn walk_up_from_a_crate_finds_the_repository_config() {
    let found = find_config_file_with(None, Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .expect("a gomoku.toml above the crate");
    assert_eq!(found, repository_root().join("gomoku.toml"));
}

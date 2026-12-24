//! The repository's own `gomoku.toml` (#59): it loads, every alias in it
//! resolves to a brain, it equals the Python reference implementation's
//! file (the parity fixture) apart from the documented differences and the
//! values tuned in Rust ([`tuned`]), and the CLI's walk-up from inside the
//! repository finds it.

use std::path::{Path, PathBuf};

use gomoku_brain::resolve_spec;
use gomoku_core::settings::{Settings, find_config_file_with};
use toml::Value;

const fn int(value: i64) -> Value {
    Value::Integer(value)
}

const fn float(value: f64) -> Value {
    Value::Float(value)
}

const ON: Value = Value::Boolean(true);

/// The brain settings tuned for the Rust engine (#69, #82, #93, #113, #121):
/// table under
/// `[brains]`, key, Python's value (`None` where its file leaves the default)
/// and ours. Every other value must equal Python's.
fn tuned() -> [(&'static str, &'static str, Option<Value>, Value); 15] {
    [
        ("alphabeta", "depth", Some(int(4)), int(6)),
        ("alphabeta", "qs_vcf_depth", Some(int(12)), int(6)),
        ("alphabeta", "time_limit_s", Some(float(120.0)), float(10.0)),
        (
            "alphabeta",
            "defence_policy",
            None,
            Value::from("constrained"),
        ),
        ("threat", "pns_nodes", Some(int(120_000)), int(480_000)),
        ("threat", "probe_threads", None, int(4)),
        ("threat", "defence_search_time_s", None, float(1.0)),
        ("threat.fallback", "depth", Some(int(5)), int(7)),
        (
            "threat.fallback",
            "eval_ordering_depth",
            Some(int(11)),
            int(3),
        ),
        ("threat.fallback", "max_candidates", Some(int(12)), int(20)),
        ("threat.fallback", "time_limit_s", None, float(10.0)),
        ("threat.fallback", "qs_vcf_depth", None, int(6)),
        ("threat.fallback", "threat_extensions", None, int(2)),
        ("threat.fallback", "null_move_pruning", None, ON),
        ("threat.fallback", "lmr", None, ON),
    ]
}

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
    for (path, key, theirs, ours) in tuned() {
        let mut tables = path.split('.');
        let alias = tables.next().expect("split gives at least one part");
        let table = tables.fold(&mut python.brains[alias], |table, name| &mut table[name]);
        let old = table
            .as_table_mut()
            .expect("a table")
            .insert(key.to_owned(), ours);
        assert_eq!(old, theirs, "Python's {path}.{key}");
    }
    assert_eq!(repository_config(), python);
}

#[test]
fn walk_up_from_a_crate_finds_the_repository_config() {
    let found = find_config_file_with(None, Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .expect("a gomoku.toml above the crate");
    assert_eq!(found, repository_root().join("gomoku.toml"));
}

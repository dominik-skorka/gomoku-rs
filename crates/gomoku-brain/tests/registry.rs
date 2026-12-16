//! Brain resolution from names and `[brains.<alias>]` tables.

mod common;

use gomoku_brain::{BrainError, BrainSpec, SearchSettings, resolve_brain, resolve_spec};
use gomoku_core::settings::Settings;
use toml::Table;

fn table(text: &str) -> Table {
    text.parse().expect("valid TOML")
}

fn err(name: &str, brains: &Table) -> BrainError {
    match resolve_brain(name, brains, None) {
        Ok(brain) => panic!("{name} resolved to {}", brain.name()),
        Err(e) => e,
    }
}

#[test]
fn built_in_types_resolve_with_defaults() {
    let empty = Table::new();
    for name in ["alphabeta_basic", "minimax", "negamax", "random"] {
        assert_eq!(resolve_brain(name, &empty, None).expect(name).name(), name);
    }
}

#[test]
fn aliases_resolve_to_their_type() {
    let brains = table(
        "[quick]\ntype = \"minimax\"\ndepth = \"2\"\nevaluator = \"pattern_open3\"\nmove_generator = \"radius\"\n\
         [rnd]\ntype = \"random\"\n",
    );
    assert_eq!(
        resolve_brain("quick", &brains, None).unwrap().name(),
        "minimax"
    );
    assert_eq!(
        resolve_brain("rnd", &brains, Some(3)).unwrap().name(),
        "random"
    );
}

#[test]
fn python_repository_aliases() {
    let settings = Settings::from_file(&common::fixture_dir().join("settings/gomoku.toml"))
        .expect("Python gomoku.toml loads");
    for alias in ["minimax", "negamax"] {
        assert_eq!(
            resolve_brain(alias, &settings.brains, None).unwrap().name(),
            alias
        );
    }
    for alias in ["alphabeta", "alphabeta_depth_6", "threat", "mcts"] {
        assert!(
            matches!(err(alias, &settings.brains), BrainError::NotYetAvailable(_)),
            "{alias}"
        );
    }
}

#[test]
fn alias_values_are_applied() {
    let brains = table(
        "[quick]\ntype = \"negamax\"\ndepth = \"2\"\nevaluator = \"pattern_open3\"\n[rnd]\ntype = \"random\"\n",
    );
    let expected = SearchSettings::new(
        2,
        gomoku_brain::EvaluatorName::PatternOpen3,
        gomoku_brain::MoveGeneratorName::Radius,
    )
    .unwrap();
    assert_eq!(
        resolve_spec("quick", &brains),
        Ok(BrainSpec::Negamax(expected))
    );
    assert_eq!(resolve_spec("rnd", &brains), Ok(BrainSpec::Random));
}

#[test]
fn alphabeta_basic_takes_the_negamax_settings() {
    let brains = table(
        "[pruned]\ntype = \"alphabeta_basic\"\ndepth = 4\nevaluator = \"pattern_open3\"\nmove_generator = \"radius\"\n",
    );
    let expected = SearchSettings::new(
        4,
        gomoku_brain::EvaluatorName::PatternOpen3,
        gomoku_brain::MoveGeneratorName::Radius,
    )
    .unwrap();
    let spec = resolve_spec("pruned", &brains).unwrap();
    assert_eq!(spec, BrainSpec::AlphaBetaBasic(expected));
    assert_eq!(spec.brain_type(), "alphabeta_basic");
    assert_eq!(spec.build(None).name(), "alphabeta_basic");
    assert_eq!(
        resolve_spec("alphabeta_basic", &Table::new()),
        Ok(BrainSpec::AlphaBetaBasic(SearchSettings::default()))
    );
    for (text, message) in [
        (
            "[b]\ntype = \"alphabeta_basic\"\ndepth = 0\n",
            "brains.b.depth: must be 1-10",
        ),
        (
            "[b]\ntype = \"alphabeta_basic\"\ntime_limit_s = 0.4\n",
            "brains.b.time_limit_s: unknown setting",
        ),
    ] {
        assert_eq!(err("b", &table(text)).to_string(), message, "{text}");
    }
}

#[test]
fn invalid_settings_are_errors() {
    let cases = [
        (
            "[b]\ntype = \"negamax\"\ndepht = 3\n",
            "brains.b.depht: unknown setting",
        ),
        (
            "[b]\ntype = \"negamax\"\ndepth = 0\n",
            "brains.b.depth: must be 1-10",
        ),
        (
            "[b]\ntype = \"negamax\"\ndepth = 11\n",
            "brains.b.depth: must be 1-10",
        ),
        (
            "[b]\ntype = \"negamax\"\ndepth = false\n",
            "brains.b.depth: must be 1-10",
        ),
        (
            "[b]\ntype = \"minimax\"\nevaluator = 1\n",
            "brains.b.evaluator: expected a string",
        ),
        (
            "[b]\ntype = \"random\"\ndepth = 2\n",
            "brains.b.depth: unknown setting",
        ),
    ];
    for (text, message) in cases {
        assert_eq!(err("b", &table(text)).to_string(), message, "{text}");
    }
    assert!(matches!(
        err(
            "b",
            &table("[b]\ntype = \"minimax\"\nevaluator = \"patern\"\n")
        ),
        BrainError::UnknownEvaluator { .. }
    ));
    assert!(matches!(
        err(
            "b",
            &table("[b]\ntype = \"minimax\"\nmove_generator = \"all\"\n")
        ),
        BrainError::UnknownMoveGenerator { .. }
    ));
}

#[test]
fn malformed_aliases_and_unknown_names() {
    assert_eq!(
        err("b", &table("b = 3\n")),
        BrainError::InvalidAlias("b".into())
    );
    assert_eq!(
        err("b", &table("[b]\ndepth = 3\n")),
        BrainError::InvalidAlias("b".into())
    );
    assert!(matches!(
        err("b", &table("[b]\ntype = \"greedy\"\n")),
        BrainError::UnknownType { .. }
    ));
    assert_eq!(
        err("nobody", &table("[b]\ntype = \"random\"\n")).to_string(),
        "unknown brain \"nobody\"; available: alphabeta, alphabeta_basic, b, mcts, minimax, negamax, random, threat"
    );
    assert_eq!(
        err("threat", &Table::new()),
        BrainError::NotYetAvailable("threat".into())
    );
}

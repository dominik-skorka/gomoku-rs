//! Brain resolution from names and `[brains.<alias>]` tables.

mod common;

use gomoku_brain::{
    BrainError, BrainSpec, NOT_PORTED, SearchSettings, resolve_brain, resolve_spec,
};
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
    for name in [
        "alphabeta",
        "alphabeta_basic",
        "minimax",
        "negamax",
        "random",
        "threat",
    ] {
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
    for alias in ["minimax", "negamax", "threat"] {
        assert_eq!(
            resolve_brain(alias, &settings.brains, None).unwrap().name(),
            alias
        );
    }
    // Their VCF and PNS features are ported (#33).
    for alias in ["alphabeta", "alphabeta_depth_6"] {
        assert_eq!(
            resolve_brain(alias, &settings.brains, None).unwrap().name(),
            "alphabeta"
        );
    }
    assert!(matches!(
        err("mcts", &settings.brains),
        BrainError::NotYetAvailable(_)
    ));
}

#[test]
fn alphabeta_aliases_are_validated() {
    let brains = table(
        "[ab]\ntype = \"alphabeta\"\ndepth = \"6\"\nlmr = \"yes\"\nnull_move_pruning = 1\n\
         vcf_breaker_time_s = \"0.5\"\ndefence_policy = \"fixed\"\nprobe_threads = 64\n\
         evaluator = \"pattern_open3\"\nopening_book = \"\"\ntime_limit_s = \"0.4\"\n\
         vcf_depth = 20\nqs_vcf_depth = 6\nselective_pns_nodes = 5\n",
    );
    let Ok(BrainSpec::AlphaBeta(s)) = resolve_spec("ab", &brains) else {
        panic!("alphabeta alias");
    };
    assert_eq!(
        (s.depth, s.lmr.enabled, s.null_move.enabled),
        (6, true, true)
    );
    assert_eq!(
        (s.breaker_probes.time_s, s.breaker_probes.threads),
        (0.5, 64)
    );
    assert_eq!(
        (s.vcf_depth, s.qs_vcf_depth, s.selective_pns_nodes),
        (20, 6, 5),
        "the VCF and PNS features are ported (#33)"
    );
    assert_eq!(s.time_limit_s, 0.4, "the time limit is ported (#20)");
    assert_eq!(s.defence_policy, gomoku_brain::DefencePolicy::Fixed);
    assert_eq!(s.evaluator, gomoku_brain::EvaluatorName::PatternOpen3);
    assert_eq!(
        resolve_brain("ab", &brains, None).unwrap().name(),
        "alphabeta"
    );
    for (setting, message) in [
        (
            "probe_threads = 0",
            "probe_threads: must be 1-64".to_owned(),
        ),
        (
            "probe_threads = 65",
            "probe_threads: must be 1-64".to_owned(),
        ),
        (
            "opening_book = \"book.json\"",
            format!("opening_book: {NOT_PORTED}"),
        ),
        ("vcf_depth = 41", "vcf_depth: must be 0-40".to_owned()),
        (
            "time_limit_s = 601",
            "time_limit_s: must be 0-600".to_owned(),
        ),
        (
            "time_limit_s = \"nan\"",
            "time_limit_s: must be 0-600".to_owned(),
        ),
        (
            "vcf_breaker_time_s = 0.05",
            "vcf_breaker_time_s: must be 0.1-60".to_owned(),
        ),
        (
            "defence_policy = \"Baseline\"",
            "defence_policy: expected 'baseline', 'adaptive', 'constrained' or 'fixed'".to_owned(),
        ),
        ("lmr = \"maybe\"", "lmr: expected a boolean".to_owned()),
        (
            "max_candidates = 61",
            "max_candidates: must be 5-60".to_owned(),
        ),
        (
            "futility_margin = 199",
            "futility_margin: must be 200-5000".to_owned(),
        ),
        ("deph = 3", "deph: unknown setting".to_owned()),
    ] {
        let text = format!("[b]\ntype = \"alphabeta\"\n{setting}\n");
        assert_eq!(
            err("b", &table(&text)).to_string(),
            format!("brains.b.{message}"),
            "{setting}"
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
        Ok(BrainSpec::Negamax(expected.into()))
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
        "unknown brain \"nobody\"; available: alphabeta, alphabeta_basic, b, mcts, minimax, negamax, random, threat, tictactoe"
    );
    assert_eq!(
        err("mcts", &Table::new()),
        BrainError::NotYetAvailable("mcts".into())
    );
}

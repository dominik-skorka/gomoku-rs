//! Time of `alphabeta` decisions that reach the main search, on seeded
//! middle-game positions: with the `alphabeta` alias of the repository's
//! `gomoku.toml`, the same with Python's shallower `depth` and deeper
//! `qs_vcf_depth` (the alias before #82), and the built-in defaults. CI
//! counts the instructions of a short run (`tools/speed/`, #103). Run with
//! `cargo run --release -p gomoku-brain --example alphabeta_bench`.
//! Optional arguments: the number of positions (default 40) and one of
//! `alias`, `depth4` and `defaults` to run only that, e.g. `-- 10 alias`
//! for a quick profile.
//!
//! The alias runs without its time limit and its proof-number search at the
//! root, so that the clock decides nothing and the time goes to the main
//! search. Positions where a side has a win by fours are left out: the root
//! answers them. The printed checksum folds in every move and node count,
//! so two revisions with equal checksums searched the same trees.

use std::time::Instant;

use gomoku_brain::rng::SplitMix64;
use gomoku_brain::search_budget::SearchBudget;
use gomoku_brain::threat_search::ThreatSearch;
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_brain::{AlphaBetaBrain, AlphaBetaSettings, BrainSpec, SearchState, resolve_spec};
use gomoku_core::settings::Settings;
use gomoku_core::{Board, Move, Stone, check_winner};

const SIZE: usize = 15;
const POSITIONS: usize = 40;
const SEED: u64 = 0x616C_7068_6162;

/// A random playout of 8 to 24 plies inside the central 9x9 square, or
/// `None` when a side has five or a win by fours.
fn playout(rng: &mut SplitMix64) -> Option<(Board, Stone)> {
    let plies = 8 + rng.below(17);
    let mut board = Board::new(SIZE).expect("a valid size");
    let mut stone = Stone::Black;
    for _ in 0..plies {
        let free: Vec<Move> = board
            .valid_moves()
            .into_iter()
            .filter(|mv| (3..12).contains(&mv.row) && (3..12).contains(&mv.col))
            .collect();
        let mv = free[rng.below(free.len())];
        board = board.place_stone(mv, stone).expect("a free cell");
        if check_winner(&board, mv, 5).is_some() {
            return None;
        }
        stone = stone.opponent().expect("a side to move");
    }
    for side in [Stone::Black, Stone::White] {
        let mut state = SearchState::from_board(&board, side);
        let vcf = ThreatSearch::new(SearchBudget::UNLIMITED)
            .vcf(&mut state, side, 20, &ThreatSpace::default())
            .expect("no time limit");
        if vcf.is_some() {
            return None;
        }
    }
    Some((board, stone))
}

/// The alias `alphabeta` of the repository's `gomoku.toml`, main search
/// only.
fn alias() -> AlphaBetaSettings {
    let config = Settings::from_toml_str(include_str!("../../../gomoku.toml"))
        .expect("the repository gomoku.toml loads");
    match resolve_spec("alphabeta", &config.brains) {
        Ok(BrainSpec::AlphaBeta(settings)) => AlphaBetaSettings {
            time_limit_s: 0.0,
            selective_pns_nodes: 0,
            ..settings
        },
        other => panic!("not an alphabeta alias: {other:?}"),
    }
}

/// FNV-1a step over one result.
fn fold(checksum: &mut u64, value: u64) {
    *checksum ^= value;
    *checksum = checksum.wrapping_mul(0x0000_0100_0000_01B3);
}

fn main() {
    let count = std::env::args()
        .nth(1)
        .map_or(POSITIONS, |text| text.parse().expect("a whole number"));
    let only = std::env::args().nth(2);
    let mut rng = SplitMix64::new(SEED);
    let positions: Vec<(Board, Stone)> = std::iter::repeat_with(|| playout(&mut rng))
        .flatten()
        .take(count)
        .collect();
    let plans = [
        ("alias", alias()),
        (
            "depth4",
            AlphaBetaSettings {
                depth: 4,
                qs_vcf_depth: 12,
                ..alias()
            },
        ),
        ("defaults", AlphaBetaSettings::default()),
    ];
    assert!(
        only.iter()
            .all(|name| plans.iter().any(|(plan, _)| plan == name)),
        "the plans are alias, depth4 and defaults"
    );
    for (name, settings) in plans {
        if only.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        let brain = AlphaBetaBrain::new(settings);
        let mut checksum = 0xCBF2_9CE4_8422_2325;
        let mut nodes = 0;
        let start = Instant::now();
        for (board, stone) in &positions {
            let found = brain.search(board, *stone).expect("a free cell");
            nodes += found.nodes;
            fold(&mut checksum, found.nodes);
            fold(
                &mut checksum,
                u64::from(found.best_move.row) * 32 + u64::from(found.best_move.col),
            );
        }
        let elapsed = start.elapsed().as_secs_f64();
        println!(
            "{name}: {count} positions in {elapsed:.3} s, {nodes} nodes, checksum {checksum:016x}"
        );
    }
}

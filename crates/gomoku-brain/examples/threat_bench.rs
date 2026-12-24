//! Time of the threat searches (VCF depth 20, VCT depth 12, PNS at 10,000
//! nodes) on about 200 deterministic middle-game positions, for both
//! sides. CI counts the instructions of a short run (`tools/speed/`, #103).
//! Run with `cargo run --release -p gomoku-brain --example threat_bench`.
//! Optional arguments: the number of positions (default 200) and of timed
//! runs (default 3, best taken), e.g. `-- 20 1` for a quick profile.
//!
//! The positions come from seeded random playouts near the centre of a
//! 15x15 board, so every run (and every revision) searches the same
//! positions. The printed checksum folds in every result, so two runs with
//! equal checksums found the same moves.

use std::time::Instant;

use gomoku_brain::SearchState;
use gomoku_brain::pns::{PnsLimits, pns_threat_status};
use gomoku_brain::rng::SplitMix64;
use gomoku_brain::search_budget::{SearchBudget, monotonic_clock};
use gomoku_brain::threat_search::ThreatSearch;
use gomoku_brain::threat_space::ThreatSpace;
use gomoku_core::{Board, Move, Stone, check_winner};

const SIZE: usize = 15;
const POSITIONS: usize = 200;
const SEED: u64 = 0x7472_6561_7462;
const RUNS: usize = 3;

/// A random playout of 8 to 30 plies inside the central 9x9 square, or
/// `None` when a side made five on the way.
fn playout(rng: &mut SplitMix64) -> Option<(Board, Stone)> {
    let plies = 8 + rng.below(23);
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
    Some((board, stone))
}

fn positions(count: usize) -> Vec<(Board, Stone)> {
    let mut rng = SplitMix64::new(SEED);
    let mut positions = Vec::with_capacity(count);
    while positions.len() < count {
        if let Some(position) = playout(&mut rng) {
            positions.push(position);
        }
    }
    positions
}

/// FNV-1a step over one result.
fn fold(checksum: &mut u64, value: u64) {
    *checksum ^= value;
    *checksum = checksum.wrapping_mul(0x0000_0100_0000_01B3);
}

fn code(mv: Option<Move>) -> u64 {
    mv.map_or(0, |mv| 1 + u64::from(mv.row) * 32 + u64::from(mv.col))
}

/// One pass over every position; returns the checksum and the counts of
/// found VCFs, VCTs and proved PNS searches.
fn run(positions: &[(Board, Stone)]) -> (u64, [usize; 3]) {
    let clock = monotonic_clock();
    let space = ThreatSpace::default();
    let limits = PnsLimits {
        max_nodes: 10_000,
        max_time_s: 600.0,
        ..PnsLimits::default()
    };
    let mut checksum = 0xCBF2_9CE4_8422_2325;
    let mut found = [0; 3];
    for (board, to_move) in positions {
        let mut state = SearchState::from_board(board, *to_move);
        for stone in [Stone::Black, Stone::White] {
            let mut search = ThreatSearch::new(SearchBudget::UNLIMITED);
            let vcf = search
                .vcf(&mut state, stone, 20, &space)
                .expect("no time limit");
            let vct = search
                .vct(&mut state, stone, 12, &space)
                .expect("no time limit");
            let pns = pns_threat_status(
                &mut state,
                stone,
                &limits,
                &space,
                SearchBudget::start(0.0, &clock),
            );
            fold(&mut checksum, code(vcf));
            fold(&mut checksum, code(vct));
            fold(&mut checksum, code(pns.proved_move()));
            found[0] += usize::from(vcf.is_some());
            found[1] += usize::from(vct.is_some());
            found[2] += usize::from(pns.proved_move().is_some());
        }
    }
    (checksum, found)
}

/// The `index`-th command-line argument as a number, or `default`.
fn argument(index: usize, default: usize) -> usize {
    std::env::args()
        .nth(index)
        .map_or(default, |text| text.parse().expect("a whole number"))
}

fn main() {
    let positions = positions(argument(1, POSITIONS));
    let runs = argument(2, RUNS).max(1);
    let mut best = f64::INFINITY;
    let mut result = None;
    for _ in 0..runs {
        let start = Instant::now();
        let pass = run(&positions);
        best = best.min(start.elapsed().as_secs_f64());
        if let Some(previous) = result {
            assert_eq!(previous, pass, "runs disagree");
        }
        result = Some(pass);
    }
    let (checksum, [vcf, vct, pns]) = result.expect("at least one run");
    println!(
        "{} positions x 2 sides: VCF found {vcf}, VCT found {vct}, PNS proved {pns}",
        positions.len()
    );
    println!("checksum {checksum:016x}");
    println!("best of {runs}: {best:.3} s");
}

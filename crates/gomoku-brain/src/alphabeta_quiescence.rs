//! Quiescence search of the `alphabeta` brain.
//!
//! Port of `gomoku_brain/alphabeta_quiescence.py` at Python `57bead3`,
//! with its VCF probe at the leaves (`qs_vcf_depth > 0`; off by default).
//!
//! At the leaves of the main search, [`quiesce`] goes on along forcing
//! lines only: immediate wins, mandatory blocks, and moves that make or
//! block a four, so a leaf is never scored in the middle of a tactical
//! sequence. Scores are `i64` where Python uses `float`; every Python value
//! here is an integer (the win score, the clamped evaluation, 0).

use std::mem;

use gomoku_core::{BoardView, Move, SearchBoard, Stone};

use crate::alphabeta_ordering::{check_win, split_threats};
use crate::candidates;
use crate::search_budget::{SearchBudget, SearchTimeout};
use crate::search_state::SearchState;
use crate::strategies::Evaluator;
use crate::threat_search::{ThreatCache, ThreatSearch};
use crate::threat_space::ThreatSpace;
use crate::zobrist::ZobristMap;

/// Score of a won position for the side to move (Python's `_WIN`).
pub const WIN: i64 = 100_000;

/// Plies of forcing moves the main search gives quiescence at a leaf
/// (Python's `AlphaBetaBrain._MAX_QS_DEPTH`).
pub const MAX_QS_DEPTH: i32 = 4;

/// Mandatory blocks one quiescence line may play, even below depth 0
/// (Python's `_MAX_QS_FORCED_PLIES`).
pub const MAX_QS_FORCED_PLIES: u32 = 8;

/// A window bound standing for Python's `float("inf")`; its negation is
/// `-INFINITY` without overflow.
pub const INFINITY: i64 = i64::MAX;

/// Static evaluations by Zobrist hash, from the side to move's view (the
/// hash encodes it), shared by quiescence and the main search.
pub type EvalCache = ZobristMap<i64>;

/// Entries above which the quiescence VCF cache is cleared before a probe
/// (Python's `_VCF_CACHE_MAX`).
pub const VCF_CACHE_MAX: usize = 500_000;

/// What one search's quiescence calls share (Python's `QuiesceCtx`).
#[derive(Debug)]
pub struct QuiesceCtx<'e, E: Evaluator + ?Sized> {
    /// The brain's static evaluation, for the stand-pat score.
    pub evaluator: &'e E,
    /// Memoised stand-pat scores.
    pub eval_cache: EvalCache,
    /// Calls of [`quiesce`] so far (Python's `nodes`), for diagnostics;
    /// not part of parity.
    pub nodes: u64,
    /// The move's time budget, checked at every call.
    pub budget: SearchBudget<'e>,
    /// Plies of the VCF probe at a leaf where the side to move has a four
    /// threat; 0 (the default) turns the probe off.
    pub qs_vcf_depth: u32,
    /// VCF results shared by every probe of one search, cleared when it
    /// holds more than [`VCF_CACHE_MAX`] entries.
    pub vcf_cache: ThreatCache,
}

impl<'e, E: Evaluator + ?Sized> QuiesceCtx<'e, E> {
    /// A context with an empty cache, no nodes counted and no time limit.
    #[must_use]
    pub fn new(evaluator: &'e E) -> Self {
        Self::with_budget(evaluator, SearchBudget::UNLIMITED)
    }

    /// A context with an empty cache, no nodes counted and `budget`.
    #[must_use]
    pub fn with_budget(evaluator: &'e E, budget: SearchBudget<'e>) -> Self {
        Self {
            evaluator,
            eval_cache: EvalCache::default(),
            nodes: 0,
            budget,
            qs_vcf_depth: 0,
            vcf_cache: ThreatCache::new(),
        }
    }
}

/// The cells within distance 2 of a stone that make or block an unbroken
/// four (Python's `get_threat_moves`, JIT `get_threat_moves_grid`), in
/// row-major order; none on an empty board.
#[must_use]
pub fn get_threat_moves(board: &(impl BoardView + ?Sized), stone: Stone) -> Vec<Move> {
    if board.stone_count() == 0 {
        return Vec::new();
    }
    split_threats(board, &candidates::radius(board, 2), stone, false).0
}

/// Static evaluation for `stone` to move, memoised by Zobrist hash.
fn stand_pat<E: Evaluator + ?Sized>(
    state: &SearchState,
    stone: Stone,
    ctx: &mut QuiesceCtx<'_, E>,
) -> i64 {
    let evaluator = ctx.evaluator;
    *ctx.eval_cache
        .entry(state.zobrist())
        .or_insert_with(|| evaluator.evaluate(state, stone))
}

/// Places `stone` on an empty cell found by the search itself.
fn play(state: &mut SearchState, mv: Move, stone: Stone) {
    state
        .make(mv, stone)
        .expect("quiescence only plays empty cells with a player's stone");
}

/// Takes back the move [`play`] made.
fn take_back(state: &mut SearchState) {
    let undone = state.unmake();
    debug_assert!(undone.is_some(), "every take-back follows a play");
}

/// Quiescence search: the score of `state` for `stone` to move, searching
/// forcing moves only (Python's `quiesce`).
///
/// At every depth, including below 0: a winning cell for `stone` scores
/// [`WIN`]; otherwise an opponent winning cell must be blocked: a second
/// one after the block is a loss (`-WIN`), with no forced plies left the
/// block is scored statically, else the search goes on after the block
/// with one forced ply less. A full board is a draw (0). Then the static
/// evaluation stands pat as a lower bound (cut off at `beta`); at
/// `qs_depth <= 0` it is the score. Otherwise each four-threat move of
/// either side ([`get_threat_moves`]) is searched in turn, a move making
/// five scoring [`WIN`] at once, with Python's fail-hard window: a score
/// `>= beta` is returned as is, and the end result is the raised `alpha`.
///
/// Use [`INFINITY`] for an open window bound; bounds below `-INFINITY`
/// are read as `-INFINITY`, so negating them cannot overflow. `state` is
/// restored before
/// every return, a timeout included; `ctx` counts the call and caches
/// evaluations. A `stone` that is not a player scores 0.
///
/// # Errors
///
/// [`SearchTimeout`] once `ctx.budget` has expired: each call checks it
/// first, before counting itself, like Python.
///
/// # Panics
///
/// Only on a broken internal invariant: the search plays cells it found
/// empty.
pub fn quiesce<E: Evaluator + ?Sized>(
    state: &mut SearchState,
    alpha: i64,
    beta: i64,
    stone: Stone,
    ctx: &mut QuiesceCtx<'_, E>,
    qs_depth: i32,
    forced_left: u32,
) -> Result<i64, SearchTimeout> {
    ctx.budget.checkpoint()?;
    ctx.nodes += 1;
    let (mut alpha, beta) = (alpha.max(-INFINITY), beta.max(-INFINITY));
    let child_depth = qs_depth.saturating_sub(1);
    let Some(opponent) = stone.opponent() else {
        return Ok(0);
    };

    // Mandatory defence: own win first, then the opponent's.
    if state.winning_move(stone).is_some() {
        return Ok(WIN);
    }
    if let Some(threat) = state.winning_move(opponent) {
        play(state, threat, stone);
        let score = if state.winning_move(opponent).is_some() {
            Ok(-WIN) // a second winning cell: no single block stops both
        } else if forced_left == 0 {
            Ok(-stand_pat(state, opponent, ctx))
        } else {
            quiesce(
                state,
                -beta,
                -alpha,
                opponent,
                ctx,
                child_depth,
                forced_left - 1,
            )
            .map(|child| -child)
        };
        take_back(state);
        return score;
    }
    if state.is_full() {
        return Ok(0);
    }

    // A multi-move forced win the one-ply loop below would miss. The
    // opponent has no winning cell here, so our VCF may start; it needs a
    // four threat, so the cheap scan goes first.
    if ctx.qs_vcf_depth > 0 && state.has_any_four_threat(stone, true) {
        if ctx.vcf_cache.len() > VCF_CACHE_MAX {
            ctx.vcf_cache.clear();
        }
        let mut search = ThreatSearch::new(ctx.budget);
        search.vcf_cache = mem::take(&mut ctx.vcf_cache);
        let found = search.vcf(state, stone, ctx.qs_vcf_depth, &ThreatSpace::default());
        ctx.vcf_cache = search.vcf_cache;
        if found?.is_some() {
            return Ok(WIN);
        }
    }

    // Standing pat: legal here, as no defence is mandatory.
    let stand = stand_pat(state, stone, ctx);
    if stand >= beta {
        return Ok(stand);
    }
    alpha = alpha.max(stand);
    if qs_depth <= 0 {
        return Ok(stand);
    }

    // Only forcing moves.
    let threats = get_threat_moves(state, stone);
    if threats.is_empty() {
        return Ok(stand);
    }
    for mv in threats {
        play(state, mv, stone);
        if check_win(state, mv) {
            take_back(state);
            return Ok(WIN);
        }
        let child = quiesce(
            state,
            -beta,
            -alpha,
            opponent,
            ctx,
            child_depth,
            forced_left,
        );
        take_back(state);
        let score = -child?;
        if score >= beta {
            return Ok(score);
        }
        alpha = alpha.max(score);
    }
    Ok(alpha)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gomoku_core::Board;

    use super::*;
    use crate::rng::SplitMix64;
    use crate::strategies::PatternEvaluator;

    /// `value` for Black, `-2 * value` for White, whatever the position:
    /// not symmetric, so a score taken from the wrong side shows.
    struct Fixed(i64);

    impl Evaluator for Fixed {
        fn evaluate(&self, _board: &dyn BoardView, stone: Stone) -> i64 {
            if stone == Stone::Black {
                self.0
            } else {
                -2 * self.0
            }
        }
    }

    /// A 15x15 state from `(row, col, stone)` with `to_move` to move.
    fn state(stones: &[(u8, u8, Stone)], to_move: Stone) -> SearchState {
        let board = stones
            .iter()
            .fold(Board::new(15).expect("valid size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("empty cell")
            });
        SearchState::from_board(&board, to_move)
    }

    fn row(r: u8, cols: &[u8], stone: Stone) -> Vec<(u8, u8, Stone)> {
        cols.iter().map(|&c| (r, c, stone)).collect()
    }

    /// `quiesce` with an open window, checking that `state` is restored.
    fn run(
        state: &mut SearchState,
        stone: Stone,
        qs_depth: i32,
        forced_left: u32,
        value: i64,
    ) -> (i64, u64) {
        let before = (state.cells().to_vec(), state.ply(), state.zobrist());
        let evaluator = Fixed(value);
        let mut ctx = QuiesceCtx::new(&evaluator);
        let score = quiesce(
            state,
            -INFINITY,
            INFINITY,
            stone,
            &mut ctx,
            qs_depth,
            forced_left,
        )
        .expect("no time limit");
        assert_eq!(
            (state.cells().to_vec(), state.ply(), state.zobrist()),
            before,
            "state restored"
        );
        (score, ctx.nodes)
    }

    #[test]
    fn own_win_comes_before_blocking() {
        let mut stones = row(7, &[3, 4, 5, 6], Stone::Black);
        stones.extend(row(9, &[3, 4, 5, 6], Stone::White));
        let mut s = state(&stones, Stone::Black);
        assert_eq!(
            run(&mut s, Stone::Black, MAX_QS_DEPTH, MAX_QS_FORCED_PLIES, 7),
            (WIN, 1)
        );
    }

    #[test]
    fn two_opponent_winning_cells_lose() {
        // White's open four wins at (9, 2) and (9, 7); Black blocks one.
        let mut stones = row(9, &[3, 4, 5, 6], Stone::White);
        stones.push((0, 0, Stone::Black));
        let mut s = state(&stones, Stone::Black);
        assert_eq!(
            run(&mut s, Stone::Black, MAX_QS_DEPTH, MAX_QS_FORCED_PLIES, 7),
            (-WIN, 1)
        );
    }

    #[test]
    fn a_single_block_is_searched_until_forced_plies_run_out() {
        // White's four is blocked at (9, 2): Black must play (9, 7).
        let mut stones = row(9, &[3, 4, 5, 6], Stone::White);
        stones.push((9, 2, Stone::Black));
        let mut s = state(&stones, Stone::Black);
        // No forced plies left: the block is scored statically, for White
        // to move (-14), negated.
        assert_eq!(run(&mut s, Stone::Black, MAX_QS_DEPTH, 0, 7), (14, 1));
        // One forced ply: the block is searched; White has no win and no
        // threat at depth 0, so it stands pat at -14.
        assert_eq!(run(&mut s, Stone::Black, 1, 1, 7), (14, 2));
    }

    #[test]
    fn full_board_without_five_is_a_draw() {
        let pattern = ["XXOOX", "OOXXO", "XXOOX", "OOXXO", "XXOOX"];
        let mut board = Board::new(5).expect("valid size");
        for (r, line) in (0u8..).zip(pattern) {
            for (c, ch) in (0u8..).zip(line.chars()) {
                let stone = if ch == 'X' {
                    Stone::Black
                } else {
                    Stone::White
                };
                board = board
                    .place_stone(Move::new(r, c), stone)
                    .expect("empty cell");
            }
        }
        let mut s = SearchState::from_board(&board, Stone::White);
        assert_eq!(
            run(&mut s, Stone::White, MAX_QS_DEPTH, MAX_QS_FORCED_PLIES, 7),
            (0, 1)
        );
    }

    #[test]
    fn stand_pat_cuts_off_at_beta_and_is_cached() {
        let mut s = state(&row(7, &[5, 6, 7], Stone::Black), Stone::Black);
        let evaluator = Fixed(50);
        let mut ctx = QuiesceCtx::new(&evaluator);
        assert_eq!(
            quiesce(
                &mut s,
                -INFINITY,
                40,
                Stone::Black,
                &mut ctx,
                MAX_QS_DEPTH,
                8
            ),
            Ok(50)
        );
        assert_eq!(ctx.nodes, 1);
        assert_eq!(ctx.eval_cache.get(&s.zobrist()), Some(&50));
    }

    #[test]
    fn depth_zero_returns_stand_pat_without_searching_threats() {
        // Black's open three has four-making moves, but at depth 0 the
        // stand-pat score is final.
        let mut s = state(&row(7, &[5, 6, 7], Stone::Black), Stone::Black);
        assert_eq!(run(&mut s, Stone::Black, 0, MAX_QS_FORCED_PLIES, 7), (7, 1));
    }

    #[test]
    fn an_open_four_found_by_the_threat_search_wins() {
        // Black's open three in cols 5-7: at depth 1 the first threat move,
        // (7, 4), makes an open four. White then faces two winning cells,
        // (7, 3) and (7, 8): a loss for White, a win for Black. The search
        // goes on through the other threat moves without beating it.
        let mut s = state(&row(7, &[5, 6, 7], Stone::Black), Stone::Black);
        let (score, nodes) = run(&mut s, Stone::Black, 1, MAX_QS_FORCED_PLIES, 7);
        assert_eq!(score, WIN);
        assert!(nodes > 1, "threat moves were searched ({nodes})");
        // At depth 0 the same position only stands pat.
        assert_eq!(run(&mut s, Stone::Black, 0, MAX_QS_FORCED_PLIES, 7), (7, 1));
    }

    #[test]
    fn threat_moves_are_fours_for_either_side_in_row_major_order() {
        let mut stones = row(7, &[5, 6, 7], Stone::Black);
        stones.extend(row(3, &[2, 3, 4], Stone::White));
        let s = state(&stones, Stone::Black);
        assert_eq!(
            get_threat_moves(&s, Stone::Black),
            [
                Move::new(3, 1),
                Move::new(3, 5),
                Move::new(7, 4),
                Move::new(7, 8)
            ]
        );
        assert_eq!(
            get_threat_moves(&state(&[], Stone::Black), Stone::Black),
            []
        );
    }

    #[test]
    fn extreme_bounds_and_depths_do_not_overflow() {
        // The block branch negates the window and lowers the depth.
        let mut stones = row(9, &[3, 4, 5, 6], Stone::White);
        stones.push((9, 2, Stone::Black));
        let mut s = state(&stones, Stone::Black);
        let evaluator = Fixed(7);
        let mut ctx = QuiesceCtx::new(&evaluator);
        assert_eq!(
            quiesce(
                &mut s,
                i64::MIN,
                i64::MAX,
                Stone::Black,
                &mut ctx,
                i32::MIN,
                1
            ),
            Ok(14)
        );
        assert_eq!(
            quiesce(&mut s, i64::MIN, i64::MIN, Stone::Black, &mut ctx, 4, 1),
            Ok(14)
        );
    }

    #[test]
    fn a_timeout_anywhere_restores_the_state_and_counts_python_s_nodes() {
        // The open-three search of `an_open_four_found_by_the_threat_search_wins`
        // visits several nodes; cut it after each clock read in turn.
        let start = state(&row(7, &[5, 6, 7], Stone::Black), Stone::Black);
        let before = (start.cells().to_vec(), start.ply(), start.zobrist());
        let evaluator = Fixed(7);
        let mut full = None;
        for limit in 1_u32..200 {
            let reads = std::cell::Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get())
            };
            let budget = SearchBudget::start(f64::from(limit), &clock);
            let mut ctx = QuiesceCtx::with_budget(&evaluator, budget);
            let mut s = start.clone();
            let result = quiesce(&mut s, -INFINITY, INFINITY, Stone::Black, &mut ctx, 1, 8);
            assert_eq!((s.cells().to_vec(), s.ply(), s.zobrist()), before);
            // Each call reads once, before counting itself; read 1 started
            // the budget, so `limit` reads end it.
            match result {
                Err(SearchTimeout) => assert_eq!(ctx.nodes, u64::from(limit) - 1),
                Ok(score) => {
                    full = Some((score, ctx.nodes, limit));
                    break;
                }
            }
        }
        let (score, nodes, limit) = full.expect("the search ends within 200 reads");
        assert_eq!(score, WIN);
        assert_eq!(u64::from(limit), nodes + 1, "the first limit that suffices");
    }

    #[test]
    fn empty_stone_scores_zero() {
        let mut s = state(&[], Stone::Black);
        assert_eq!(run(&mut s, Stone::Empty, MAX_QS_DEPTH, 8, 7), (0, 1));
    }

    /// Score, calls, clock reads and evaluations of a quiescence search
    /// with a deadline after `limit` reads; the state is restored.
    fn searched(start: &SearchState, stone: Stone, limit: u32) -> (String, u32) {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let evaluator = PatternEvaluator::default();
        let mut ctx =
            QuiesceCtx::with_budget(&evaluator, SearchBudget::start(f64::from(limit), &clock));
        ctx.qs_vcf_depth = 8;
        let mut state = start.clone();
        let score = quiesce(
            &mut state,
            -INFINITY,
            INFINITY,
            stone,
            &mut ctx,
            MAX_QS_DEPTH,
            MAX_QS_FORCED_PLIES,
        );
        assert_eq!(state, *start, "state restored");
        state.debug_check_map();
        let log = format!(
            "{score:?} {} {} {}",
            ctx.nodes,
            ctx.eval_cache.len(),
            ctx.vcf_cache.len()
        );
        (log, reads.get())
    }

    /// The same score, calls and clock reads with and without a threat map,
    /// whenever the time runs out.
    #[test]
    fn quiescence_with_a_map_equals_quiescence_that_scans() {
        let mut rng = SplitMix64::new(73);
        let mut timeouts = 0;
        for size in 5..=25 {
            for game in 0..6 {
                let plain = SearchState::random(size, game, &mut rng);
                let scanning = plain.scanning();
                let mut tracked = plain.clone();
                tracked.track_threats();
                for stone in [Stone::Black, Stone::White] {
                    let (full, reads) = searched(&scanning, stone, u32::MAX);
                    let step = usize::try_from(reads / 8 + 1).expect("fits");
                    for limit in (1..reads).step_by(step).chain([u32::MAX]) {
                        let expected = searched(&scanning, stone, limit);
                        timeouts += usize::from(expected.0 != full);
                        let context = format!("size {size}, game {game}, limit {limit}");
                        assert_eq!(searched(&plain, stone, limit), expected, "{context}");
                        assert_eq!(searched(&tracked, stone, limit), expected, "{context}");
                    }
                }
            }
        }
        assert!(timeouts > 300, "{timeouts}");
    }
}

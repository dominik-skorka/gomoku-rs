//! VCF and VCT: forced wins by continuous fours or threats.
//!
//! Port of `gomoku_brain/threat_search.py` at Python `57bead3` (JIT path):
//! `_vcf_state`, `_vct_state`, `_vct_defence_moves_state`,
//! `classify_vcf_breakers` and their transposition caches. The searches
//! run on a [`SearchState`] with make/unmake and leave it as they found it
//! on every return, a timeout included.
//!
//! A [`ThreatSearch`] holds what one decision shares across its searches:
//! the VCF and VCT caches and the time budget (decision 2026-12-17, #29,
//! option B). Python passes a scan context with candidates memoised per
//! ply into the scans; here the state answers for the threats, from the
//! board or from a map it keeps (ADR 0007, #73), with the same results (see
//! `docs/PARITY.md`).

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use gomoku_core::{BoardView, Move, SearchBoard, Stone};

use crate::alphabeta_ordering::check_win;
use crate::search_budget::{SearchBudget, SearchTimeout};
use crate::search_state::SearchState;
use crate::threat_detect::{FoursBefore, scan_cells};
use crate::threat_space::ThreatSpace;

/// What a search learnt about one position (Python's `_CacheEntry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheEntry {
    /// A winning attack was found within `depth` plies; else none exists
    /// within `depth` plies.
    pub proven: bool,
    /// The depth searched.
    pub depth: u32,
    /// The first move of the win, when `proven`.
    pub mv: Option<Move>,
}

/// A transposition cache of a threat search (Python's `_ThreatCache`),
/// keyed by (Zobrist hash with the side to move, attacker, threat space).
///
/// A proof is reused at the same or a greater depth, a disproof at the
/// same or a smaller depth. The space is part of the key, so one cache may
/// serve searches in several spaces.
pub type ThreatCache = HashMap<(u64, Stone, ThreatSpace), CacheEntry>;

/// The result of [`ThreatSearch::classify_vcf_breakers`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Breakers {
    /// Breakers after which the opponent cannot restore the VCF through the
    /// forced block of a four we made, in candidate order.
    pub durable: Vec<Move>,
    /// Every candidate after which the opponent has no VCF, in candidate
    /// order.
    pub all: Vec<Move>,
}

/// [`ThreatSearch::classify_vcf_breakers`] ran out of time (Python's
/// `BreakerTimeout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakerTimeout {
    /// The first durable breaker confirmed before the timeout, else the
    /// first breaker, else `None`.
    pub confirmed: Option<Move>,
}

impl fmt::Display for BreakerTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the breaker classification ran out of time")
    }
}

impl std::error::Error for BreakerTimeout {}

/// Plays `mv` for `stone`, runs `f` and takes the move back, whatever `f`
/// returns.
///
/// Callers pass only empty on-board cells and a player's stone: attacks and
/// replies come from scans of empty cells, and the public entry points skip
/// occupied or off-board candidates and return early for
/// [`Stone::Empty`]. So `make` cannot fail here; the `expect` states that
/// invariant (as in `alphabeta_quiescence`).
fn with_move<R>(
    state: &mut SearchState,
    mv: Move,
    stone: Stone,
    f: impl FnOnce(&mut SearchState) -> R,
) -> R {
    state
        .make(mv, stone)
        .expect("threat searches only play empty cells with a player's stone");
    let result = f(state);
    let undone = state.unmake();
    debug_assert_eq!(undone, Some((mv, stone)), "the move played is taken back");
    result
}

/// The entry that settles `key` at `depth`, if any: a proof at the same
/// or a smaller depth, or a disproof at the same or a greater depth. Its
/// `mv` is the result (`None` for a disproof).
fn cached<'c>(
    cache: &'c ThreatCache,
    key: &(u64, Stone, ThreatSpace),
    depth: u32,
) -> Option<&'c CacheEntry> {
    cache.get(key).filter(|entry| {
        if entry.proven {
            entry.depth <= depth
        } else {
            entry.depth >= depth
        }
    })
}

/// The threes of `stone` grouped by attack, strongest first (Python's
/// `_vct_three_replies`): each attack once, with the union of its
/// defence cells over its lines (none when `block_threes` is off).
fn three_replies(
    state: &SearchState,
    stone: Stone,
    space: &ThreatSpace,
) -> Vec<(Move, BTreeSet<Move>)> {
    let mut replies: Vec<(Move, BTreeSet<Move>)> = Vec::new();
    for (attack, defences) in state.three_threats(stone, space.split_threes) {
        let index = if let Some(index) = replies.iter().position(|(m, _)| *m == attack) {
            index
        } else {
            replies.push((attack, BTreeSet::new()));
            replies.len() - 1
        };
        if space.block_threes {
            replies[index].1.extend(defences);
        }
    }
    replies
}

/// The searches of one decision: shared VCF and VCT caches and a time
/// budget.
///
/// A new `ThreatSearch` starts with empty caches; keep one for the
/// searches that should share what they learn (Python passes the same
/// cache dictionaries). The budget is checked at Python's places, so on a
/// counting clock a search stops on the same read as Python's.
///
/// # Examples
///
/// ```
/// use gomoku_brain::SearchState;
/// use gomoku_brain::search_budget::SearchBudget;
/// use gomoku_brain::threat_search::ThreatSearch;
/// use gomoku_brain::threat_space::ThreatSpace;
/// use gomoku_core::{Board, Move, Stone};
///
/// // Black has an open three on row 7: a four at (7, 4) or (7, 8) wins.
/// let board = (5..8).fold(Board::new(15).unwrap(), |b, col| {
///     b.place_stone(Move::new(7, col), Stone::Black).unwrap()
/// });
/// let mut state = SearchState::from_board(&board, Stone::Black);
/// let mut search = ThreatSearch::new(SearchBudget::UNLIMITED);
/// let space = ThreatSpace::default();
/// assert_eq!(search.vcf(&mut state, Stone::Black, 4, &space), Ok(Some(Move::new(7, 4))));
/// assert_eq!(search.vcf(&mut state, Stone::White, 4, &space), Ok(None));
/// ```
#[derive(Debug)]
pub struct ThreatSearch<'b> {
    /// VCF results, shared by every VCF in this search (also inside VCT and
    /// the breaker classification).
    pub vcf_cache: ThreatCache,
    /// VCT results.
    pub vct_cache: ThreatCache,
    budget: SearchBudget<'b>,
}

impl<'b> ThreatSearch<'b> {
    /// Empty caches and `budget`.
    #[must_use]
    pub fn new(budget: SearchBudget<'b>) -> Self {
        Self {
            vcf_cache: ThreatCache::new(),
            vct_cache: ThreatCache::new(),
            budget,
        }
    }

    /// The time budget of the searches.
    #[must_use]
    pub fn budget(&self) -> SearchBudget<'b> {
        self.budget
    }

    /// The first move of a VCF for `stone` within `depth` plies, or `None`
    /// (Python's `_vcf`).
    ///
    /// The attacker plays only fours (as `space` allows), in
    /// [`find_four_threats`](crate::threat_detect::find_four_threats)
    /// order, unblockable first; the defender must block, with its one cell.
    /// An attack fails when the defender can then make five; it wins when it
    /// makes five, cannot be blocked, or `space.block_fours` is off. Each
    /// attack and block costs 2 plies.
    /// A `depth` of 0 returns `None` without searching.
    ///
    /// # Errors
    ///
    /// [`SearchTimeout`] when the budget runs out; `state` is restored.
    pub fn vcf(
        &mut self,
        state: &mut SearchState,
        stone: Stone,
        depth: u32,
        space: &ThreatSpace,
    ) -> Result<Option<Move>, SearchTimeout> {
        if depth == 0 {
            return Ok(None);
        }
        let found = self.vcf_at(state, stone, depth, space);
        state.debug_check_map();
        found
    }

    /// Python's `_vcf_state`: checks the budget before anything else.
    fn vcf_at(
        &mut self,
        state: &mut SearchState,
        stone: Stone,
        depth: u32,
        space: &ThreatSpace,
    ) -> Result<Option<Move>, SearchTimeout> {
        self.budget.checkpoint()?;
        let Some(opp) = stone.opponent() else {
            return Ok(None);
        };
        if depth == 0 || !space.fours {
            return Ok(None);
        }
        let key = (state.zobrist(), stone, *space);
        if let Some(entry) = cached(&self.vcf_cache, &key, depth) {
            return Ok(entry.mv);
        }
        let fours = state.four_threats(stone, space.split_fours);
        if !fours.is_empty() {
            // The search goes on below this node; one that ends here needs
            // no map.
            state.track_threats();
        }
        for (attack, defence) in fours {
            self.budget.checkpoint()?;
            let won = with_move(state, attack, stone, |state| {
                if check_win(state, attack) {
                    return Ok(true);
                }
                if state.winning_move(opp).is_some() {
                    return Ok(false);
                }
                let Some(block) = defence.filter(|_| space.block_fours) else {
                    return Ok(true);
                };
                with_move(state, block, opp, |state| {
                    Ok(self
                        .vcf_at(state, stone, depth.saturating_sub(2), space)?
                        .is_some())
                })
            })?;
            if won {
                self.vcf_cache.insert(
                    key,
                    CacheEntry {
                        proven: true,
                        depth,
                        mv: Some(attack),
                    },
                );
                return Ok(Some(attack));
            }
        }
        self.budget.checkpoint()?;
        self.vcf_cache.insert(
            key,
            CacheEntry {
                proven: false,
                depth,
                mv: None,
            },
        );
        Ok(None)
    }

    /// The first move of a VCT for `stone` within `depth` plies, or `None`
    /// (Python's `_vct`).
    ///
    /// A VCF comes first. Then each three (as `space` allows), strongest
    /// first, wins when it makes five, or when the defender cannot make
    /// five at once and every defence of
    /// [`vct_defence_moves`](Self::vct_defence_moves) still loses to a VCT
    /// `depth - 2` plies deep. With no defence at all, the three wins only when
    /// `space.block_threes` is off. A `depth` of 0 returns `None` without
    /// searching.
    ///
    /// # Errors
    ///
    /// [`SearchTimeout`] when the budget runs out; `state` is restored.
    pub fn vct(
        &mut self,
        state: &mut SearchState,
        stone: Stone,
        depth: u32,
        space: &ThreatSpace,
    ) -> Result<Option<Move>, SearchTimeout> {
        if depth == 0 {
            return Ok(None);
        }
        let found = self.vct_at(state, stone, depth, space);
        state.debug_check_map();
        found
    }

    /// Python's `_vct_state`.
    fn vct_at(
        &mut self,
        state: &mut SearchState,
        stone: Stone,
        depth: u32,
        space: &ThreatSpace,
    ) -> Result<Option<Move>, SearchTimeout> {
        self.budget.checkpoint()?;
        let Some(opp) = stone.opponent() else {
            return Ok(None);
        };
        if depth == 0 {
            return Ok(None);
        }
        let key = (state.zobrist(), stone, *space);
        if let Some(entry) = cached(&self.vct_cache, &key, depth) {
            return Ok(entry.mv);
        }
        if let Some(attack) = self.vcf_at(state, stone, depth, space)? {
            self.vct_cache.insert(
                key,
                CacheEntry {
                    proven: true,
                    depth,
                    mv: Some(attack),
                },
            );
            return Ok(Some(attack));
        }
        let replies = if space.threes {
            three_replies(state, stone, space)
        } else {
            Vec::new()
        };
        for (attack, cells) in replies {
            self.budget.checkpoint()?;
            let defences = self.defence_moves(state, attack, stone, space, cells)?;
            let won = with_move(state, attack, stone, |state| {
                if check_win(state, attack) {
                    return Ok(true);
                }
                if state.winning_move(opp).is_some() {
                    return Ok(false);
                }
                let mut all_refuted = !defences.is_empty() || !space.block_threes;
                for &defence in &defences {
                    self.budget.checkpoint()?;
                    if state.at(defence) != Some(Stone::Empty) {
                        continue;
                    }
                    let answer = with_move(state, defence, opp, |state| {
                        self.vct_at(state, stone, depth.saturating_sub(2), space)
                    })?;
                    if answer.is_none() {
                        all_refuted = false;
                        break;
                    }
                }
                Ok(all_refuted)
            })?;
            if won {
                self.vct_cache.insert(
                    key,
                    CacheEntry {
                        proven: true,
                        depth,
                        mv: Some(attack),
                    },
                );
                return Ok(Some(attack));
            }
        }
        self.budget.checkpoint()?;
        self.vct_cache.insert(
            key,
            CacheEntry {
                proven: false,
                depth,
                mv: None,
            },
        );
        Ok(None)
    }

    /// The defender's replies to the three `stone` makes at `attack`, in
    /// row-major order (Python's `_vct_defence_moves_state`): the three's
    /// own defence cells over all its lines (with `space.block_threes`),
    /// and the empty cells within distance 2 after the attack where the
    /// defender makes a four (with `space.counter_fours`; split fours with
    /// `space.split_counter_fours`).
    ///
    /// `state` is the position before the attack; it is restored. An
    /// occupied `attack` gets only the three's own cells.
    ///
    /// # Errors
    ///
    /// [`SearchTimeout`] when the budget runs out; `state` is restored.
    pub fn vct_defence_moves(
        &self,
        state: &mut SearchState,
        attack: Move,
        stone: Stone,
        space: &ThreatSpace,
    ) -> Result<Vec<Move>, SearchTimeout> {
        let cells = if space.block_threes {
            three_replies(state, stone, space)
                .into_iter()
                .find(|(m, _)| *m == attack)
                .map_or_default(|(_, cells)| cells)
        } else {
            BTreeSet::new()
        };
        let found = self.defence_moves(state, attack, stone, space, cells);
        state.debug_check_map();
        found
    }

    /// [`vct_defence_moves`](Self::vct_defence_moves) with the three's own
    /// cells already known.
    fn defence_moves(
        &self,
        state: &mut SearchState,
        attack: Move,
        stone: Stone,
        space: &ThreatSpace,
        three_cells: BTreeSet<Move>,
    ) -> Result<Vec<Move>, SearchTimeout> {
        let mut cells = if space.block_threes {
            three_cells
        } else {
            BTreeSet::new()
        };
        let Some(opp) = stone.opponent() else {
            return Ok(cells.into_iter().collect());
        };
        if !space.counter_fours || state.at(attack) != Some(Stone::Empty) {
            return Ok(cells.into_iter().collect());
        }
        with_move(state, attack, stone, |state| {
            let fours = FoursBefore::new(state, opp, space.split_counter_fours);
            for candidate in scan_cells(state) {
                self.budget.checkpoint()?;
                if cells.contains(&candidate) {
                    continue;
                }
                let counters =
                    with_move(state, candidate, opp, |state| fours.after(state, candidate));
                if counters {
                    cells.insert(candidate);
                }
            }
            Ok(())
        })?;
        Ok(cells.into_iter().collect())
    }

    /// Our `candidates` that break the opponent's VCF (Python's
    /// `classify_vcf_breakers`), with `stone` to move and the opponent's
    /// VCF searched `vcf_depth` plies deep in `space` (the opponent's
    /// space).
    ///
    /// A candidate is a breaker when the opponent has no VCF after it. It
    /// is durable when, in addition, the four it may make for us
    /// (`space.counter_fours`) does not let the opponent restore the VCF
    /// with the forced block: after the block, the board is full, we can
    /// make five, or some reply of ours within distance 2 leaves the
    /// opponent without a VCF again. Occupied candidates are skipped.
    ///
    /// # Errors
    ///
    /// [`BreakerTimeout`] when the budget runs out, with the first durable
    /// breaker confirmed so far, else the first breaker; `state` is
    /// restored.
    pub fn classify_vcf_breakers(
        &mut self,
        state: &mut SearchState,
        candidates: &[Move],
        stone: Stone,
        vcf_depth: u32,
        space: &ThreatSpace,
    ) -> Result<Breakers, BreakerTimeout> {
        let mut found = Breakers::default();
        let outcome = self.breakers_into(state, candidates, stone, vcf_depth, space, &mut found);
        state.debug_check_map();
        match outcome {
            Ok(()) => Ok(found),
            Err(SearchTimeout) => Err(BreakerTimeout {
                confirmed: found.durable.first().or(found.all.first()).copied(),
            }),
        }
    }

    fn breakers_into(
        &mut self,
        state: &mut SearchState,
        candidates: &[Move],
        stone: Stone,
        vcf_depth: u32,
        space: &ThreatSpace,
        found: &mut Breakers,
    ) -> Result<(), SearchTimeout> {
        let Some(opp) = stone.opponent() else {
            return Ok(());
        };
        for &mv in candidates {
            self.budget.checkpoint()?;
            if state.at(mv) != Some(Stone::Empty) {
                continue;
            }
            with_move(state, mv, stone, |state| {
                if self.vcf_at(state, opp, vcf_depth, space)?.is_some() {
                    return Ok(());
                }
                found.all.push(mv);
                let block = if space.counter_fours {
                    state.winning_move(stone)
                } else {
                    None
                };
                let Some(block) = block else {
                    found.durable.push(mv);
                    return Ok(());
                };
                with_move(state, block, opp, |state| {
                    if state.stone_count() == state.cells().len()
                        || state.winning_move(stone).is_some()
                    {
                        found.durable.push(mv);
                        return Ok(());
                    }
                    for reply in scan_cells(state) {
                        let broken = with_move(state, reply, stone, |state| {
                            Ok::<_, SearchTimeout>(
                                self.vcf_at(state, opp, vcf_depth, space)?.is_none(),
                            )
                        })?;
                        if broken {
                            found.durable.push(mv);
                            break;
                        }
                    }
                    Ok(())
                })
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gomoku_core::Board;

    use crate::threat_space::{DEFAULT_THREAT_SPACE, RUNS_ONLY_THREAT_SPACE};

    use super::*;
    use crate::candidates;
    use crate::rng::SplitMix64;

    /// A board from `(row, col, stone code)` moves, as in the fixtures.
    fn board(size: usize, moves: &[(u8, u8, u8)]) -> Board {
        moves
            .iter()
            .fold(Board::new(size).expect("valid size"), |b, &(r, c, s)| {
                let stone = Stone::from_code(u64::from(s)).expect("stone code");
                b.place_stone(Move::new(r, c), stone).expect("empty cell")
            })
    }

    fn state(size: usize, moves: &[(u8, u8, u8)]) -> SearchState {
        let to_move = if moves.len().is_multiple_of(2) {
            Stone::Black
        } else {
            Stone::White
        };
        SearchState::from_board(&board(size, moves), to_move)
    }

    fn row(r: u8, cols: &[u8], stone: u8) -> Vec<(u8, u8, u8)> {
        cols.iter().map(|&c| (r, c, stone)).collect()
    }

    fn unlimited() -> ThreatSearch<'static> {
        ThreatSearch::new(SearchBudget::UNLIMITED)
    }

    const DEFAULT: ThreatSpace = DEFAULT_THREAT_SPACE;

    /// Fixture position "walk seed13 s9 #1 n17" (9x9): White wins by a VCF
    /// of three fours, not by fewer (checked with Python's `_vcf`).
    const LONG_VCF: [(u8, u8, u8); 17] = [
        (4, 4, 1),
        (5, 2, 2),
        (6, 3, 1),
        (3, 3, 2),
        (3, 6, 1),
        (3, 8, 2),
        (8, 5, 1),
        (2, 7, 2),
        (4, 7, 1),
        (8, 2, 2),
        (7, 0, 1),
        (5, 4, 2),
        (5, 6, 1),
        (4, 2, 2),
        (6, 5, 1),
        (3, 4, 2),
        (8, 6, 1),
    ];

    /// Fixture position "game 4 n8": White wins by a VCT but has no VCF.
    const PURE_VCT: [(u8, u8, u8); 8] = [
        (4, 4, 1),
        (3, 3, 2),
        (3, 5, 1),
        (5, 3, 2),
        (3, 4, 1),
        (5, 4, 2),
        (5, 5, 1),
        (4, 5, 2),
    ];

    /// Fixture position "game 0 n9": Black's VCT fails only to White's counter-fours.
    const COUNTERED_VCT: [(u8, u8, u8); 9] = [
        (4, 4, 1),
        (2, 2, 2),
        (3, 4, 1),
        (2, 4, 2),
        (3, 5, 1),
        (2, 3, 2),
        (2, 5, 1),
        (4, 3, 2),
        (1, 4, 1),
    ];

    /// Fixture position "game 9 n12": Black breaks White's VCF only by moves that
    /// let White restore it after a forced block.
    const FRAGILE_BREAKERS: [(u8, u8, u8); 12] = [
        (7, 7, 1),
        (6, 6, 2),
        (8, 8, 1),
        (6, 7, 2),
        (6, 8, 1),
        (8, 6, 2),
        (7, 8, 1),
        (5, 8, 2),
        (7, 9, 1),
        (7, 6, 2),
        (7, 10, 1),
        (7, 11, 2),
    ];

    #[test]
    fn vcf_with_a_four_wins_at_once() {
        let mut moves = row(7, &[3, 4, 5, 6], 1);
        moves.push((7, 2, 2));
        moves.extend([(0, 0, 2), (0, 2, 2), (0, 4, 2)]);
        let mut s = state(15, &moves);
        let before = s.clone();
        assert_eq!(
            unlimited().vcf(&mut s, Stone::Black, 1, &DEFAULT),
            Ok(Some(Move::new(7, 7)))
        );
        assert_eq!(s, before);
    }

    #[test]
    fn vcf_of_three_fours_needs_the_depth() {
        let mut s = state(9, &LONG_VCF);
        let before = s.clone();
        let mut search = unlimited();
        assert_eq!(search.vcf(&mut s, Stone::White, 4, &DEFAULT), Ok(None));
        assert_eq!(
            search.vcf(&mut s, Stone::White, 6, &DEFAULT),
            Ok(Some(Move::new(6, 2)))
        );
        assert_eq!(s, before);
    }

    #[test]
    fn depth_zero_and_no_fours_find_nothing() {
        let mut s = state(15, &row(7, &[4, 5, 6], 1));
        let mut search = unlimited();
        assert_eq!(search.vcf(&mut s, Stone::Black, 0, &DEFAULT), Ok(None));
        assert_eq!(search.vct(&mut s, Stone::Black, 0, &DEFAULT), Ok(None));
        let no_fours = ThreatSpace {
            fours: false,
            ..DEFAULT
        };
        assert_eq!(search.vcf(&mut s, Stone::Black, 8, &no_fours), Ok(None));
        assert_eq!(search.vcf(&mut s, Stone::Empty, 8, &DEFAULT), Ok(None));
    }

    #[test]
    fn vcf_is_refuted_when_the_defender_can_make_five() {
        // Black's open three makes an open four at (7, 4)...
        let mut moves = row(7, &[5, 6, 7], 1);
        let mut s = state(15, &moves);
        assert_eq!(
            unlimited().vcf(&mut s, Stone::Black, 4, &DEFAULT),
            Ok(Some(Move::new(7, 4)))
        );
        // ...but not when White can answer any four with five on row 1.
        moves.extend(row(1, &[3, 4, 5, 6], 2));
        moves.push((12, 0, 1));
        let mut s = state(15, &moves);
        assert_eq!(unlimited().vcf(&mut s, Stone::Black, 8, &DEFAULT), Ok(None));
    }

    #[test]
    fn vct_wins_with_a_three_where_there_is_no_vcf() {
        let mut s = state(9, &PURE_VCT);
        let before = s.clone();
        let mut search = unlimited();
        assert_eq!(search.vcf(&mut s, Stone::White, 20, &DEFAULT), Ok(None));
        assert_eq!(
            search.vct(&mut s, Stone::White, 4, &DEFAULT),
            Ok(Some(Move::new(6, 3)))
        );
        assert_eq!(s, before);
    }

    #[test]
    fn vct_is_refuted_by_a_counter_four() {
        let mut s = state(9, &COUNTERED_VCT);
        let no_counter_fours = ThreatSpace {
            counter_fours: false,
            ..DEFAULT
        };
        assert_eq!(unlimited().vct(&mut s, Stone::Black, 4, &DEFAULT), Ok(None));
        assert_eq!(
            unlimited().vct(&mut s, Stone::Black, 4, &no_counter_fours),
            Ok(Some(Move::new(3, 6)))
        );
    }

    #[test]
    fn cache_reuses_proofs_deeper_and_disproofs_shallower() {
        let key = (7, Stone::Black, DEFAULT);
        let mut cache = ThreatCache::new();
        let mv = Some(Move::new(1, 1));
        cache.insert(
            key,
            CacheEntry {
                proven: true,
                depth: 5,
                mv,
            },
        );
        assert_eq!(cached(&cache, &key, 7).map(|e| e.mv), Some(mv));
        assert_eq!(cached(&cache, &key, 5).map(|e| e.mv), Some(mv));
        assert_eq!(cached(&cache, &key, 3), None);
        cache.insert(
            key,
            CacheEntry {
                proven: false,
                depth: 5,
                mv: None,
            },
        );
        assert_eq!(cached(&cache, &key, 3).map(|e| e.mv), Some(None));
        assert_eq!(cached(&cache, &key, 5).map(|e| e.mv), Some(None));
        assert_eq!(cached(&cache, &key, 7), None);
        let other_space = (7, Stone::Black, RUNS_ONLY_THREAT_SPACE);
        assert_eq!(cached(&cache, &other_space, 3), None);
    }

    #[test]
    fn searches_answer_from_the_cache() {
        let mut s = state(15, &row(7, &[4, 5, 6], 1));
        let key = (s.zobrist(), Stone::Black, DEFAULT);
        let mut search = unlimited();
        assert_eq!(
            search.vcf(&mut s, Stone::Black, 4, &DEFAULT),
            Ok(Some(Move::new(7, 3)))
        );
        assert_eq!(
            search.vcf_cache.get(&key),
            Some(&CacheEntry {
                proven: true,
                depth: 4,
                mv: Some(Move::new(7, 3))
            })
        );
        // A planted entry is believed: the search does not look again.
        let planted = Some(Move::new(0, 0));
        search.vcf_cache.insert(
            key,
            CacheEntry {
                proven: true,
                depth: 4,
                mv: planted,
            },
        );
        assert_eq!(search.vcf(&mut s, Stone::Black, 6, &DEFAULT), Ok(planted));
        search.vcf_cache.insert(
            key,
            CacheEntry {
                proven: false,
                depth: 4,
                mv: None,
            },
        );
        assert_eq!(search.vcf(&mut s, Stone::Black, 4, &DEFAULT), Ok(None));
        assert_eq!(
            search.vcf(&mut s, Stone::Black, 6, &DEFAULT),
            Ok(Some(Move::new(7, 3)))
        );
    }

    #[test]
    fn breakers_tell_durable_from_fragile() {
        let mut s = state(15, &FRAGILE_BREAKERS);
        let before = s.clone();
        let candidates = candidates::radius(&s, 2);
        let mut search = unlimited();
        assert!(
            search
                .vcf(&mut s, Stone::White, 20, &DEFAULT)
                .is_ok_and(|m| m.is_some())
        );
        let found = search.classify_vcf_breakers(&mut s, &candidates, Stone::Black, 20, &DEFAULT);
        assert_eq!(
            found,
            Ok(Breakers {
                durable: vec![],
                all: vec![Move::new(9, 8), Move::new(10, 8)]
            })
        );
        // Without counter-fours every breaker is durable.
        let no_counter_fours = ThreatSpace {
            counter_fours: false,
            ..DEFAULT
        };
        let found = unlimited().classify_vcf_breakers(
            &mut s,
            &candidates,
            Stone::Black,
            20,
            &no_counter_fours,
        );
        let both = vec![Move::new(9, 8), Move::new(10, 8)];
        assert_eq!(
            found,
            Ok(Breakers {
                durable: both.clone(),
                all: both
            })
        );
        assert_eq!(s, before);
    }

    #[test]
    fn breakers_skip_occupied_and_off_board_candidates() {
        let mut s = state(15, &FRAGILE_BREAKERS);
        let candidates = [Move::new(7, 7), Move::new(20, 20), Move::new(9, 8)];
        let found =
            unlimited().classify_vcf_breakers(&mut s, &candidates, Stone::Black, 20, &DEFAULT);
        assert_eq!(
            found,
            Ok(Breakers {
                durable: vec![],
                all: vec![Move::new(9, 8)]
            })
        );
    }

    #[test]
    fn defences_of_an_occupied_attack_are_the_three_cells_only() {
        let mut s = state(9, &COUNTERED_VCT);
        let search = unlimited();
        let occupied = Move::new(4, 4);
        assert_eq!(
            search.vct_defence_moves(&mut s, occupied, Stone::Black, &DEFAULT),
            Ok(vec![])
        );
        let attack = Move::new(3, 6);
        let with_counters = search.vct_defence_moves(&mut s, attack, Stone::Black, &DEFAULT);
        let no_counter_fours = ThreatSpace {
            counter_fours: false,
            ..DEFAULT
        };
        let blocks_only = search.vct_defence_moves(&mut s, attack, Stone::Black, &no_counter_fours);
        let (Ok(with_counters), Ok(blocks_only)) = (with_counters, blocks_only) else {
            panic!("unlimited searches do not time out");
        };
        assert!(blocks_only.iter().all(|m| with_counters.contains(m)));
        assert!(
            with_counters.len() > blocks_only.len(),
            "counter-fours add defences"
        );
        assert!(with_counters.is_sorted(), "row-major order");
    }

    /// Runs `run` on a counting clock with a deadline after every number of
    /// reads up to the unlimited run's, checking each time that it times
    /// out and leaves the state as it was.
    ///
    /// Runs once on a state that starts without a threat map and once on one
    /// that has it; debug builds check the map after each search.
    fn times_out_cleanly<T: PartialEq + fmt::Debug, E: fmt::Debug>(
        start: &SearchState,
        run: impl Fn(&mut ThreatSearch<'_>, &mut SearchState) -> Result<T, E>,
    ) {
        let mut tracked = start.clone();
        tracked.track_threats();
        assert_eq!(
            times_out_from(start, &run),
            times_out_from(&tracked, &run),
            "the map changes no clock read"
        );
    }

    fn times_out_from<T: PartialEq + fmt::Debug, E: fmt::Debug>(
        start: &SearchState,
        run: impl Fn(&mut ThreatSearch<'_>, &mut SearchState) -> Result<T, E>,
    ) -> u32 {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let mut s = start.clone();
        let mut far = ThreatSearch::new(SearchBudget::start(1e9, &clock));
        let expected = run(&mut far, &mut s).expect("far deadline");
        let total = reads.get();
        assert!(total > 2, "the search reads the clock");
        for limit in 1..total {
            reads.set(0);
            let mut s = start.clone();
            let mut search = ThreatSearch::new(SearchBudget::start(f64::from(limit), &clock));
            assert!(
                run(&mut search, &mut s).is_err(),
                "deadline after {limit} reads"
            );
            assert_eq!(s, *start, "state restored after a timeout at read {limit}");
        }
        reads.set(0);
        let mut search = ThreatSearch::new(SearchBudget::start(f64::from(total), &clock));
        assert_eq!(run(&mut search, &mut s).expect("enough reads"), expected);
        total
    }

    #[test]
    fn a_timeout_at_every_checkpoint_restores_the_state() {
        let s = state(9, &LONG_VCF);
        times_out_cleanly(&s, |t, s| t.vcf(s, Stone::White, 6, &DEFAULT));
        let s = state(9, &PURE_VCT);
        times_out_cleanly(&s, |t, s| t.vct(s, Stone::White, 6, &DEFAULT));
        let s = state(9, &COUNTERED_VCT);
        times_out_cleanly(&s, |t, s| {
            t.vct_defence_moves(s, Move::new(3, 6), Stone::Black, &DEFAULT)
        });
        let s = state(15, &FRAGILE_BREAKERS);
        let candidates = candidates::radius(&s, 2);
        times_out_cleanly(&s, |t, s| {
            t.classify_vcf_breakers(s, &candidates, Stone::Black, 20, &DEFAULT)
        });
    }

    #[test]
    fn a_breaker_timeout_reports_the_first_breaker_found() {
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let mut s = state(15, &FRAGILE_BREAKERS);
        let candidates = [Move::new(9, 8), Move::new(10, 8)];
        let mut far = ThreatSearch::new(SearchBudget::start(1e9, &clock));
        let full = far.classify_vcf_breakers(&mut s, &candidates, Stone::Black, 20, &DEFAULT);
        assert_eq!(full.map(|b| b.all), Ok(candidates.to_vec()));
        let total = reads.get();
        // Time out somewhere in the second candidate: the first is confirmed.
        let mut confirmed = Vec::new();
        for limit in 1..total {
            reads.set(0);
            let mut search = ThreatSearch::new(SearchBudget::start(f64::from(limit), &clock));
            if let Err(e) =
                search.classify_vcf_breakers(&mut s, &candidates, Stone::Black, 20, &DEFAULT)
            {
                confirmed.push(e.confirmed);
            }
        }
        assert_eq!(confirmed.first(), Some(&None));
        assert_eq!(confirmed.last(), Some(&Some(Move::new(9, 8))));
    }

    /// The default space and each of its fields the searches here read,
    /// switched one at a time.
    fn spaces() -> Vec<ThreatSpace> {
        let switches: [fn(&mut ThreatSpace) -> &mut bool; 8] = [
            |s| &mut s.fours,
            |s| &mut s.split_fours,
            |s| &mut s.threes,
            |s| &mut s.split_threes,
            |s| &mut s.block_fours,
            |s| &mut s.block_threes,
            |s| &mut s.counter_fours,
            |s| &mut s.split_counter_fours,
        ];
        let mut spaces = vec![DEFAULT, RUNS_ONLY_THREAT_SPACE];
        spaces.extend(switches.map(|field| {
            let mut space = DEFAULT;
            *field(&mut space) ^= true;
            space
        }));
        spaces
    }

    /// Results, caches and clock reads of the searches from `state`; every
    /// other kind of search starts with what the ones before left in it.
    fn all_searches(mut state: SearchState, space: &ThreatSpace) -> (Vec<String>, bool) {
        let start = state.clone();
        let reads = Cell::new(0_u32);
        let clock = || {
            reads.set(reads.get() + 1);
            f64::from(reads.get())
        };
        let mut log = Vec::new();
        for stone in [Stone::Black, Stone::White] {
            let mut search = ThreatSearch::new(SearchBudget::start(1e9, &clock));
            let vcf = search.vcf(&mut state, stone, 10, space);
            let vct = search.vct(&mut state, stone, 4, space);
            let defences: Vec<_> = three_replies(&state, stone, space)
                .into_iter()
                .map(|(attack, _)| search.vct_defence_moves(&mut state, attack, stone, space))
                .collect();
            let candidates = candidates::radius(&state, 1);
            let breakers = search.classify_vcf_breakers(&mut state, &candidates, stone, 10, space);
            assert_eq!(state, start, "state restored");
            let mut entries: Vec<_> = search
                .vcf_cache
                .iter()
                .chain(&search.vct_cache)
                .map(|entry| format!("{entry:?}"))
                .collect();
            entries.sort_unstable();
            log.push(format!(
                "{vcf:?} {vct:?} {defences:?} {breakers:?} {} {entries:?}",
                reads.get()
            ));
        }
        (log, state.tracks_threats())
    }

    /// The searches give the same results, cache entries and clock reads on
    /// a state that always scans the board, on one that gets a map when a
    /// VCF needs it, and on one that has it from the start.
    #[test]
    fn searches_with_a_map_equal_searches_that_scan() {
        let mut rng = SplitMix64::new(73);
        let spaces = spaces();
        let (mut wins, mut late_maps) = (0, 0);
        for size in 5..=25 {
            for game in 0..2 * spaces.len() {
                let mut plain = SearchState::random(size, game, &mut rng);
                let space = &spaces[game % spaces.len()];
                let context = format!("size {size}, game {game}, {space:?}: {:?}", plain.cells());
                let (scanned, has_map) = all_searches(plain.scanning(), space);
                assert!(!has_map);
                let (on_demand, has_map) = all_searches(plain.clone(), space);
                assert_eq!(on_demand, scanned, "{context}");
                late_maps += usize::from(has_map);
                plain.track_threats();
                assert_eq!(all_searches(plain, space).0, scanned, "{context}");
                wins += usize::from(scanned.iter().any(|log| log.contains("Ok(Some")));
            }
        }
        assert!(wins > 100 && late_maps > 100, "{wins} {late_maps}");
    }

    #[test]
    fn a_vcf_without_fours_builds_no_map() {
        let mut s = state(9, &[(4, 4, 1), (0, 0, 2)]);
        assert_eq!(unlimited().vcf(&mut s, Stone::Black, 8, &DEFAULT), Ok(None));
        assert!(!s.tracks_threats());
    }
}

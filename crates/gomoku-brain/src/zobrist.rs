//! Zobrist hashing and the transposition table of the alpha-beta search.
//!
//! Port of `gomoku_brain/zobrist.py`. The table rules are Python's, because
//! they decide which stored moves and bounds the search sees. The keys are
//! not: Rust uses its own fixed table, computed at compile time
//! (decision 2026-12-16, ADR 0006), so hashes differ from Python's. Moves
//! can differ only on a 64-bit hash collision.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use gomoku_core::{BoardView, MAX_BOARD_SIZE, Move, Stone};

/// Seed of the key table (any fixed value; the keys only need to be
/// distinct and well mixed).
const SEED: u64 = 0x600C_0E20_2612_1615;

/// One `SplitMix64` step: the next state and its output.
const fn splitmix64(state: u64) -> (u64, u64) {
    let state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (state, z ^ (z >> 31))
}

const CELLS: usize = MAX_BOARD_SIZE * MAX_BOARD_SIZE;

/// `KEYS[row * 25 + col][colour]`, colour 0 = Black, 1 = White, then
/// [`SIDE_KEY`].
const fn make_keys() -> ([[u64; 2]; CELLS], u64) {
    let mut keys = [[0; 2]; CELLS];
    let mut state = SEED;
    let mut i = 0;
    while i < CELLS {
        let (s, black) = splitmix64(state);
        let (s, white) = splitmix64(s);
        keys[i] = [black, white];
        state = s;
        i += 1;
    }
    let (_, side) = splitmix64(state);
    (keys, side)
}

const TABLE: ([[u64; 2]; CELLS], u64) = make_keys();

/// XOR key flipped at every move, so that the same stones with the other
/// side to move hash differently.
pub const SIDE_KEY: u64 = TABLE.1;

/// The key of `stone` at `(row, col)`; 0 for [`Stone::Empty`].
#[must_use]
pub fn key(row: usize, col: usize, stone: Stone) -> u64 {
    let colour = match stone {
        Stone::Black => 0,
        Stone::White => 1,
        Stone::Empty => return 0,
    };
    TABLE.0[row * MAX_BOARD_SIZE + col][colour]
}

/// The hash of `board` with `side_to_move` to play (Python's `hash_board`):
/// the keys of all stones, plus [`SIDE_KEY`] when White is to move.
///
/// # Examples
///
/// ```
/// use gomoku_brain::zobrist::{SIDE_KEY, hash_board};
/// use gomoku_core::{Board, Stone};
///
/// let empty = Board::new(15).unwrap();
/// assert_eq!(hash_board(&empty, Stone::Black), 0);
/// assert_eq!(hash_board(&empty, Stone::White), SIDE_KEY);
/// ```
#[must_use]
pub fn hash_board(board: &(impl BoardView + ?Sized), side_to_move: Stone) -> u64 {
    let size = board.size();
    let mut hash = 0;
    for (i, &stone) in board.cells().iter().enumerate() {
        hash ^= key(i / size, i % size, stone);
    }
    if side_to_move == Stone::White {
        hash ^= SIDE_KEY;
    }
    hash
}

/// What a stored score means (Python's `BoundType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// The exact score.
    Exact,
    /// A lower bound: the search failed high (beta cutoff).
    Lower,
    /// An upper bound: no move reached alpha (all-node).
    Upper,
}

/// One stored search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// The full hash, as in Python (the map is keyed by it too).
    pub key: u64,
    /// Remaining depth the result was searched with.
    pub depth: u8,
    /// The score, read as [`bound`](Self::bound) says.
    pub score: i64,
    /// Exact score or bound.
    pub bound: Bound,
    /// The best move found, if any.
    pub best_move: Option<Move>,
    /// Threat extensions left when the result was searched.
    pub ext_left: u8,
}

/// Default capacity of one generation, as in Python.
pub const DEFAULT_MAX_ENTRIES: usize = 500_000;

/// Hashes the keys to themselves: Zobrist keys are already uniformly
/// random, so a real hash function would be wasted work.
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        // Only `u64` keys are hashed; this fallback keeps other input sound.
        for &b in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(b);
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// A map keyed by Zobrist hash, hashed with [`IdentityHasher`].
pub type ZobristMap<V> = HashMap<u64, V, BuildHasherDefault<IdentityHasher>>;

type Generation = ZobristMap<Entry>;

/// Bounded transposition table with depth-preferred replacement (Python's
/// `TranspositionTable`).
///
/// Memory is bounded by two generations of at most `max_entries` each.
/// Stores go to the current generation; when it is full it becomes the old
/// generation (the previous old one is dropped) and a fresh one starts. A
/// probe checks the current generation, then the old one, and moves an old
/// hit into the current one, so positions in use survive a rollover.
#[derive(Debug, Clone)]
pub struct TranspositionTable {
    max_entries: usize,
    current: Generation,
    old: Generation,
    probes: u64,
    hits: u64,
}

impl Default for TranspositionTable {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_ENTRIES)
    }
}

impl TranspositionTable {
    /// A table of at most `max_entries` per generation (at least 1).
    #[must_use]
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            current: Generation::default(),
            old: Generation::default(),
            probes: 0,
            hits: 0,
        }
    }

    /// Capacity of one generation.
    #[must_use]
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// The entry for `key` searched with `ext_left` extensions left, or
    /// `None` (Python's `probe`).
    pub fn probe(&mut self, key: u64, ext_left: u8) -> Option<Entry> {
        self.probe_search(key).filter(|e| e.ext_left == ext_left)
    }

    /// The entry for `key` whatever its extensions, for move ordering too
    /// (Python's `probe_search`). Counts a probe, and a hit when found.
    pub fn probe_search(&mut self, key: u64) -> Option<Entry> {
        self.probes += 1;
        let entry = if let Some(entry) = self.current.get(&key) {
            *entry
        } else {
            let entry = self.old.get(&key).copied()?;
            self.insert(key, entry);
            entry
        };
        if entry.key == key {
            self.hits += 1;
            Some(entry)
        } else {
            None
        }
    }

    /// Store a result, unless a deeper one is stored for `key`.
    pub fn store(
        &mut self,
        key: u64,
        depth: u8,
        score: i64,
        bound: Bound,
        best_move: Option<Move>,
        ext_left: u8,
    ) {
        let existing = self.current.get(&key).or_else(|| self.old.get(&key));
        if existing.is_some_and(|e| e.key == key && e.depth > depth) {
            return;
        }
        self.insert(
            key,
            Entry {
                key,
                depth,
                score,
                bound,
                best_move,
                ext_left,
            },
        );
    }

    fn insert(&mut self, key: u64, entry: Entry) {
        if self.current.len() >= self.max_entries && !self.current.contains_key(&key) {
            self.old = std::mem::take(&mut self.current);
        }
        self.current.insert(key, entry);
    }

    /// Number of distinct positions stored in both generations.
    #[must_use]
    pub fn len(&self) -> usize {
        self.current.len()
            + self
                .old
                .keys()
                .filter(|k| !self.current.contains_key(k))
                .count()
    }

    /// Whether nothing is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.current.is_empty() && self.old.is_empty()
    }

    /// Probes so far (diagnostics only; never affects the search).
    #[must_use]
    pub fn probes(&self) -> u64 {
        self.probes
    }

    /// Probes that found an entry.
    #[must_use]
    pub fn hits(&self) -> u64 {
        self.hits
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gomoku_core::Board;

    use super::*;

    fn board(stones: &[(u8, u8, Stone)]) -> Board {
        let mut board = Board::new(15).unwrap();
        for &(r, c, s) in stones {
            board = board.place_stone(Move::new(r, c), s).unwrap();
        }
        board
    }

    // -- hash_board (test_zobrist.py) --------------------------------------

    #[test]
    fn empty_board_hash_is_side_dependent() {
        let empty = board(&[]);
        assert_eq!(hash_board(&empty, Stone::Black), 0);
        assert_eq!(hash_board(&empty, Stone::White), SIDE_KEY);
    }

    #[test]
    fn is_deterministic() {
        let b = board(&[(7, 7, Stone::Black), (7, 8, Stone::White)]);
        assert_eq!(hash_board(&b, Stone::Black), hash_board(&b, Stone::Black));
    }

    #[test]
    fn order_independent() {
        let a = board(&[
            (7, 7, Stone::Black),
            (8, 8, Stone::White),
            (6, 6, Stone::Black),
        ]);
        let b = board(&[
            (6, 6, Stone::Black),
            (7, 7, Stone::Black),
            (8, 8, Stone::White),
        ]);
        assert_eq!(hash_board(&a, Stone::White), hash_board(&b, Stone::White));
    }

    #[test]
    fn different_stones_give_different_hashes() {
        let black = board(&[(7, 7, Stone::Black)]);
        let white = board(&[(7, 7, Stone::White)]);
        assert_ne!(
            hash_board(&black, Stone::Black),
            hash_board(&white, Stone::Black)
        );
    }

    #[test]
    fn maps_stones_to_expected_keys() {
        let b = board(&[(3, 4, Stone::Black), (5, 6, Stone::White)]);
        assert_eq!(
            hash_board(&b, Stone::Black),
            TABLE.0[3 * 25 + 4][0] ^ TABLE.0[5 * 25 + 6][1]
        );
        assert_eq!(key(3, 4, Stone::Empty), 0);
    }

    #[test]
    fn values_are_distinct_and_nonzero() {
        let mut seen = HashSet::new();
        for pair in TABLE.0 {
            for k in pair {
                assert_ne!(k, 0);
                assert!(seen.insert(k), "duplicate key {k:#x}");
            }
        }
        assert!(seen.insert(SIDE_KEY));
        assert_ne!(SIDE_KEY, 0);
    }

    #[test]
    fn incremental_update_is_its_own_inverse() {
        let h = hash_board(&board(&[(7, 7, Stone::Black)]), Stone::White);
        let step = key(8, 8, Stone::White) ^ SIDE_KEY;
        assert_ne!(h ^ step, h);
        assert_eq!(h ^ step ^ step, h);
    }

    // -- TranspositionTable (test_zobrist.py) ------------------------------

    #[allow(clippy::unnecessary_wraps, reason = "stored best moves are optional")]
    fn mv(r: u8, c: u8) -> Option<Move> {
        Some(Move::new(r, c))
    }

    #[test]
    fn empty_probe_returns_none() {
        let mut tt = TranspositionTable::default();
        assert_eq!(tt.probe(42, 0), None);
        assert!(tt.is_empty());
    }

    #[test]
    fn store_then_probe() {
        let mut tt = TranspositionTable::default();
        tt.store(42, 3, 150, Bound::Exact, mv(7, 7), 0);
        let entry = tt.probe(42, 0).unwrap();
        assert_eq!(
            (entry.depth, entry.score, entry.bound, entry.best_move),
            (3, 150, Bound::Exact, mv(7, 7))
        );
    }

    #[test]
    fn probe_filters_by_extensions_but_probe_search_does_not() {
        let mut tt = TranspositionTable::default();
        tt.store(42, 3, 150, Bound::Lower, mv(7, 7), 2);
        assert_eq!(tt.probe(42, 0), None);
        assert_eq!(tt.probe(42, 2).map(|e| e.ext_left), Some(2));
        assert_eq!(tt.probe_search(42).map(|e| e.ext_left), Some(2));
    }

    #[test]
    fn depth_preferred_replacement_keeps_deeper() {
        let mut tt = TranspositionTable::default();
        tt.store(42, 5, 100, Bound::Exact, mv(7, 7), 0);
        tt.store(42, 3, 200, Bound::Lower, mv(8, 8), 0);
        let entry = tt.probe(42, 0).unwrap();
        assert_eq!((entry.depth, entry.score), (5, 100));
    }

    #[test]
    fn depth_preferred_replacement_accepts_equal_or_deeper() {
        let mut tt = TranspositionTable::default();
        tt.store(42, 3, 100, Bound::Exact, mv(7, 7), 0);
        tt.store(42, 3, 200, Bound::Upper, mv(8, 8), 0);
        assert_eq!(tt.probe(42, 0).unwrap().score, 200);
        tt.store(42, 6, 300, Bound::Lower, None, 0);
        assert_eq!(tt.probe(42, 0).unwrap().score, 300);
    }

    #[test]
    fn every_bound_round_trips() {
        let mut tt = TranspositionTable::default();
        for (key, bound) in [(1, Bound::Exact), (2, Bound::Lower), (3, Bound::Upper)] {
            tt.store(key, 2, -7, bound, None, 0);
            assert_eq!(tt.probe(key, 0).map(|e| e.bound), Some(bound));
        }
    }

    #[test]
    fn distinct_keys_do_not_collide() {
        let mut tt = TranspositionTable::default();
        tt.store(1, 1, 10, Bound::Exact, None, 0);
        tt.store(2, 1, 20, Bound::Exact, None, 0);
        assert_eq!(tt.probe(1, 0).unwrap().score, 10);
        assert_eq!(tt.probe(2, 0).unwrap().score, 20);
    }

    #[test]
    fn len_tracks_stored_entries() {
        let mut tt = TranspositionTable::default();
        assert_eq!(tt.len(), 0);
        tt.store(1, 1, 0, Bound::Exact, None, 0);
        tt.store(2, 1, 0, Bound::Exact, None, 0);
        tt.store(1, 2, 0, Bound::Exact, None, 0);
        assert_eq!(tt.len(), 2);
    }

    #[test]
    fn counters_count_probes_and_hits_not_stores() {
        let mut tt = TranspositionTable::default();
        assert_eq!((tt.probes(), tt.hits()), (0, 0));
        tt.store(1, 1, 0, Bound::Exact, None, 0);
        assert_eq!((tt.probes(), tt.hits()), (0, 0));
        tt.probe(1, 0);
        tt.probe(2, 0);
        tt.probe_search(1);
        assert_eq!((tt.probes(), tt.hits()), (3, 2));
    }

    #[test]
    fn full_generation_rolls_over_and_old_hits_are_promoted() {
        let mut tt = TranspositionTable::new(2);
        tt.store(1, 1, 10, Bound::Exact, None, 0);
        tt.store(2, 1, 20, Bound::Exact, None, 0);
        // Full: key 3 starts a new generation; 1 and 2 become old.
        tt.store(3, 1, 30, Bound::Exact, None, 0);
        assert_eq!(tt.len(), 3);
        // An old hit moves into the current generation (now full: 3, 1).
        assert_eq!(tt.probe(1, 0).unwrap().score, 10);
        // Key 4 rolls over again: {3, 1} old, 2 dropped.
        tt.store(4, 1, 40, Bound::Exact, None, 0);
        assert_eq!(tt.probe(2, 0), None);
        assert_eq!(tt.probe(1, 0).unwrap().score, 10);
        assert_eq!(tt.probe(3, 0).unwrap().score, 30);
    }

    #[test]
    fn replacement_compares_with_the_old_generation_too() {
        let mut tt = TranspositionTable::new(1);
        tt.store(1, 5, 10, Bound::Exact, None, 0);
        tt.store(2, 1, 20, Bound::Exact, None, 0); // 1 is now old
        tt.store(1, 3, 99, Bound::Exact, None, 0); // shallower: ignored
        assert_eq!(tt.probe_search(1).unwrap().score, 10);
    }
}

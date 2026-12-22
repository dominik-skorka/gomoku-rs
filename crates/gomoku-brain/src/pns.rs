//! Proof-number search (PN1) in threat space.
//!
//! Port of `gomoku_brain/pns.py` at Python `9581dce` (JIT path):
//! `pns_threat_status`, `pns_threat_search`, `_expand`, `_evaluate_leaf`,
//! `_attack_cells`, `_pns_defence_cells`, `_unblockable_four_defences`,
//! `_update_ancestors`, `_select_mpn` and `_backpropagate_path`.
//!
//! The attacker's (OR) nodes play fours and threes; the defender's (AND)
//! nodes play blocks and counter-threats. Proof numbers lead the search to
//! the most-proving node; it ends when the root is proved, disproved, or a
//! limit is reached. Positions reached by different move orders share one
//! node (keyed by the Zobrist hash), so the search runs on a DAG with the
//! moves on its edges.
//!
//! Nodes live in an arena (`Vec` and indices) rather than Python's
//! objects, and the result is a [`PnsStatus`] whose `Proved` variant
//! carries the move (decision 2026-12-17, #30, option S). One mutable
//! [`SearchState`] follows the search: between two selections only the
//! changed suffix of the path is replayed, and every return, a timeout
//! included, restores it to the entry position. A `PatternMap` follows
//! the same path, so an expansion reads the threats instead of scanning the
//! board for them (ADR 0007).

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::mem;

use gomoku_core::{BoardView, Move, SearchBoard, Stone};

use crate::alphabeta_ordering::check_win;
use crate::candidates;
use crate::pattern_map::PatternMap;
use crate::search_budget::{SearchBudget, SearchTimeout};
use crate::search_state::SearchState;
use crate::threat_detect::{
    find_four_threats, find_three_threats, is_unblockable_four_at, scan_cells,
};
use crate::threat_search::ThreatSearch;
use crate::threat_space::ThreatSpace;

/// Practical infinity of proof and disproof numbers (Python's `INF`).
const INF: u64 = 1_000_000_000;

/// How a proof-number search ended (Python's `PNSStatus` with the move).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PnsStatus {
    /// The attacker has a forced win in the threat space; its first move.
    Proved(Move),
    /// No forced win in the searched threat space. Quiet moves are outside
    /// it, so this is not a proof that the defender is safe.
    Disproved,
    /// Neither, before the node limit or the time ran out.
    Unknown,
}

impl PnsStatus {
    /// The winning move of a proof, else `None`.
    #[must_use]
    pub fn proved_move(self) -> Option<Move> {
        match self {
            Self::Proved(mv) => Some(mv),
            Self::Disproved | Self::Unknown => None,
        }
    }
}

/// The limits and options of one search (Python's keyword arguments of
/// `pns_threat_status`, with its defaults).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PnsLimits {
    /// The most distinct positions the search creates (`max_nodes`).
    pub max_nodes: usize,
    /// Seconds within the caller's budget (`max_time_s`): the search runs
    /// on `budget.child(max_time_s)`. It only limits a search whose budget
    /// is on a real or counting clock, such as
    /// `SearchBudget::start(0.0, &monotonic_clock())`; the clock of
    /// [`SearchBudget::UNLIMITED`] never moves, so there a positive limit
    /// has no effect (0 or less expires at once, as in Python).
    pub max_time_s: f64,
    /// Depth of the defender's VCF checked at the root (`vcf_depth`).
    pub vcf_depth: u32,
    /// At the root, if the defender has a VCF, play only the moves that
    /// break it (`check_root_counterattacks`).
    pub check_root_counterattacks: bool,
}

impl Default for PnsLimits {
    /// Python's defaults: 10,000 nodes, 5 s, VCF depth 20, no root
    /// counter-attack check.
    fn default() -> Self {
        Self {
            max_nodes: 10_000,
            max_time_s: 5.0,
            vcf_depth: 20,
            check_root_counterattacks: false,
        }
    }
}

/// Who moves at a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The attacker: proved when any child is.
    Or,
    /// The defender: proved when every child is.
    And,
}

/// Index of a node in the arena.
type NodeId = usize;

/// One position of the search graph (Python's `_PNSNode`).
#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    expanded: bool,
    proof: u64,
    disproof: u64,
    /// The edge to the most-proving (OR) or most-disproving (AND) child.
    best: usize,
    /// The moves to the children; a child may have several parents.
    edges: Vec<(Move, NodeId)>,
}

impl Node {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            expanded: false,
            proof: 1,
            disproof: 1,
            best: 0,
            edges: Vec::new(),
        }
    }

    /// Python's `_mark`: solved as proved or disproved.
    fn mark(&mut self, proved: bool) {
        (self.proof, self.disproof) = if proved { (0, INF) } else { (INF, 0) };
    }
}

/// Plays `mv` for `stone`, runs `f` and takes the move back, whatever `f`
/// returns. The search only plays empty cells with a player's stone (cells
/// from scans of empty cells, checked forced blocks, or edges replayed
/// from the position they were made in), so `make` cannot fail.
fn with_move<R>(
    state: &mut SearchState,
    mv: Move,
    stone: Stone,
    f: impl FnOnce(&mut SearchState) -> R,
) -> R {
    state
        .make(mv, stone)
        .expect("the proof-number search only plays empty cells with a player's stone");
    let result = f(state);
    let undone = state.unmake();
    debug_assert_eq!(undone, Some((mv, stone)), "the move played is taken back");
    result
}

/// The space as the defender sees it for an incoming VCF (Python's
/// `_defender_vcf_space`): it attacks with the counter-four patterns, the
/// attacker answers with its own four patterns.
fn defender_vcf_space(space: &ThreatSpace) -> ThreatSpace {
    ThreatSpace {
        fours: space.counter_fours,
        split_fours: space.split_counter_fours,
        threes: false,
        split_threes: false,
        counter_fours: space.fours,
        split_counter_fours: space.split_fours,
        ..*space
    }
}

/// The attacker's threat moves (Python's `_attack_cells`): fours as
/// `space` allows them (unblockable first), then threes (most lines
/// first), in the order of [`find_four_threats`] and
/// [`find_three_threats`]. A cell appears once per pattern; the search
/// tries it once.
///
/// # Examples
///
/// ```
/// use gomoku_brain::pns::attack_cells;
/// use gomoku_brain::threat_space::ThreatSpace;
/// use gomoku_core::{Board, Move, Stone};
///
/// // An open three on row 7: open fours at (7, 4) and (7, 8) first.
/// let board = (5..8).fold(Board::new(15).unwrap(), |b, col| {
///     b.place_stone(Move::new(7, col), Stone::Black).unwrap()
/// });
/// let cells = attack_cells(&board, Stone::Black, &ThreatSpace::default());
/// assert_eq!(cells[..2], [Move::new(7, 4), Move::new(7, 8)]);
/// ```
#[must_use]
pub fn attack_cells(
    board: &(impl BoardView + ?Sized),
    attacker: Stone,
    space: &ThreatSpace,
) -> Vec<Move> {
    attacks_from(&FullScan, board, attacker, space)
}

/// Where the threats of a position come from: [`FullScan`] of the board, or
/// the search's [`PatternMap`]. Both give the same moves in the same order.
trait ThreatSource {
    /// As [`find_four_threats`].
    fn fours(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Option<Move>)>;

    /// As [`find_three_threats`].
    fn threes(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Vec<Move>)>;

    /// As [`unblockable_four_defences`].
    fn unblockable_defences(
        &self,
        state: &mut SearchState,
        attacker: Stone,
        split: bool,
    ) -> Vec<Move>;
}

struct FullScan;

impl ThreatSource for FullScan {
    fn fours(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Option<Move>)> {
        find_four_threats(board, stone, split)
    }

    fn threes(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Vec<Move>)> {
        find_three_threats(board, stone, split)
    }

    fn unblockable_defences(
        &self,
        state: &mut SearchState,
        attacker: Stone,
        split: bool,
    ) -> Vec<Move> {
        unblockable_four_defences(state, attacker, split)
    }
}

impl ThreatSource for PatternMap {
    fn fours(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Option<Move>)> {
        self.four_threats(board, stone, split)
    }

    fn threes(
        &self,
        board: &(impl BoardView + ?Sized),
        stone: Stone,
        split: bool,
    ) -> Vec<(Move, Vec<Move>)> {
        self.three_threats(board, stone, split)
    }

    fn unblockable_defences(
        &self,
        state: &mut SearchState,
        attacker: Stone,
        split: bool,
    ) -> Vec<Move> {
        self.unblockable_four_defences(state, attacker, split)
    }
}

/// [`attack_cells`] with the threats of `source`.
fn attacks_from(
    source: &impl ThreatSource,
    board: &(impl BoardView + ?Sized),
    attacker: Stone,
    space: &ThreatSpace,
) -> Vec<Move> {
    let mut cells = Vec::new();
    if space.fours {
        cells.extend(
            source
                .fours(board, attacker, space.split_fours)
                .into_iter()
                .map(|(mv, _)| mv),
        );
    }
    if space.threes {
        cells.extend(
            source
                .threes(board, attacker, space.split_threes)
                .into_iter()
                .map(|(mv, _)| mv),
        );
    }
    cells
}

/// The cells after which `attacker` no longer has a move that makes an
/// unblockable four (Python's `_unblockable_four_defences`, JIT
/// `unblockable_four_defences_grid`), in row-major order; empty when it
/// has none now.
///
/// Only the radius-2 cells on a line through an unblockable cell, within
/// four of it, are tried, and only the cells unblockable now are checked
/// again: a defender's stone never makes a new one. `state` is restored.
#[must_use]
pub fn unblockable_four_defences(
    state: &mut SearchState,
    attacker: Stone,
    split: bool,
) -> Vec<Move> {
    let Some(defender) = attacker.opponent() else {
        return Vec::new();
    };
    let candidates: Vec<Move> = scan_cells(state).collect();
    let threats: Vec<Move> = candidates
        .iter()
        .copied()
        .filter(|&mv| is_unblockable_four_at(state, mv, attacker, split))
        .collect();
    if threats.is_empty() {
        return Vec::new();
    }
    let near = |mv: Move| {
        threats.iter().any(|t| {
            let dr = i32::from(mv.row) - i32::from(t.row);
            let dc = i32::from(mv.col) - i32::from(t.col);
            (dr == 0 || dc == 0 || dr == dc || dr == -dc) && dr.abs().max(dc.abs()) <= 4
        })
    };
    candidates
        .into_iter()
        .filter(|&mv| near(mv))
        .filter(|&mv| {
            with_move(state, mv, defender, |state| {
                !threats.iter().any(|&t| {
                    state.at(t) == Some(Stone::Empty)
                        && is_unblockable_four_at(state, t, attacker, split)
                })
            })
        })
        .collect()
}

/// The defender's replies at an AND node (Python's `_pns_defence_cells`),
/// sorted row-major, empty cells only. Each kind is included when its
/// `space` field is on:
///
/// 1. the forced block of each attacker four, or the attack cell of an
///    unblockable one (`block_fours`);
/// 2. the cells that stop each attacker three (`block_threes`);
/// 3. the defender's own fours (`counter_fours`, `split_counter_fours`);
/// 4. the defender's own threes (`counter_threes`, `split_counter_threes`);
/// 5. the cells that defuse an unblockable four
///    (`unblockable_four_defences`, see [`unblockable_four_defences`]).
///
/// The attacker's threats are read with the space's attack fields. `state`
/// is restored.
///
/// # Errors
///
/// [`SearchTimeout`] when the budget has run out before step 5.
pub fn pns_defence_cells(
    state: &mut SearchState,
    attacker: Stone,
    space: &ThreatSpace,
    budget: &SearchBudget<'_>,
) -> Result<Vec<Move>, SearchTimeout> {
    defences_from(&FullScan, state, attacker, space, budget)
}

/// [`pns_defence_cells`] with the threats of `source`.
fn defences_from(
    source: &impl ThreatSource,
    state: &mut SearchState,
    attacker: Stone,
    space: &ThreatSpace,
    budget: &SearchBudget<'_>,
) -> Result<Vec<Move>, SearchTimeout> {
    let Some(defender) = attacker.opponent() else {
        return Ok(Vec::new());
    };
    let mut cells: HashSet<Move> = HashSet::new();
    if space.block_fours {
        for (attack, block) in source.fours(state, attacker, space.split_fours) {
            cells.insert(block.unwrap_or(attack));
        }
    }
    if space.block_threes {
        for (_, defences) in source.threes(state, attacker, space.split_threes) {
            cells.extend(defences);
        }
    }
    if space.counter_fours {
        for (attack, _) in source.fours(state, defender, space.split_counter_fours) {
            cells.insert(attack);
        }
    }
    if space.counter_threes {
        for (attack, _) in source.threes(state, defender, space.split_counter_threes) {
            cells.insert(attack);
        }
    }
    if space.unblockable_four_defences {
        budget.checkpoint()?;
        cells.extend(source.unblockable_defences(state, attacker, space.split_fours));
    }
    let mut cells: Vec<Move> = cells
        .into_iter()
        .filter(|&mv| state.at(mv) == Some(Stone::Empty))
        .collect();
    cells.sort_unstable();
    Ok(cells)
}

/// One search: the arena, the position table and what every expansion
/// needs.
struct Search<'s, 'b> {
    nodes: Vec<Node>,
    table: HashMap<u64, NodeId>,
    attacker: Stone,
    defender: Stone,
    space: &'s ThreatSpace,
    vcf_depth: u32,
    budget: SearchBudget<'b>,
    /// The threats of the position at the end of the replayed path. The
    /// children linked by an expansion are not played on it.
    map: PatternMap,
}

impl Search<'_, '_> {
    /// Python's `_child_at`: the node of the current position, created as
    /// `kind` if new; `(node, is_new)`.
    fn child_at(&mut self, state: &SearchState, kind: Kind) -> (NodeId, bool) {
        let key = state.zobrist();
        if let Some(&id) = self.table.get(&key) {
            return (id, false);
        }
        let id = self.nodes.len();
        self.nodes.push(Node::new(kind));
        self.table.insert(key, id);
        (id, true)
    }

    /// Python's `_evaluate_leaf`: solved only by an immediate five of the
    /// side to move at the node (`wins`), else 1/1.
    fn evaluate_leaf(&mut self, id: NodeId, wins: bool) {
        let node = &mut self.nodes[id];
        if wins {
            node.mark(node.kind == Kind::Or);
        } else {
            (node.proof, node.disproof) = (1, 1);
        }
    }

    /// Whether `stone` has a move that makes five after the last move
    /// of `state`, which is not yet on the map.
    fn wins_after_last(&mut self, state: &SearchState, stone: Stone) -> bool {
        let last = state.last_move();
        if let Some((mv, played)) = last {
            self.map.play(mv, played);
        }
        let wins = self.map.winning_move(state, stone).is_some();
        if let Some((mv, played)) = last {
            self.map.undo(mv, played);
        }
        wins
    }

    fn link(&mut self, id: NodeId, mv: Move, child: NodeId) {
        self.nodes[id].edges.push((mv, child));
    }

    /// Python's `_update_ancestors`: the node's numbers from its children,
    /// and the edge to the best child (the first on ties).
    fn update(&mut self, id: NodeId) {
        let node = &self.nodes[id];
        if node.edges.is_empty() {
            return;
        }
        let (mut best, mut best_value, mut sum) = (0, u64::MAX, 0_u64);
        for (index, &(_, child)) in node.edges.iter().enumerate() {
            let child = &self.nodes[child];
            let (value, summed) = match node.kind {
                Kind::Or => (child.proof, child.disproof),
                Kind::And => (child.disproof, child.proof),
            };
            if value < best_value {
                (best, best_value) = (index, value);
            }
            sum = sum.saturating_add(summed);
        }
        let node = &mut self.nodes[id];
        match node.kind {
            Kind::Or => (node.proof, node.disproof) = (best_value, sum.min(INF)),
            Kind::And => (node.proof, node.disproof) = (sum.min(INF), best_value),
        }
        node.best = best;
    }

    /// Python's `_select_mpn`: the most-proving leaf from the root along
    /// the cached best edges; the nodes and moves of the path.
    fn select(&self) -> (Vec<NodeId>, Vec<Move>) {
        let mut path = vec![0];
        let mut moves = Vec::new();
        let mut current = 0;
        loop {
            let node = &self.nodes[current];
            let Some(&(mv, child)) = node.edges.get(node.best).filter(|_| node.expanded) else {
                break;
            };
            moves.push(mv);
            path.push(child);
            current = child;
        }
        (path, moves)
    }

    /// Python's `_expand`: the node's children; the number of new nodes.
    /// `state` is at the node and is restored.
    fn expand(
        &mut self,
        id: NodeId,
        state: &mut SearchState,
        check_root_counterattacks: bool,
    ) -> Result<usize, SearchTimeout> {
        self.nodes[id].expanded = true;
        match self.nodes[id].kind {
            Kind::Or => self.expand_or(id, state, check_root_counterattacks),
            Kind::And => self.expand_and(id, state),
        }
    }

    fn expand_or(
        &mut self,
        id: NodeId,
        state: &mut SearchState,
        check_root_counterattacks: bool,
    ) -> Result<usize, SearchTimeout> {
        let (attacker, defender) = (self.attacker, self.defender);
        if self.map.winning_move(state, attacker).is_some() {
            self.nodes[id].mark(true);
            return Ok(0);
        }
        // The defender threatens five: the attacker must block.
        if let Some(block) = self.map.winning_move(state, defender) {
            let mut created = 0;
            if state.at(block) == Some(Stone::Empty) {
                with_move(state, block, attacker, |state| {
                    let (child, is_new) = self.child_at(state, Kind::And);
                    if is_new {
                        created += 1;
                        let wins = self.wins_after_last(state, defender);
                        self.evaluate_leaf(child, wins);
                    }
                    self.link(id, block, child);
                });
            } else {
                self.nodes[id].mark(false);
            }
            self.update(id);
            return Ok(created);
        }
        let attacks = match self.root_breakers(state, check_root_counterattacks)? {
            Some(breakers) => breakers,
            None => attacks_from(&self.map, state, attacker, self.space),
        };
        let mut created = 0;
        let mut seen = HashSet::new();
        for attack in attacks {
            self.budget.checkpoint()?;
            if !seen.insert(attack) {
                continue;
            }
            let won = with_move(state, attack, attacker, |state| {
                let (child, is_new) = self.child_at(state, Kind::And);
                created += usize::from(is_new);
                let five = check_win(state, attack);
                if five {
                    self.nodes[child].mark(true);
                }
                // Otherwise the defender cannot win first (no defender five
                // here, and the attacker's stone cannot make one): a new
                // child keeps 1/1.
                self.link(id, attack, child);
                five
            });
            if won {
                self.update(id);
                return Ok(created);
            }
        }
        if self.nodes[id].edges.is_empty() {
            self.nodes[id].mark(false);
        }
        self.update(id);
        Ok(created)
    }

    /// With `check_root_counterattacks` and a defender VCF, the moves that
    /// break it, those leaving the attacker the most attack cells first;
    /// else `None`.
    fn root_breakers(
        &mut self,
        state: &mut SearchState,
        check_root_counterattacks: bool,
    ) -> Result<Option<Vec<Move>>, SearchTimeout> {
        if !check_root_counterattacks || self.vcf_depth == 0 {
            return Ok(None);
        }
        // The VCF searches play on the state: it has the map meanwhile.
        state.return_map(mem::take(&mut self.map));
        let breakers = self.ranked_breakers(state);
        self.map = state.take_map();
        breakers
    }

    /// [`root_breakers`](Self::root_breakers) on a state that has the map.
    fn ranked_breakers(&self, state: &mut SearchState) -> Result<Option<Vec<Move>>, SearchTimeout> {
        let defender_space = defender_vcf_space(self.space);
        if !defender_space.fours {
            return Ok(None);
        }
        let mut threats = ThreatSearch::new(self.budget);
        if threats
            .vcf(state, self.defender, self.vcf_depth, &defender_space)?
            .is_none()
        {
            return Ok(None);
        }
        let candidates = candidates::radius(state, 2);
        let breakers = threats
            .classify_vcf_breakers(
                state,
                &candidates,
                self.attacker,
                self.vcf_depth,
                &defender_space,
            )
            .map_err(|_| SearchTimeout)?
            .all;
        let mut ranked = Vec::with_capacity(breakers.len());
        for mv in breakers {
            self.budget.checkpoint()?;
            let priority = with_move(state, mv, self.attacker, |state| {
                attack_cells(state, self.attacker, self.space).len()
            });
            ranked.push((Reverse(priority), mv));
        }
        ranked.sort_unstable();
        Ok(Some(ranked.into_iter().map(|(_, mv)| mv).collect()))
    }

    fn expand_and(&mut self, id: NodeId, state: &mut SearchState) -> Result<usize, SearchTimeout> {
        let (attacker, defender) = (self.attacker, self.defender);
        // The attacker threatens five: the defender must block, unless it
        // has two such cells.
        if let Some(block) = self.map.winning_move(state, attacker) {
            let created = with_move(state, block, defender, |state| {
                if self.wins_after_last(state, attacker) {
                    self.nodes[id].mark(true);
                    return 0;
                }
                let (child, is_new) = self.child_at(state, Kind::Or);
                if check_win(state, block) {
                    // The block makes five for the defender.
                    self.nodes[child].mark(false);
                }
                self.link(id, block, child);
                self.update(id);
                usize::from(is_new)
            });
            return Ok(created);
        }
        let mut defences = defences_from(&self.map, state, attacker, self.space, &self.budget)?;
        if defences.is_empty() {
            // A quiet reply can still refute the attack: try them all.
            let size = u8::try_from(state.size()).expect("boards are at most 25 cells wide");
            defences = (0..size)
                .flat_map(|row| (0..size).map(move |col| Move::new(row, col)))
                .filter(|&mv| state.at(mv) == Some(Stone::Empty))
                .collect();
            if defences.is_empty() {
                self.nodes[id].mark(false);
                return Ok(0);
            }
        }
        let mut created = 0;
        for defence in defences {
            self.budget.checkpoint()?;
            let refuted = with_move(state, defence, defender, |state| {
                let (child, is_new) = self.child_at(state, Kind::Or);
                created += usize::from(is_new);
                let five = check_win(state, defence);
                if five {
                    self.nodes[child].mark(false);
                }
                // Otherwise no attacker five appeared: a new child keeps 1/1.
                self.link(id, defence, child);
                five
            });
            if refuted {
                self.update(id);
                return Ok(created);
            }
        }
        self.update(id);
        Ok(created)
    }

    /// Python's main loop after the root checks. `state` is at the root
    /// position on entry; the caller restores it.
    fn run(&mut self, state: &mut SearchState, limits: &PnsLimits) -> Result<(), SearchTimeout> {
        let mut nodes_created = 1;
        // Every iteration creates a node or repairs a stale path; the bound
        // only guarantees termination.
        let mut iterations_left = limits.max_nodes.saturating_mul(4);
        let mut previous: Vec<Move> = Vec::new();
        while self.nodes[0].proof != 0
            && self.nodes[0].disproof != 0
            && nodes_created < limits.max_nodes
            && iterations_left > 0
        {
            iterations_left -= 1;
            if self.budget.expired() {
                break;
            }
            let (path, moves) = self.select();
            // Keep the prefix shared with the previous path on the state.
            let common = previous
                .iter()
                .zip(&moves)
                .take_while(|(old, new)| old == new)
                .count();
            for _ in common..previous.len() {
                if let Some((mv, stone)) = state.unmake() {
                    self.map.undo(mv, stone);
                }
            }
            for (depth, &mv) in moves.iter().enumerate().skip(common) {
                let stone = if depth % 2 == 1 {
                    self.defender
                } else {
                    self.attacker
                };
                state
                    .make(mv, stone)
                    .expect("an edge replays onto the position it was made in");
                self.map.play(mv, stone);
            }
            previous = moves;
            let leaf = *path.last().unwrap_or(&0);
            // A stale path can end at a leaf already solved through another
            // move order. Expanding it would overwrite its result; the update
            // below passes the result on to the ancestors.
            let node = &self.nodes[leaf];
            if !node.expanded && node.proof != 0 && node.disproof != 0 {
                nodes_created +=
                    self.expand(leaf, state, limits.check_root_counterattacks && leaf == 0)?;
            }
            self.budget.checkpoint()?;
            for &id in path.iter().rev() {
                if self.nodes[id].expanded {
                    self.update(id);
                }
            }
        }
        Ok(())
    }

    /// Searches from the root; `state` and the map are restored.
    fn status(&mut self, state: &mut SearchState, limits: &PnsLimits) -> PnsStatus {
        let win = self.map.winning_move(state, self.attacker);
        self.evaluate_leaf(0, win.is_some());
        if self.budget.expired() {
            return PnsStatus::Unknown;
        }
        if self.nodes[0].proof == 0 {
            return win.map_or(PnsStatus::Unknown, PnsStatus::Proved);
        }
        if self.nodes[0].disproof == 0 {
            return PnsStatus::Disproved;
        }
        let entry_ply = state.ply();
        let outcome = self.run(state, limits);
        while state.ply() > entry_ply
            && let Some((mv, stone)) = state.unmake()
        {
            self.map.undo(mv, stone);
        }
        if outcome.is_err() {
            // The graph is incomplete: no number in it is a result.
            return PnsStatus::Unknown;
        }
        let root = &self.nodes[0];
        if root.proof == 0
            && let Some(&(mv, _)) = root
                .edges
                .iter()
                .find(|&&(_, child)| self.nodes[child].proof == 0)
        {
            return PnsStatus::Proved(mv);
        }
        if root.disproof == 0 {
            return PnsStatus::Disproved;
        }
        PnsStatus::Unknown
    }
}

/// Proof-number search for a forced win of `stone` by threats (Python's
/// `pns_threat_status`).
///
/// The search runs on `budget.child(limits.max_time_s)`; on a counting
/// clock it reads the clock where Python does. `limits.max_nodes` counts
/// distinct positions, the root included. `space` chooses the attacker's
/// threats and the defender's replies. With
/// `limits.check_root_counterattacks`, if the defender has a VCF (searched
/// `limits.vcf_depth` deep in the space as the defender sees it), the
/// root's children are the moves that break it.
///
/// Returns [`PnsStatus::Proved`] with the first winning move,
/// [`PnsStatus::Disproved`] when no win exists in the threat space, or
/// [`PnsStatus::Unknown`] when a limit or the time ran out first. `state`
/// is the position, any side to move; it is restored. [`Stone::Empty`]
/// as the attacker gives [`PnsStatus::Unknown`].
///
/// The time limit applies only on a budget with a moving clock (see
/// [`PnsLimits::max_time_s`]); with [`SearchBudget::UNLIMITED`] and a
/// positive `max_time_s` only `limits.max_nodes` stops the search.
///
/// # Examples
///
/// ```
/// use gomoku_brain::SearchState;
/// use gomoku_brain::pns::{PnsLimits, PnsStatus, pns_threat_status};
/// use gomoku_brain::search_budget::SearchBudget;
/// use gomoku_brain::threat_space::ThreatSpace;
/// use gomoku_core::{Board, Move, Stone};
///
/// // Black's open three on row 7 wins: an open four at (7, 4).
/// let board = (5..8).fold(Board::new(15).unwrap(), |b, col| {
///     b.place_stone(Move::new(7, col), Stone::Black).unwrap()
/// });
/// let mut state = SearchState::from_board(&board, Stone::Black);
/// let space = ThreatSpace::default();
/// let limits = PnsLimits::default();
/// let status = pns_threat_status(&mut state, Stone::Black, &limits, &space, SearchBudget::UNLIMITED);
/// assert_eq!(status, PnsStatus::Proved(Move::new(7, 4)));
/// ```
#[must_use]
pub fn pns_threat_status(
    state: &mut SearchState,
    stone: Stone,
    limits: &PnsLimits,
    space: &ThreatSpace,
    budget: SearchBudget<'_>,
) -> PnsStatus {
    let Some(defender) = stone.opponent() else {
        return PnsStatus::Unknown;
    };
    let own_budget = budget.child(limits.max_time_s);
    if own_budget.expired() {
        return PnsStatus::Unknown;
    }
    let mut search = Search {
        nodes: vec![Node::new(Kind::Or)],
        table: HashMap::from([(state.zobrist(), 0)]),
        attacker: stone,
        defender,
        space,
        vcf_depth: limits.vcf_depth,
        budget: own_budget,
        map: state.take_map(),
    };
    let status = search.status(state, limits);
    state.return_map(search.map);
    status
}

/// The first move of a forced win for `stone` by threats, or `None` for
/// "no win" and "out of budget" alike (Python's `pns_threat_search`); see
/// [`pns_threat_status`].
#[must_use]
pub fn pns_threat_search(
    state: &mut SearchState,
    stone: Stone,
    limits: &PnsLimits,
    space: &ThreatSpace,
    budget: SearchBudget<'_>,
) -> Option<Move> {
    pns_threat_status(state, stone, limits, space, budget).proved_move()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gomoku_core::Board;

    use super::*;
    use crate::threat_space::DEFAULT_THREAT_SPACE;

    const DEFAULT: ThreatSpace = DEFAULT_THREAT_SPACE;

    /// A state from `(row, col, stone code)` moves, as in the fixtures,
    /// with the side to move after them.
    fn state(size: usize, moves: &[(u8, u8, u8)]) -> SearchState {
        let board = moves
            .iter()
            .fold(Board::new(size).expect("valid size"), |b, &(r, c, s)| {
                let stone = Stone::from_code(u64::from(s)).expect("stone code");
                b.place_stone(Move::new(r, c), stone).expect("empty cell")
            });
        let to_move = if moves.len().is_multiple_of(2) {
            Stone::Black
        } else {
            Stone::White
        };
        SearchState::from_board(&board, to_move)
    }

    fn limits(max_nodes: usize) -> PnsLimits {
        PnsLimits {
            max_nodes,
            ..PnsLimits::default()
        }
    }

    fn status(s: &mut SearchState, stone: Stone, limits: &PnsLimits) -> PnsStatus {
        let before = s.clone();
        let found = pns_threat_status(s, stone, limits, &DEFAULT, SearchBudget::UNLIMITED);
        assert_eq!(*s, before, "state restored");
        found
    }

    /// Fixture position "walk seed13 s9 #1 n17" (9x9): White wins by three
    /// fours (Python: proved at 100 nodes, unknown at 10).
    const FOURS_WIN: [(u8, u8, u8); 17] = [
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

    /// Fixture position "game 4 n8" (9x9): White wins by a three and has no
    /// VCF; Black has no win (Python: disproved at 2 nodes).
    const THREE_WIN: [(u8, u8, u8); 8] = [
        (4, 4, 1),
        (3, 3, 2),
        (3, 5, 1),
        (5, 3, 2),
        (3, 4, 1),
        (5, 4, 2),
        (5, 5, 1),
        (4, 5, 2),
    ];

    /// Fixture position "game 8 n9" (15x15): White to move, Black has a
    /// VCF. White's threats win with (4, 8) when the VCF is ignored; with
    /// the root check the breakers are tried, most attack cells first, and
    /// (8, 4) wins.
    const BREAKER_WIN: [(u8, u8, u8); 9] = [
        (7, 7, 1),
        (6, 6, 2),
        (6, 8, 1),
        (8, 6, 2),
        (7, 6, 1),
        (7, 5, 2),
        (7, 8, 1),
        (5, 7, 2),
        (8, 8, 1),
    ];

    /// Fixture position "game 0 n9" (9x9): Black wins at 1,000 nodes, White's
    /// search stays unknown at 10,000.
    const COUNTERED: [(u8, u8, u8); 9] = [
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

    #[test]
    fn an_open_four_is_proved_at_the_root() {
        let moves: Vec<_> = (4..8).map(|c| (7, c, 1)).collect();
        let mut s = state(
            15,
            &[&moves[..], &[(0, 0, 2), (0, 2, 2), (0, 4, 2)]].concat(),
        );
        // White is to move; the attacker is a parameter, so search for Black.
        assert_eq!(
            status(&mut s, Stone::Black, &limits(10)),
            PnsStatus::Proved(Move::new(7, 3))
        );
    }

    #[test]
    fn fours_win_needs_the_nodes() {
        let mut s = state(9, &FOURS_WIN);
        assert_eq!(
            status(&mut s, Stone::White, &limits(10)),
            PnsStatus::Unknown
        );
        assert_eq!(
            status(&mut s, Stone::White, &limits(100)),
            PnsStatus::Proved(Move::new(6, 2))
        );
    }

    #[test]
    fn a_three_wins_and_the_other_side_is_disproved() {
        let mut s = state(9, &THREE_WIN);
        assert_eq!(
            status(&mut s, Stone::White, &limits(1_000)),
            PnsStatus::Proved(Move::new(6, 3))
        );
        assert_eq!(
            status(&mut s, Stone::White, &limits(10)),
            PnsStatus::Unknown
        );
        assert_eq!(
            status(&mut s, Stone::Black, &limits(2)),
            PnsStatus::Disproved
        );
        assert_eq!(status(&mut s, Stone::Empty, &limits(2)), PnsStatus::Unknown);
    }

    #[test]
    fn the_root_counterattack_check_plays_only_breakers() {
        let mut s = state(15, &BREAKER_WIN);
        let their_space = defender_vcf_space(&DEFAULT);
        let black_vcf = ThreatSearch::new(SearchBudget::UNLIMITED)
            .vcf(&mut s, Stone::Black, 20, &their_space)
            .expect("an unlimited budget does not run out");
        assert!(black_vcf.is_some(), "Black has a VCF");
        let plain = limits(1_000);
        assert_eq!(
            status(&mut s, Stone::White, &plain),
            PnsStatus::Proved(Move::new(4, 8))
        );
        let checked = PnsLimits {
            check_root_counterattacks: true,
            ..plain
        };
        assert_eq!(
            status(&mut s, Stone::White, &checked),
            PnsStatus::Proved(Move::new(8, 4))
        );
        let candidates = candidates::radius(&s, 2);
        let breakers = ThreatSearch::new(SearchBudget::UNLIMITED)
            .classify_vcf_breakers(&mut s, &candidates, Stone::White, 20, &their_space)
            .expect("an unlimited budget does not run out")
            .all;
        // Both moves break Black's VCF; (8, 4) leaves White more attack
        // cells, so it is tried, and proved, first.
        assert!(breakers.contains(&Move::new(8, 4)) && breakers.contains(&Move::new(4, 8)));
        let attacks_after = |s: &mut SearchState, mv: Move| {
            with_move(s, mv, Stone::White, |s| {
                attack_cells(s, Stone::White, &DEFAULT).len()
            })
        };
        assert!(attacks_after(&mut s, Move::new(8, 4)) > attacks_after(&mut s, Move::new(4, 8)));
    }

    #[test]
    fn transpositions_share_one_node() {
        // White's unresolved search in "game 0 n9" reaches positions by
        // several move orders.
        let mut s = state(9, &COUNTERED);
        let (attacker, defender) = (Stone::White, Stone::Black);
        let mut search = Search {
            nodes: vec![Node::new(Kind::Or)],
            table: HashMap::from([(s.zobrist(), 0)]),
            attacker,
            defender,
            space: &DEFAULT,
            vcf_depth: 20,
            budget: SearchBudget::UNLIMITED,
            map: PatternMap::new(&s),
        };
        search.evaluate_leaf(0, false);
        let before = s.clone();
        search
            .run(&mut s, &limits(1_000))
            .expect("an unlimited budget does not run out");
        while s.ply() > before.ply() {
            s.unmake();
        }
        assert_eq!(s, before);
        assert_eq!(
            search.table.len(),
            search.nodes.len(),
            "one node per position"
        );
        let mut parents = vec![0_usize; search.nodes.len()];
        for node in &search.nodes {
            for &(_, child) in &node.edges {
                parents[child] += 1;
            }
        }
        let shared = parents.iter().filter(|&&count| count >= 2).count();
        assert!(shared > 0, "some position is reached by two move orders");
    }

    #[test]
    fn defender_space_swaps_attack_and_counter_fours() {
        let space = ThreatSpace {
            fours: true,
            split_fours: false,
            counter_fours: false,
            split_counter_fours: true,
            ..DEFAULT
        };
        let seen = defender_vcf_space(&space);
        assert!(!seen.fours && seen.split_fours && seen.counter_fours && !seen.split_counter_fours);
        assert!(!seen.threes && !seen.split_threes);
        assert_eq!(seen.block_fours, space.block_fours);
    }

    #[test]
    fn unblockable_four_defences_cover_both_ends_of_an_open_three() {
        // Black's open three on row 7 threatens open fours at (7, 4) and
        // (7, 8); the cells that stop both: the two ends and the far cells.
        let mut s = state(15, &[(7, 5, 1), (7, 6, 1), (7, 7, 1), (0, 0, 2), (0, 2, 2)]);
        let before = s.clone();
        let defences = unblockable_four_defences(&mut s, Stone::Black, true);
        assert_eq!(s, before);
        assert!(defences.contains(&Move::new(7, 4)) && defences.contains(&Move::new(7, 8)));
        assert!(defences.is_sorted());
        assert_eq!(
            unblockable_four_defences(&mut s, Stone::White, true),
            vec![]
        );
        let cells = pns_defence_cells(&mut s, Stone::Black, &DEFAULT, &SearchBudget::UNLIMITED)
            .expect("unlimited");
        assert!(defences.iter().all(|d| cells.contains(d)));
        assert!(cells.is_sorted());
    }

    #[test]
    fn a_timeout_at_every_clock_read_restores_the_state() {
        for (size, moves, stone, counter) in [
            (9, &THREE_WIN[..], Stone::White, false),
            (9, &FOURS_WIN[..], Stone::White, false),
            (15, &BREAKER_WIN[..], Stone::White, true),
        ] {
            let start = state(size, moves);
            let reads = Cell::new(0_u32);
            let clock = || {
                reads.set(reads.get() + 1);
                f64::from(reads.get())
            };
            let limits = PnsLimits {
                max_nodes: 1_000,
                max_time_s: 1e9,
                vcf_depth: 20,
                check_root_counterattacks: counter,
            };
            let mut s = start.clone();
            let full = pns_threat_status(
                &mut s,
                stone,
                &limits,
                &DEFAULT,
                SearchBudget::start(1e9, &clock),
            );
            assert!(matches!(full, PnsStatus::Proved(_)));
            let total = reads.get();
            for limit in 1..total {
                reads.set(0);
                let budget = SearchBudget::start(f64::from(limit), &clock);
                let found = pns_threat_status(&mut s, stone, &limits, &DEFAULT, budget);
                assert_eq!(found, PnsStatus::Unknown, "deadline after {limit} reads");
                assert_eq!(s, start, "state restored after a timeout at read {limit}");
            }
        }
    }
}

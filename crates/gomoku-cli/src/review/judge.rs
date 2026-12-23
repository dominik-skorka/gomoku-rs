//! Finding and classifying blunders (Python's `review_game`, `_classify`,
//! `_unconverted_wins` and `_escalate`).
//!
//! The judge asks an [`Oracle`] for verdicts and an engine ([`Retry`]) for
//! retries. [`EngineOracle`] and [`EngineSlot`] answer from worker
//! processes; the parity test answers from Python's recorded replies.
//! Both build their requests with the same functions
//! ([`status_request`], [`settings_request`], [`retry_request`]), so the
//! recorded requests also pin Python's request shape.

use std::collections::HashMap;
use std::time::Duration;

use gomoku_core::Stone;
use serde_json::{Map, Value as Json};

use super::rules::{
    Cell, Overrides, cell_name, claims_win, describe, escalations, five_cells, nearby, opponent,
    plays_win, stone_at,
};
use super::{Answer, Attempt, Blunder, GameReview, Grade, Kind, Status};
use crate::engine::client::{Engine, EngineError, Thought, cells};
use crate::engine::protocol::{Request, SettingsReply, StatusReply};
use crate::match_cmd::game::{GameRecord, Side};

/// The oracle's budgets (Python's `OracleConfig`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OracleConfig {
    /// Node limit of a verdict.
    pub nodes: u64,
    /// Time limit of a verdict in seconds.
    pub time_s: f64,
    /// Node limit per candidate of the saving-move search (a DISPROVED
    /// result is exact whatever the budget).
    pub screen_nodes: u64,
    /// Time limit per candidate of the saving-move search.
    pub screen_time_s: f64,
    /// Candidates tried by the saving-move search.
    pub screen_moves: usize,
}

impl Default for OracleConfig {
    fn default() -> Self {
        Self {
            nodes: 200_000,
            time_s: 30.0,
            screen_nodes: 20_000,
            screen_time_s: 3.0,
            screen_moves: 40,
        }
    }
}

/// Something that judges positions: an oracle worker, or recorded
/// answers.
pub trait Oracle {
    /// The budgets.
    fn config(&self) -> &OracleConfig;

    /// The verdict for the side to move after `moves`, or for `stone`;
    /// `screen` asks with the screening budget.
    ///
    /// # Errors
    ///
    /// The oracle failed.
    fn status(
        &mut self,
        moves: &[Cell],
        stone: Option<Stone>,
        screen: bool,
    ) -> Result<Answer, EngineError>;
}

/// Something that plays a blunder position again: an engine slot, or
/// recorded answers.
pub trait Retry {
    /// The brain type and its resolved settings.
    ///
    /// # Errors
    ///
    /// The engine failed.
    fn settings(&mut self) -> Result<(String, Map<String, Json>), EngineError>;

    /// The move after `moves` with `overrides` merged into the settings,
    /// with its decision path; `None` when the engine failed or timed out
    /// within `timeout` (it is then restarted).
    ///
    /// # Errors
    ///
    /// The engine could not be restarted.
    fn retry(
        &mut self,
        moves: &[Cell],
        overrides: &Map<String, Json>,
        timeout: Duration,
    ) -> Result<Option<Thought>, EngineError>;
}

fn moves_of(moves: &[Cell]) -> Vec<gomoku_core::Move> {
    moves
        .iter()
        .map(|&(r, c)| gomoku_core::Move::new(r, c))
        .collect()
}

/// The `status` request of an oracle query.
#[must_use]
pub fn status_request(
    moves: &[Cell],
    stone: Option<Stone>,
    screen: bool,
    config: &OracleConfig,
    brain_space: bool,
) -> Request {
    Request {
        op: Some("status".to_owned()),
        moves: Some(cells(&moves_of(moves))),
        nodes: Some(if screen {
            config.screen_nodes
        } else {
            config.nodes
        }),
        time_s: Some(if screen {
            config.screen_time_s
        } else {
            config.time_s
        }),
        stone: stone.map(Stone::code),
        space: brain_space.then(|| "brain".to_owned()),
        ..Request::default()
    }
}

/// The `settings` request.
#[must_use]
pub fn settings_request() -> Request {
    Request {
        op: Some("settings".to_owned()),
        ..Request::default()
    }
}

/// The move request of an escalation retry.
#[must_use]
pub fn retry_request(moves: &[Cell], overrides: &Map<String, Json>) -> Request {
    Request {
        moves: Some(cells(&moves_of(moves))),
        overrides: Some(overrides.clone()),
        diagnostics: true,
        ..Request::default()
    }
}

/// A `status` reply as an [`Answer`].
///
/// # Errors
///
/// The reply is not a status.
pub fn parse_status(reply: Map<String, Json>) -> Result<Answer, ReplyError> {
    let reply: StatusReply = serde_json::from_value(Json::Object(reply))?;
    let status = Status::parse(&reply.status).ok_or(ReplyError::UnknownStatus(reply.status))?;
    Ok((status, reply.mv.map(|[r, c]| (r, c))))
}

/// Why an oracle or engine reply could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReplyError {
    /// The reply does not have the expected fields.
    #[error(transparent)]
    Shape(#[from] serde_json::Error),
    /// The status is not one of Python's.
    #[error("unknown status {0:?}")]
    UnknownStatus(String),
}

/// A `settings` reply as `(type, settings)`.
///
/// # Errors
///
/// The reply is not a settings table.
pub fn parse_settings(reply: Map<String, Json>) -> Result<(String, Map<String, Json>), ReplyError> {
    let reply: SettingsReply = serde_json::from_value(Json::Object(reply))?;
    Ok((reply.brain_type, reply.settings))
}

/// An oracle in a worker process (Python's `_Oracle`). With
/// `brain_space`, it searches in the engine's own threat space: the
/// second oracle, judging B in the space B plays in.
pub struct EngineOracle<'e> {
    engine: &'e mut Engine,
    config: OracleConfig,
    brain_space: bool,
}

impl<'e> EngineOracle<'e> {
    /// An oracle asking `engine`.
    pub fn new(engine: &'e mut Engine, config: OracleConfig, brain_space: bool) -> Self {
        Self {
            engine,
            config,
            brain_space,
        }
    }
}

impl Oracle for EngineOracle<'_> {
    fn config(&self) -> &OracleConfig {
        &self.config
    }

    fn status(
        &mut self,
        moves: &[Cell],
        stone: Option<Stone>,
        screen: bool,
    ) -> Result<Answer, EngineError> {
        let request = status_request(moves, stone, screen, &self.config, self.brain_space);
        let time_s = request.time_s.unwrap_or(self.config.time_s);
        let timeout =
            Duration::try_from_secs_f64(time_s * 4.0 + 60.0).unwrap_or(Duration::from_secs(60));
        let reply = self.engine.query(&request, Some(timeout))?;
        parse_status(reply).map_err(|e| self.engine.protocol_error(&e.to_string()))
    }
}

/// Starts an engine.
pub type Factory = Box<dyn Fn() -> Result<Engine, EngineError>>;

/// An engine that is restarted when a retry fails or times out (Python's
/// `_EngineSlot`).
pub struct EngineSlot {
    factory: Factory,
    /// The running engine.
    pub engine: Engine,
    settings: Option<(String, Map<String, Json>)>,
}

impl EngineSlot {
    /// Start an engine with `factory`.
    ///
    /// # Errors
    ///
    /// The engine did not start.
    pub fn new(factory: Factory) -> Result<Self, EngineError> {
        let engine = factory()?;
        Ok(Self {
            factory,
            engine,
            settings: None,
        })
    }
}

impl Retry for EngineSlot {
    fn settings(&mut self) -> Result<(String, Map<String, Json>), EngineError> {
        if let Some(settings) = &self.settings {
            return Ok(settings.clone());
        }
        let reply = self.engine.query(&settings_request(), None)?;
        let settings =
            parse_settings(reply).map_err(|e| self.engine.protocol_error(&e.to_string()))?;
        self.settings = Some(settings.clone());
        Ok(settings)
    }

    fn retry(
        &mut self,
        moves: &[Cell],
        overrides: &Map<String, Json>,
        timeout: Duration,
    ) -> Result<Option<Thought>, EngineError> {
        if let Ok(reply) = self
            .engine
            .query(&retry_request(moves, overrides), Some(timeout))
        {
            return self.engine.thought(reply).map(Some);
        }
        self.engine.close();
        self.engine = (self.factory)()?;
        Ok(None)
    }
}

/// Where a judge reads verdicts from: the game's statuses, or a second
/// oracle asked on demand (and remembered).
enum Verdicts {
    Fixed(Vec<Option<Answer>>),
    Lazy(HashMap<usize, Option<Answer>>),
}

/// One oracle's view of one game.
struct Judge<'a> {
    oracle: &'a mut dyn Oracle,
    verdicts: Verdicts,
    moves: &'a [Cell],
    opening_len: usize,
    won: bool,
    size: usize,
}

type Found = (Kind, Option<Cell>, String);

impl Judge<'_> {
    /// The verdict before move `ply`.
    fn entry_at(&mut self, ply: usize) -> Result<Option<Answer>, EngineError> {
        match &mut self.verdicts {
            Verdicts::Fixed(statuses) => Ok(ply
                .checked_sub(self.opening_len)
                .and_then(|k| statuses.get(k).copied().flatten())),
            Verdicts::Lazy(cache) => {
                if let Some(entry) = cache.get(&ply) {
                    return Ok(*entry);
                }
                let over = self.won && ply == self.moves.len();
                let entry = if over || ply > self.moves.len() {
                    None
                } else {
                    Some(self.oracle.status(&self.moves[..ply], None, false)?)
                };
                cache.insert(ply, entry);
                Ok(entry)
            }
        }
    }

    fn status_at(&mut self, ply: usize) -> Result<Option<Status>, EngineError> {
        Ok(self.entry_at(ply)?.map(|(status, _)| status))
    }

    /// `(kind, better move, detail)` if the move at `ply` is a blunder
    /// (Python's `_classify`).
    fn classify(&mut self, ply: usize, path: Option<&str>) -> Result<Option<Found>, EngineError> {
        let moves = self.moves;
        let stone = stone_at(ply);
        let played = moves[ply];
        if self.won && ply + 1 == moves.len() {
            return Ok(None);
        }
        let history = &moves[..ply];
        let (status, oracle_move) = self.entry_at(ply)?.unwrap_or((Status::Unknown, None));

        let ours = five_cells(history, stone, self.size);
        if let Some(&first) = ours.first() {
            let detail = format!("{} completed five", cell_name(Some(first)));
            return Ok(Some((Kind::MissedWin, Some(first), detail)));
        }
        let theirs = five_cells(history, opponent(stone), self.size);
        if theirs.len() == 1 && played != theirs[0] {
            let detail = format!(
                "the opponent completes five at {}",
                cell_name(Some(theirs[0]))
            );
            return Ok(Some((Kind::MissedBlock, Some(theirs[0]), detail)));
        }
        if !theirs.is_empty() {
            return Ok(None); // two or more fives threatened: already lost
        }

        let after_reply = self.status_at(ply + 2)?;
        let opponent_wins_next = self.won && ply + 2 == moves.len();
        if status == Status::Proved {
            if Some(played) == oracle_move && after_reply == Some(Status::Disproved) {
                let detail = format!(
                    "the oracle proved a win starting {}, it was played, and after the reply \
                     the oracle finds no win in its threat space",
                    cell_name(oracle_move)
                );
                return Ok(Some((Kind::UnsoundProof, None, detail)));
            }
            if opponent_wins_next || after_reply == Some(Status::Disproved) {
                let reason = if opponent_wins_next {
                    "opponent won on the reply"
                } else {
                    "no win in the searched space after the reply"
                };
                let detail = format!("forced win starting {}; {reason}", cell_name(oracle_move));
                return Ok(Some((Kind::MissedWin, oracle_move, detail)));
            }
            return Ok(None);
        }

        if claims_win(path) && status == Status::Disproved {
            let detail = format!(
                "the brain claimed a forced win ({}); no win in the oracle threat space",
                path.unwrap_or_default()
            );
            return Ok(Some((Kind::UnsoundProof, None, detail)));
        }

        if self.status_at(ply + 1)? == Some(Status::Proved)
            && let Some(saving) = self.find_saving_move(history, played, stone)?
        {
            let detail = format!(
                "the opponent then wins by force; no win in the searched space after {}",
                cell_name(Some(saving))
            );
            return Ok(Some((Kind::LosingMove, Some(saving), detail)));
        }
        Ok(None)
    }

    /// A scoped negative for the opponent, or `None` if none was found
    /// (Python's `_find_saving_move`).
    fn find_saving_move(
        &mut self,
        history: &[Cell],
        played: Cell,
        stone: Stone,
    ) -> Result<Option<Cell>, EngineError> {
        let (_, threat_move) = self.oracle.status(history, Some(opponent(stone)), false)?;
        let mut candidates: Vec<Cell> = nearby(history, self.size, 2)
            .into_iter()
            .filter(|&c| c != played)
            .collect();
        if let Some((tr, tc)) = threat_move {
            candidates.sort_by_key(|&(r, c)| (r.abs_diff(tr).max(c.abs_diff(tc)), (r, c)));
        }
        let limit = self.oracle.config().screen_moves;
        let mut position = history.to_vec();
        for &cell in candidates.iter().take(limit) {
            position.push(cell);
            let (status, _) = self.oracle.status(&position, None, true)?;
            position.pop();
            if status == Status::Disproved {
                return Ok(Some(cell));
            }
        }
        Ok(None)
    }
}

fn engine_at(record: &GameRecord, ply: usize) -> Side {
    if (stone_at(ply) == Stone::Black) == record.a_is_black {
        Side::A
    } else {
        Side::B
    }
}

fn path_at(record: &GameRecord, opening_len: usize, ply: usize) -> Option<&str> {
    ply.checked_sub(opening_len)
        .and_then(|k| record.paths.get(k))
        .and_then(Option::as_deref)
}

fn ms_at(record: &GameRecord, engine: Side, k: usize) -> f64 {
    let list = match engine {
        Side::A => &record.a_ms,
        Side::B => &record.b_ms,
    };
    // The engines alternate, each with its own think-time list.
    list.get(k / 2).copied().unwrap_or(0.0)
}

/// Find the blunders in `record` (Python's `review_game` up to the
/// escalation): the oracle's verdict before every ply from the end of the
/// opening, the four kinds found by comparing neighbouring verdicts, the
/// second oracle's view of each, then the unconverted claimed wins.
///
/// With `second`, each blunder is re-judged by it (the candidate's own
/// search); one the two oracles disagree on is DISPUTED: listed, not
/// escalated, and left out of the bug count.
///
/// # Errors
///
/// An oracle failed.
pub fn review_game(
    index: usize,
    record: GameRecord,
    opening_len: usize,
    oracle: &mut dyn Oracle,
    second: Option<&mut dyn Oracle>,
    size: usize,
) -> Result<GameReview, EngineError> {
    let cells: Vec<Cell> = record.moves.clone();
    let won = record.reason == "five in a row";
    let mut statuses = Vec::with_capacity(cells.len() + 1);
    for ply in opening_len..=cells.len() {
        statuses.push(if won && ply == cells.len() {
            None
        } else {
            Some(oracle.status(&cells[..ply], None, false)?)
        });
    }

    let mut judge = Judge {
        oracle,
        verdicts: Verdicts::Fixed(statuses),
        moves: &cells,
        opening_len,
        won,
        size,
    };
    let mut blunders = Vec::new();
    for (ply, &played) in cells.iter().enumerate().skip(opening_len) {
        let k = ply - opening_len;
        let stone = stone_at(ply);
        let engine = engine_at(&record, ply);
        let path = path_at(&record, opening_len, ply);
        let Some((kind, better, detail)) = judge.classify(ply, path)? else {
            continue;
        };
        blunders.push(Blunder {
            game: index,
            ply,
            engine,
            stone,
            kind,
            played,
            better,
            detail,
            path: path.map(str::to_owned),
            ms: ms_at(&record, engine, k),
            attempts: Vec::new(),
            verdict: Grade::Bug,
            remedy: String::new(),
            claim_ply: None,
        });
    }
    let Verdicts::Fixed(statuses) = judge.verdicts else {
        unreachable!("the first judge reads the game's statuses");
    };

    if let Some(second) = second {
        let mut judge = Judge {
            oracle: second,
            verdicts: Verdicts::Lazy(HashMap::new()),
            moves: &cells,
            opening_len,
            won,
            size,
        };
        for blunder in &mut blunders {
            let again = judge.classify(blunder.ply, path_at(&record, opening_len, blunder.ply))?;
            if again
                .as_ref()
                .is_none_or(|(kind, _, _)| *kind != blunder.kind)
            {
                let view = again.map_or("no blunder", |(kind, _, _)| kind.text());
                blunder.verdict = Grade::Disputed;
                blunder.remedy = format!(
                    "the second oracle (the candidate's own search) sees {view} here; \
                     check the search spaces and budgets by hand"
                );
            }
        }
    }

    let unconverted = unconverted_wins(index, &record, opening_len, &statuses, &blunders, size);
    blunders.extend(unconverted);
    Ok(GameReview {
        index,
        record,
        statuses,
        blunders,
        size,
    })
}

/// Claimed forced wins the game did not bear out, one per engine (Python's
/// `_unconverted_wins`).
///
/// From an engine's first move with a claimed-win decision path, every
/// later move of its own must also be a win (a claim, or completing five)
/// or block the opponent's only five, and the game must end with its five.
/// The first own move that breaks the chain, or the last one if the game
/// simply ended, is reported, unless another blunder of the same engine in
/// that stretch already explains it.
fn unconverted_wins(
    index: usize,
    record: &GameRecord,
    opening_len: usize,
    statuses: &[Option<Answer>],
    found: &[Blunder],
    size: usize,
) -> Vec<Blunder> {
    let moves = &record.moves;
    if record.paths.is_empty() {
        return Vec::new();
    }
    let won = record.reason == "five in a row";
    let path = |ply: usize| path_at(record, opening_len, ply);
    let mut out = Vec::new();
    for engine in [Side::A, Side::B] {
        let Some(claim) = (opening_len..moves.len())
            .find(|&p| engine_at(record, p) == engine && claims_win(path(p)))
        else {
            continue;
        };
        let mut breaks = None;
        let mut detail = String::new();
        let mut ply = claim + 2;
        while ply < moves.len() {
            if won && ply + 1 == moves.len() {
                break; // this move completes five: the claim held
            }
            let forced_block =
                five_cells(&moves[..ply], opponent(stone_at(ply)), size) == [moves[ply]];
            if !plays_win(path(ply)) && !forced_block {
                breaks = Some(ply);
                detail = format!(
                    "its move {} was no win ({})",
                    ply + 1,
                    path(ply)
                        .filter(|p| !p.is_empty())
                        .unwrap_or("no decision path")
                );
                break;
            }
            ply += 2;
        }
        if breaks.is_none() && !(won && record.winner == Some(engine)) {
            breaks = Some((ply - 2).max(claim));
            detail = if won {
                "the opponent completed five".to_owned()
            } else {
                format!("the game ended without its five ({})", record.reason)
            };
        }
        let Some(breaks) = breaks else {
            continue;
        };
        if found
            .iter()
            .any(|b| b.engine == engine && (claim..=breaks).contains(&b.ply))
        {
            continue;
        }
        let k = breaks - opening_len;
        let (status, oracle_move) = statuses
            .get(k)
            .copied()
            .flatten()
            .unwrap_or((Status::Unknown, None));
        let mut blunder = Blunder {
            game: index,
            ply: breaks,
            engine,
            stone: stone_at(breaks),
            kind: Kind::UnconvertedWin,
            played: moves[breaks],
            better: (status == Status::Proved).then_some(oracle_move).flatten(),
            detail: format!(
                "claimed a forced win at move {} ({}); {detail}",
                claim + 1,
                path(claim).unwrap_or_default()
            ),
            path: path(breaks).map(str::to_owned),
            ms: ms_at(record, engine, k),
            attempts: Vec::new(),
            verdict: Grade::Bug,
            remedy: String::new(),
            claim_ply: Some(claim),
        };
        match status {
            Status::Proved => {
                blunder.detail.push_str("; the oracle still wins with ");
                blunder.detail.push_str(&cell_name(oracle_move));
            }
            Status::Disproved => blunder.verdict = Grade::Bug,
            Status::Unknown => blunder.verdict = Grade::Unclassified,
        }
        out.push(blunder);
    }
    out
}

/// How blunders are settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settle {
    /// Retry each blunder with larger settings.
    pub escalate: bool,
    /// Time allowed per retried move.
    pub timeout: Duration,
}

/// Classify every blunder of `review` (the end of Python's
/// `review_game`): disputed ones stay as they are, unsound proofs are
/// bugs, an unconverted win without a known winning move gets its remedy,
/// and the rest are escalated (or left unclassified without escalation).
///
/// # Errors
///
/// The oracle or an engine failed (a failed retry restarts the engine and
/// is not an error).
pub fn settle(
    review: &mut GameReview,
    oracle: &mut dyn Oracle,
    slot_a: &mut dyn Retry,
    slot_b: &mut dyn Retry,
    settle: Settle,
) -> Result<(), EngineError> {
    let moves = review.record.moves.clone();
    for blunder in &mut review.blunders {
        if blunder.verdict == Grade::Disputed {
            continue;
        }
        if blunder.kind == Kind::UnconvertedWin && blunder.better.is_none() {
            if blunder.verdict == Grade::Bug {
                "no win in the oracle threat space; check the original proof and its scope"
            } else {
                "the oracle cannot tell whether the win was still there; check by hand"
            }
            .clone_into(&mut blunder.remedy);
            continue;
        }
        if blunder.kind == Kind::UnsoundProof {
            blunder.verdict = Grade::Bug;
            "check the claimed proof and compare both threat spaces before tuning"
                .clone_into(&mut blunder.remedy);
        } else if settle.escalate {
            let slot: &mut dyn Retry = match blunder.engine {
                Side::A => &mut *slot_a,
                Side::B => &mut *slot_b,
            };
            escalate(blunder, &moves, slot, oracle, review.size, settle.timeout)?;
        } else {
            blunder.verdict = Grade::Unclassified;
            "escalation disabled".clone_into(&mut blunder.remedy);
        }
    }
    Ok(())
}

/// Ask the engine the blunder's position again, unchanged and then with
/// larger settings, until a move is good (Python's `_escalate`).
fn escalate(
    blunder: &mut Blunder,
    moves: &[Cell],
    slot: &mut dyn Retry,
    oracle: &mut dyn Oracle,
    size: usize,
    timeout: Duration,
) -> Result<(), EngineError> {
    let history = &moves[..blunder.ply];
    let stone = stone_at(blunder.ply);
    let (brain_type, settings) = slot.settings()?;
    let mut variants = vec![("repeat", Overrides::default())];
    variants.extend(escalations(&brain_type, &settings).map_err(|source| {
        EngineError::Escalation {
            brain_type: brain_type.clone(),
            source,
        }
    })?);

    for (name, overrides) in variants {
        let overrides = overrides.to_json();
        let Some(reply) = slot.retry(history, &overrides, timeout)? else {
            blunder.attempts.push(Attempt {
                variant: name.to_owned(),
                overrides,
                mv: None,
                ms: None,
                good: None,
                path: None,
            });
            continue;
        };
        let mv = (reply.mv.row, reply.mv.col);
        let good = if Some(mv) == blunder.better {
            Some(true)
        } else {
            match blunder.kind {
                Kind::MissedBlock => Some(Some(mv) == blunder.better),
                Kind::MissedWin | Kind::UnconvertedWin => Some(
                    five_cells(history, stone, size).contains(&mv)
                        || plays_win(reply.path.as_deref()),
                ),
                Kind::LosingMove | Kind::UnsoundProof => {
                    let mut position = history.to_vec();
                    position.push(mv);
                    match oracle.status(&position, None, false)?.0 {
                        Status::Disproved => Some(true),
                        Status::Proved => Some(false),
                        Status::Unknown => None,
                    }
                }
            }
        };
        blunder.attempts.push(Attempt {
            variant: name.to_owned(),
            overrides,
            mv: Some(mv),
            ms: Some(reply.ms),
            good,
            path: reply.path,
        });
        if good == Some(true) {
            break; // variants run cheapest first
        }
    }

    let Some(first) = blunder.attempts.iter().find(|a| a.good == Some(true)) else {
        blunder.verdict = Grade::Bug;
        "no setting tried finds a good move; the brain's logic needs a fix"
            .clone_into(&mut blunder.remedy);
        return Ok(());
    };
    let cost = match first.ms {
        Some(ms) if ms != 0.0 && blunder.ms != 0.0 => {
            format!("{:.1}x think time", ms / blunder.ms)
        }
        _ => "unknown cost".to_owned(),
    };
    blunder.verdict = Grade::Tuning;
    blunder.remedy = if first.variant == "repeat" {
        "the same settings found it on a second try: the move depends on timing or chance \
         (raise time limits)"
            .to_owned()
    } else {
        format!("{}: {} ({cost})", first.variant, describe(&first.overrides))
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::client::tests::program;
    use crate::engine::spec::EngineSpec;

    const OPEN_THREE: [Cell; 5] = [(7, 5), (0, 0), (7, 6), (0, 14), (7, 7)];

    fn alphabeta_slot() -> EngineSlot {
        let spec = EngineSpec::parse("alphabeta").unwrap();
        let program = program();
        EngineSlot::new(Box::new(move || {
            Engine::start(&spec, &program, 15, Duration::from_secs(120))
        }))
        .unwrap()
    }

    #[test]
    fn a_retry_that_times_out_restarts_the_engine() {
        let mut slot = alphabeta_slot();
        let (brain_type, settings) = slot.settings().unwrap();
        assert_eq!(brain_type, "alphabeta");
        assert!(settings.contains_key("depth"));
        // Nothing to shortcut: a full search runs and cannot finish in 10 ms.
        let quiet = [(7, 7), (8, 8), (6, 9), (9, 5)];
        let heavy: Map<String, Json> =
            serde_json::from_str(r#"{"depth": 8, "max_candidates": 60, "vcf_depth": 0}"#).unwrap();
        let first_pid = format!("{:?}", slot.engine);
        assert_eq!(
            slot.retry(&quiet, &heavy, Duration::from_millis(10))
                .unwrap(),
            None
        );
        assert!(slot.engine.alive());
        assert_ne!(format!("{:?}", slot.engine), first_pid, "a new process");
        let light: Map<String, Json> = serde_json::from_str(r#"{"depth": 1}"#).unwrap();
        let thought = slot
            .retry(&OPEN_THREE, &light, Duration::from_secs(60))
            .unwrap()
            .expect("an answer");
        assert!(thought.mv.row < 15 && thought.mv.col < 15);
        // A bad setting is an error reply: the engine is restarted too.
        let bad: Map<String, Json> = serde_json::from_str(r#"{"depth": 99}"#).unwrap();
        assert_eq!(
            slot.retry(&OPEN_THREE, &bad, Duration::from_secs(60))
                .unwrap(),
            None
        );
    }

    #[test]
    fn the_oracle_judges_either_side_and_finds_a_losing_move() {
        let mut slot = alphabeta_slot();
        let config = OracleConfig {
            nodes: 20_000,
            time_s: 10.0,
            screen_nodes: 5_000,
            screen_time_s: 2.0,
            screen_moves: 40,
        };
        let mut oracle = EngineOracle::new(&mut slot.engine, config, false);
        let mut four = OPEN_THREE.to_vec();
        four.push((14, 0));
        let (status, mv) = oracle.status(&four, None, false).unwrap();
        assert_eq!(status, Status::Proved);
        assert_eq!(mv.map(|m| m.0), Some(7));
        assert_eq!(
            oracle
                .status(&OPEN_THREE, Some(Stone::Black), false)
                .unwrap()
                .0,
            Status::Proved
        );
        assert_ne!(
            oracle.status(&four, Some(Stone::White), false).unwrap().0,
            Status::Proved
        );

        // White (ply 5) ignores the open three; blocking an end would have held.
        let mut moves = OPEN_THREE.to_vec();
        moves.push((14, 14));
        let record = GameRecord {
            opening: 0,
            a_is_black: true,
            winner: None,
            reason: "move limit".to_owned(),
            moves,
            a_ms: vec![10.0],
            b_ms: vec![10.0],
            paths: vec![None, None],
        };
        let review = review_game(0, record, 4, &mut oracle, None, 15).unwrap();
        let found: Vec<_> = review
            .blunders
            .iter()
            .map(|b| (b.ply, b.kind, b.engine))
            .collect();
        assert_eq!(found, [(5, Kind::LosingMove, Side::B)]);
        assert!(matches!(review.blunders[0].better, Some((7, 4 | 8))));
        assert_eq!(review.statuses.last().unwrap().unwrap().0, Status::Proved);
    }
}

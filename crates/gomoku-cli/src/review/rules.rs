//! Board helpers and escalation variants of the review (pure functions
//! of Python's `review.py`).

use std::collections::BTreeSet;

use gomoku_core::{Move, Stone};
use serde_json::{Map, Value as Json};

use crate::pyfmt::py_str;

/// A cell as `(row, col)`.
pub type Cell = (u8, u8);

/// Decision paths that claim a forced win found by a proof search
/// (Python's `CLAIMED_WIN_PATHS`).
pub const CLAIMED_WIN_PATHS: [&str; 3] = ["vcf_win", "pns_win", "vct_win"];

/// Decision paths that play a win, claimed or immediate (Python's
/// `WIN_PATHS`).
pub const WIN_PATHS: [&str; 5] = [
    "vcf_win",
    "pns_win",
    "vct_win",
    "immediate_win",
    "instant_win",
];

/// Whether `path` claims a forced win.
#[must_use]
pub fn claims_win(path: Option<&str>) -> bool {
    path.is_some_and(|p| CLAIMED_WIN_PATHS.contains(&p))
}

/// Whether `path` plays a win.
#[must_use]
pub fn plays_win(path: Option<&str>) -> bool {
    path.is_some_and(|p| WIN_PATHS.contains(&p))
}

/// The colour that plays move `ply` (Black first).
#[must_use]
pub fn stone_at(ply: usize) -> Stone {
    if ply.is_multiple_of(2) {
        Stone::Black
    } else {
        Stone::White
    }
}

/// The other colour.
#[must_use]
pub fn opponent(stone: Stone) -> Stone {
    stone.opponent().unwrap_or(Stone::Black)
}

/// `black` or `white`.
#[must_use]
pub fn stone_name(stone: Stone) -> &'static str {
    if stone == Stone::White {
        "white"
    } else {
        "black"
    }
}

/// A cell's name (`H8`), or `-` for none (Python's `cell_name`).
#[must_use]
pub fn cell_name(cell: Option<Cell>) -> String {
    cell.map_or_else(|| "-".to_owned(), |(r, c)| Move::new(r, c).position())
}

/// Empty cells where `stone` would complete five or more in a row, in
/// row order (Python's `five_cells`).
#[must_use]
pub fn five_cells(moves: &[Cell], stone: Stone, size: usize) -> Vec<Cell> {
    let mut grid = vec![None; size * size];
    let index = |r: usize, c: usize| r * size + c;
    for (ply, &(r, c)) in moves.iter().enumerate() {
        if usize::from(r) < size && usize::from(c) < size {
            grid[index(r.into(), c.into())] = Some(stone_at(ply));
        }
    }
    let size_i = isize::try_from(size).unwrap_or(isize::MAX);
    let mut found = Vec::new();
    for row in 0..size {
        for col in 0..size {
            if grid[index(row, col)].is_some() {
                continue;
            }
            let completes = [(0isize, 1isize), (1, 0), (1, 1), (1, -1)]
                .iter()
                .any(|&(dr, dc)| {
                    let mut run = 1;
                    for sign in [1isize, -1] {
                        #[allow(clippy::cast_possible_wrap, reason = "board coordinates are small")]
                        let (mut r, mut c) = (row as isize + sign * dr, col as isize + sign * dc);
                        #[allow(clippy::cast_sign_loss, reason = "checked non-negative")]
                        while (0..size_i).contains(&r)
                            && (0..size_i).contains(&c)
                            && grid[index(r as usize, c as usize)] == Some(stone)
                        {
                            run += 1;
                            r += sign * dr;
                            c += sign * dc;
                        }
                    }
                    run >= 5
                });
            if completes {
                #[allow(clippy::cast_possible_truncation, reason = "size <= 25")]
                found.push((row as u8, col as u8));
            }
        }
    }
    found
}

/// Empty cells within `radius` of a stone, sorted (Python's `_nearby`).
#[must_use]
pub fn nearby(moves: &[Cell], size: usize, radius: usize) -> Vec<Cell> {
    let taken: BTreeSet<Cell> = moves.iter().copied().collect();
    let mut cells = BTreeSet::new();
    for &(mr, mc) in moves {
        let (mr, mc) = (usize::from(mr), usize::from(mc));
        for r in mr.saturating_sub(radius)..size.min(mr + radius + 1) {
            for c in mc.saturating_sub(radius)..size.min(mc + radius + 1) {
                #[allow(clippy::cast_possible_truncation, reason = "size <= 25")]
                let cell = (r as u8, c as u8);
                if !taken.contains(&cell) {
                    cells.insert(cell);
                }
            }
        }
    }
    cells.into_iter().collect()
}

/// One retry variant: its name and the settings it overrides.
pub type Variant = (&'static str, Map<String, Json>);

/// Larger-budget settings to retry a blunder with, cheapest first
/// (Python's `escalations`). The overrides merge into the brain's
/// resolved `settings`. Brains without variants (`random`,
/// `alphabeta_basic`) get none.
///
/// # Errors
///
/// A setting the variants build on is missing or not a number.
pub fn escalations(
    brain_type: &str,
    settings: &Map<String, Json>,
) -> Result<Vec<Variant>, EscalationError> {
    let mut variants = Vec::new();
    match brain_type {
        "threat" => {
            let mut threat = Map::new();
            threat.insert(
                "pns_nodes".into(),
                py_min_int(mul(&number(settings, "pns_nodes")?, 10)?, 10_000_000),
            );
            threat.insert(
                "pns_time_s".into(),
                py_min_float(mul(&number(settings, "pns_time_s")?, 4)?, 60.0),
            );
            if settings.get("threat_search").and_then(Json::as_str) == Some("vct") {
                threat.insert(
                    "vct_depth".into(),
                    py_min_int(add(&number(settings, "vct_depth")?, 4)?, 30),
                );
            }
            let (deeper, wider) = match settings.get("fallback").filter(|f| !f.is_null()) {
                Some(Json::Object(fallback)) => (
                    table([(
                        "fallback",
                        Json::Object(table([(
                            "depth",
                            py_min_int(add(&number(fallback, "depth")?, 1)?, 10),
                        )])),
                    )]),
                    table([(
                        "fallback",
                        Json::Object(table([(
                            "max_candidates",
                            py_min_int(mul(&number(fallback, "max_candidates")?, 2)?, 60),
                        )])),
                    )]),
                ),
                Some(_) => return Err(EscalationError::FallbackNotTable),
                // A fallback table replaces the top-level depth, so keep it.
                None => {
                    let depth = number(settings, "depth")?;
                    (
                        table([("depth", py_min_int(add(&depth, 1)?, 10))]),
                        table([(
                            "fallback",
                            Json::Object(table([
                                ("depth", depth),
                                ("max_candidates", Json::from(40)),
                            ])),
                        )]),
                    )
                }
            };
            let mut combined = threat.clone();
            combined.extend(deeper.clone());
            let mut fallback = match deeper.get("fallback") {
                Some(Json::Object(f)) => f.clone(),
                _ => Map::new(),
            };
            if let Some(Json::Object(f)) = wider.get("fallback") {
                fallback.extend(f.clone());
            }
            combined.insert("fallback".into(), Json::Object(fallback));
            variants = vec![
                ("more_pns", threat),
                ("deeper", deeper),
                ("wider", wider),
                ("all", combined),
            ];
        }
        "alphabeta" | "negamax" | "minimax" => {
            let deeper = table([(
                "depth",
                py_min_int(add(&number(settings, "depth")?, 1)?, 10),
            )]);
            variants.push(("deeper", deeper.clone()));
            if settings.contains_key("max_candidates") {
                let wider = table([(
                    "max_candidates",
                    py_min_int(mul(&number(settings, "max_candidates")?, 2)?, 60),
                )]);
                let mut all = deeper;
                all.extend(wider.clone());
                variants.push(("wider", wider));
                variants.push(("all", all));
            }
        }
        _ => {}
    }
    Ok(variants)
}

/// Overrides as `key=value, table.key=value` (Python's `_describe`).
#[must_use]
pub fn describe(overrides: &Map<String, Json>) -> String {
    describe_with(overrides, "")
}

fn describe_with(overrides: &Map<String, Json>, prefix: &str) -> String {
    overrides
        .iter()
        .map(|(key, value)| match value {
            Json::Object(inner) => describe_with(inner, &format!("{prefix}{key}.")),
            other => format!("{prefix}{key}={}", py_str(other)),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn table<const N: usize>(items: [(&str, Json); N]) -> Map<String, Json> {
    items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// Why a brain's settings cannot be escalated.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EscalationError {
    /// A setting the variants build on is absent.
    #[error("setting {0} is missing")]
    Missing(String),
    /// A setting the variants build on is not a number.
    #[error("setting {key} is not a number: {value}")]
    NotANumber {
        /// The setting.
        key: String,
        /// Its value.
        value: Json,
    },
    /// `fallback` is neither a table nor `null`.
    #[error("fallback is not a table")]
    FallbackNotTable,
    /// An escalated integer does not fit in 64 bits.
    #[error("{value} {op} {k} overflows")]
    Overflow {
        /// The setting's value.
        value: i64,
        /// `*` or `+`.
        op: char,
        /// The factor or term.
        k: i64,
    },
}

fn number(settings: &Map<String, Json>, key: &str) -> Result<Json, EscalationError> {
    match settings.get(key) {
        Some(value @ Json::Number(_)) => Ok(value.clone()),
        Some(other) => Err(EscalationError::NotANumber {
            key: key.to_owned(),
            value: other.clone(),
        }),
        None => Err(EscalationError::Missing(key.to_owned())),
    }
}

/// Python's `value * k`: an `int` stays an `int`.
fn mul(value: &Json, k: i64) -> Result<Json, EscalationError> {
    match value.as_i64() {
        Some(i) => i
            .checked_mul(k)
            .map(Json::from)
            .ok_or(EscalationError::Overflow {
                value: i,
                op: '*',
                k,
            }),
        #[allow(clippy::cast_precision_loss, reason = "small factors")]
        None => Ok(Json::from(value.as_f64().unwrap_or(f64::NAN) * k as f64)),
    }
}

/// Python's `value + k`.
fn add(value: &Json, k: i64) -> Result<Json, EscalationError> {
    match value.as_i64() {
        Some(i) => i
            .checked_add(k)
            .map(Json::from)
            .ok_or(EscalationError::Overflow {
                value: i,
                op: '+',
                k,
            }),
        #[allow(clippy::cast_precision_loss, reason = "small terms")]
        None => Ok(Json::from(value.as_f64().unwrap_or(f64::NAN) + k as f64)),
    }
}

/// Python's `min(value, cap)` with an `int` cap: `value` unless the cap
/// is smaller.
fn py_min_int(value: Json, cap: i64) -> Json {
    #[allow(clippy::cast_precision_loss, reason = "caps are small")]
    let smaller = match value.as_i64() {
        Some(i) => cap < i,
        None => (cap as f64) < value.as_f64().unwrap_or(f64::NAN),
    };
    if smaller { Json::from(cap) } else { value }
}

/// Python's `min(value, cap)` with a `float` cap.
fn py_min_float(value: Json, cap: f64) -> Json {
    #[allow(clippy::cast_precision_loss, reason = "compared as Python does")]
    let v = value
        .as_i64()
        .map_or_else(|| value.as_f64().unwrap_or(f64::NAN), |i| i as f64);
    if cap < v { Json::from(cap) } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 15;
    const FOUR: [Cell; 8] = [
        (7, 3),
        (0, 0),
        (7, 4),
        (0, 2),
        (7, 5),
        (0, 4),
        (7, 6),
        (0, 6),
    ];

    fn json(text: &str) -> Map<String, Json> {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn an_open_four_has_two_completions() {
        assert_eq!(five_cells(&FOUR, Stone::Black, SIZE), vec![(7, 2), (7, 7)]);
        assert_eq!(five_cells(&FOUR, Stone::White, SIZE), []);
        let gapped = [(3, 3), (0, 14), (3, 4), (2, 14), (3, 6), (4, 14), (3, 7)];
        assert_eq!(five_cells(&gapped, Stone::Black, SIZE), vec![(3, 5)]);
    }

    #[test]
    fn nearby_cells_are_sorted_and_free() {
        let cells = nearby(&[(0, 0)], SIZE, 2);
        assert_eq!(cells.len(), 8);
        assert_eq!(cells[0], (0, 1));
        assert!(!cells.contains(&(0, 0)));
        assert_eq!(
            nearby(&[(14, 14), (14, 13)], SIZE, 1),
            vec![(13, 12), (13, 13), (13, 14), (14, 12)]
        );
    }

    #[test]
    fn threat_variants_with_a_fallback_table() {
        let settings = json(
            r#"{"depth": 5, "pns_nodes": 10000, "pns_time_s": 5.0, "threat_search": "pns",
                "vct_depth": 12, "fallback": {"depth": 5, "max_candidates": 12}}"#,
        );
        let variants = escalations("threat", &settings).unwrap();
        let shown: Vec<(&str, String)> = variants
            .iter()
            .map(|(n, o)| (*n, Json::Object(o.clone()).to_string()))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("more_pns", r#"{"pns_nodes":100000,"pns_time_s":20.0}"#.to_owned()),
                ("deeper", r#"{"fallback":{"depth":6}}"#.to_owned()),
                ("wider", r#"{"fallback":{"max_candidates":24}}"#.to_owned()),
                (
                    "all",
                    r#"{"pns_nodes":100000,"pns_time_s":20.0,"fallback":{"depth":6,"max_candidates":24}}"#
                        .to_owned()
                ),
            ]
        );
        assert_eq!(
            describe(&variants[3].1),
            "pns_nodes=100000, pns_time_s=20.0, fallback.depth=6, fallback.max_candidates=24"
        );
    }

    #[test]
    fn threat_variants_without_a_fallback_keep_the_depth() {
        let settings = json(
            r#"{"depth": 4, "pns_nodes": 10000, "pns_time_s": 30.0, "threat_search": "vct",
                "vct_depth": 12, "fallback": null}"#,
        );
        let variants = escalations("threat", &settings).unwrap();
        assert_eq!(
            Json::Object(variants[0].1.clone()).to_string(),
            r#"{"pns_nodes":100000,"pns_time_s":60.0,"vct_depth":16}"#
        );
        assert_eq!(
            Json::Object(variants[1].1.clone()).to_string(),
            r#"{"depth":5}"#
        );
        assert_eq!(
            Json::Object(variants[3].1.clone()).to_string(),
            r#"{"pns_nodes":100000,"pns_time_s":60.0,"vct_depth":16,"depth":5,"fallback":{"depth":4,"max_candidates":40}}"#
        );
    }

    #[test]
    fn other_brains() {
        let names = |t: &str, s: &str| -> Vec<&'static str> {
            escalations(t, &json(s))
                .unwrap()
                .into_iter()
                .map(|(n, _)| n)
                .collect()
        };
        assert_eq!(
            names("alphabeta", r#"{"depth": 4, "max_candidates": 20}"#),
            ["deeper", "wider", "all"]
        );
        assert_eq!(names("minimax", r#"{"depth": 9}"#), ["deeper"]);
        assert_eq!(names("random", "{}"), [] as [&str; 0]);
        assert_eq!(names("alphabeta_basic", r#"{"depth": 3}"#), [] as [&str; 0]);
        assert!(escalations("minimax", &json("{}")).is_err());
    }
}

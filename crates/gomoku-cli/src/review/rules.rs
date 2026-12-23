//! Board helpers and escalation variants of the review (pure functions
//! of Python's `review.py`).

use std::collections::BTreeSet;

use gomoku_core::{Move, Stone};
use serde::{Deserialize, Serialize};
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
pub type Variant = (&'static str, Overrides);

/// Settings changed for a retry; an absent one keeps the brain's value.
///
/// The field order is the key order of the retry request (Python's).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Overrides {
    /// Nodes of the proof-number search (`threat`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pns_nodes: Option<i64>,
    /// Seconds of the proof-number search (`threat`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pns_time_s: Option<f64>,
    /// Depth of the VCT search (`threat`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vct_depth: Option<i64>,
    /// Search depth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<i64>,
    /// Branching cap (`alphabeta`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_candidates: Option<i64>,
    /// The alpha-beta fallback of `threat`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<FallbackOverrides>,
}

/// The `fallback` table of [`Overrides`].
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FallbackOverrides {
    /// Search depth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<i64>,
    /// Branching cap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_candidates: Option<i64>,
}

impl Overrides {
    /// The overrides as the JSON table of a retry request, without the
    /// absent settings.
    ///
    /// # Panics
    ///
    /// Never: a struct of numbers serializes to a table.
    #[must_use]
    pub fn to_json(&self) -> Map<String, Json> {
        match serde_json::to_value(self) {
            Ok(Json::Object(table)) => table,
            other => unreachable!("overrides are a table, got {other:?}"),
        }
    }
}

/// The settings of `threat` that its variants build on.
///
/// Not `gomoku_brain::ThreatSettings`: the engine may be built from another
/// revision (`rev=`) with other settings, so the rest is ignored.
#[derive(Deserialize)]
struct ThreatBase {
    depth: i64,
    pns_nodes: i64,
    pns_time_s: f64,
    threat_search: String,
    vct_depth: i64,
    fallback: Option<FallbackBase>,
}

#[derive(Deserialize)]
struct FallbackBase {
    depth: i64,
    max_candidates: i64,
}

/// The settings of the other searches that their variants build on.
#[derive(Deserialize)]
struct SearchBase {
    depth: i64,
    /// `alphabeta` only.
    max_candidates: Option<i64>,
}

/// Why a brain's settings cannot be escalated: a setting that the variants
/// build on is missing or has the wrong type.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct EscalationError(#[from] serde_json::Error);

/// Larger-budget settings to retry a blunder with, cheapest first
/// (Python's `escalations`). The overrides merge into the brain's
/// resolved `settings`. Brains without variants (`random`,
/// `alphabeta_basic`) get none.
///
/// # Errors
///
/// A setting the variants build on is missing or has the wrong type.
pub fn escalations(
    brain_type: &str,
    settings: &Map<String, Json>,
) -> Result<Vec<Variant>, EscalationError> {
    Ok(match brain_type {
        "threat" => threat_variants(&ThreatBase::deserialize(settings)?),
        "alphabeta" | "negamax" | "minimax" => search_variants(&SearchBase::deserialize(settings)?),
        _ => Vec::new(),
    })
}

fn threat_variants(base: &ThreatBase) -> Vec<Variant> {
    let more_pns = Overrides {
        pns_nodes: Some(base.pns_nodes.saturating_mul(10).min(10_000_000)),
        pns_time_s: Some((base.pns_time_s * 4.0).min(60.0)),
        vct_depth: (base.threat_search == "vct").then(|| base.vct_depth.saturating_add(4).min(30)),
        ..Overrides::default()
    };
    let (deeper, wider, all) = if let Some(fallback) = &base.fallback {
        let depth = Some(one_deeper(fallback.depth));
        let max_candidates = Some(twice_as_wide(fallback.max_candidates));
        let only = |depth, max_candidates| Overrides {
            fallback: Some(FallbackOverrides {
                depth,
                max_candidates,
            }),
            ..Overrides::default()
        };
        (
            only(depth, None),
            only(None, max_candidates),
            only(depth, max_candidates),
        )
    } else {
        let deeper = Overrides {
            depth: Some(one_deeper(base.depth)),
            ..Overrides::default()
        };
        let wider = Overrides {
            // A fallback table replaces the top-level depth, so keep it.
            fallback: Some(FallbackOverrides {
                depth: Some(base.depth),
                max_candidates: Some(40),
            }),
            ..Overrides::default()
        };
        let all = Overrides {
            depth: deeper.depth,
            ..wider.clone()
        };
        (deeper, wider, all)
    };
    let all = Overrides {
        depth: all.depth,
        fallback: all.fallback,
        ..more_pns.clone()
    };
    vec![
        ("more_pns", more_pns),
        ("deeper", deeper),
        ("wider", wider),
        ("all", all),
    ]
}

fn search_variants(base: &SearchBase) -> Vec<Variant> {
    let deeper = Overrides {
        depth: Some(one_deeper(base.depth)),
        ..Overrides::default()
    };
    let Some(max_candidates) = base.max_candidates else {
        return vec![("deeper", deeper)];
    };
    let wider = Overrides {
        max_candidates: Some(twice_as_wide(max_candidates)),
        ..Overrides::default()
    };
    let all = Overrides {
        depth: deeper.depth,
        ..wider.clone()
    };
    vec![("deeper", deeper), ("wider", wider), ("all", all)]
}

fn one_deeper(depth: i64) -> i64 {
    depth.saturating_add(1).min(10)
}

fn twice_as_wide(max_candidates: i64) -> i64 {
    max_candidates.saturating_mul(2).min(60)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::client::EngineError;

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
            .map(|(n, o)| (*n, Json::Object(o.to_json()).to_string()))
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
            describe(&variants[3].1.to_json()),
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
            Json::Object(variants[0].1.to_json()).to_string(),
            r#"{"pns_nodes":100000,"pns_time_s":60.0,"vct_depth":16}"#
        );
        assert_eq!(
            Json::Object(variants[1].1.to_json()).to_string(),
            r#"{"depth":5}"#
        );
        assert_eq!(
            Json::Object(variants[3].1.to_json()).to_string(),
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

    /// An engine of another revision (`rev=`) may have other settings.
    #[test]
    fn unknown_settings_are_ignored() {
        let settings = json(r#"{"depth": 4, "max_candidates": 20, "not_in_this_build": [1]}"#);
        let variants = escalations("alphabeta", &settings).unwrap();
        assert_eq!(
            describe(&variants[2].1.to_json()),
            "depth=5, max_candidates=40"
        );
    }

    #[test]
    fn a_missing_setting_names_the_brain_and_the_setting() {
        let message = |brain_type: &str, settings: &str| {
            let source = escalations(brain_type, &json(settings)).unwrap_err();
            let brain_type = brain_type.to_owned();
            EngineError::Escalation { brain_type, source }.to_string()
        };
        assert_eq!(
            message("minimax", "{}"),
            "Cannot escalate minimax: missing field `depth`"
        );
        assert_eq!(
            message("threat", r#"{"depth": 4, "pns_time_s": 5.0}"#),
            "Cannot escalate threat: missing field `pns_nodes`"
        );
    }
}

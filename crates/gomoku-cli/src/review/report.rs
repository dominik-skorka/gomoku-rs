//! The review report, its JSON file and the progress line (Python's
//! `tally`, `verdict`, `render_board`, `format_blunder`, `format_report`,
//! `save_review` and `game_line`).

use std::collections::HashMap;
use std::fmt::Write as _;

use super::rules::{Cell, cell_name, stone_name};
use super::{Blunder, GameReview, Grade, Kind};
use crate::match_cmd::game::Side;
use crate::pyfmt::PyJson;

/// One engine's totals (Python's `EngineTally`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineTally {
    /// Engine moves played.
    pub moves: usize,
    /// Blunders found.
    pub blunders: usize,
    /// Blunders a setting fixes.
    pub tuning: usize,
    /// Blunders needing a code fix.
    pub bugs: usize,
    /// Blunders the second oracle disputes.
    pub disputed: usize,
    /// Blunders per kind, in [`Kind::ALL`] order.
    pub by_kind: [usize; 5],
}

impl EngineTally {
    fn to_py_json(&self) -> PyJson {
        PyJson::Dict(vec![
            ("moves".into(), self.moves.into()),
            ("blunders".into(), self.blunders.into()),
            ("tuning".into(), self.tuning.into()),
            ("bugs".into(), self.bugs.into()),
            ("disputed".into(), self.disputed.into()),
            (
                "by_kind".into(),
                PyJson::Dict(
                    Kind::ALL
                        .iter()
                        .zip(self.by_kind)
                        .map(|(kind, n)| (kind.key().to_owned(), n.into()))
                        .collect(),
                ),
            ),
        ])
    }
}

/// Totals of A and B.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Totals {
    /// The baseline's.
    pub a: EngineTally,
    /// The candidate's.
    pub b: EngineTally,
}

impl Totals {
    fn get(&self, side: Side) -> &EngineTally {
        match side {
            Side::A => &self.a,
            Side::B => &self.b,
        }
    }
}

/// Count moves and blunders per engine (Python's `tally`).
#[must_use]
pub fn tally(reviews: &[GameReview]) -> Totals {
    let mut totals = Totals::default();
    for review in reviews {
        totals.a.moves += review.record.a_ms.len();
        totals.b.moves += review.record.b_ms.len();
        for blunder in &review.blunders {
            let t = match blunder.engine {
                Side::A => &mut totals.a,
                Side::B => &mut totals.b,
            };
            t.blunders += 1;
            if let Some(i) = Kind::ALL.iter().position(|&k| k == blunder.kind) {
                t.by_kind[i] += 1;
            }
            match blunder.verdict {
                Grade::Bug => t.bugs += 1,
                Grade::Tuning => t.tuning += 1,
                Grade::Disputed => t.disputed += 1,
                Grade::Unclassified => {}
            }
        }
    }
    totals
}

/// The review's outcome for B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// No blunders by B.
    Pass,
    /// B blundered, but needs no more code fixes than A.
    Warn,
    /// B has more blunders needing a code fix than A.
    Fail,
}

impl Verdict {
    /// `PASS`, `WARN` or `FAIL`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
        }
    }
}

/// The verdict for candidate B against baseline A, with its reason
/// (Python's `verdict`).
#[must_use]
pub fn verdict(totals: &Totals) -> (Verdict, String) {
    let (a, b) = (&totals.a, &totals.b);
    if b.bugs > a.bugs {
        let reason = format!(
            "B has {} blunder(s) needing a fix in the brain's code, A has {}",
            b.bugs, a.bugs
        );
        return (
            Verdict::Fail,
            format!("{reason}; fix them before a long match"),
        );
    }
    if b.disputed > 0 {
        return (
            Verdict::Warn,
            format!(
                "the oracles disagree on {} of B's blunder(s); check them by hand",
                b.disputed
            ),
        );
    }
    if b.blunders > 0 {
        return (
            Verdict::Warn,
            format!(
                "B has {} blunder(s), A has {}; no more of them need a code fix than A's",
                b.blunders, a.blunders
            ),
        );
    }
    (Verdict::Pass, "no blunders by B".to_owned())
}

/// The legend printed above the boards.
pub const BOARD_LEGEND: &str =
    "board: X black, O white (lower case: the move just before), ! played, * a better move";

/// The position after `moves` as text, cropped to the stones and marks
/// with `pad` cells around (Python's `render_board`). Columns are
/// lettered and rows numbered as in move names, row 1 at the bottom;
/// `marks` override what is drawn on a cell.
#[must_use]
pub fn render_board(
    moves: &[Cell],
    marks: &[(Cell, char)],
    size: usize,
    pad: usize,
    indent: &str,
) -> String {
    let mut grid: HashMap<Cell, char> = HashMap::new();
    let mut order: Vec<Cell> = Vec::new();
    for (i, &cell) in moves.iter().enumerate() {
        if grid
            .insert(cell, if i % 2 == 0 { 'X' } else { 'O' })
            .is_none()
        {
            order.push(cell);
        }
    }
    if let Some(last) = moves.last()
        && let Some(stone) = grid.get_mut(last)
    {
        *stone = stone.to_ascii_lowercase();
    }
    let mark_at = |cell: Cell| {
        marks
            .iter()
            .rev()
            .find(|(c, _)| *c == cell)
            .map(|(_, m)| *m)
    };
    let mut cells: Vec<(usize, usize)> = order
        .iter()
        .chain(marks.iter().map(|(c, _)| c))
        .map(|&(r, c)| (usize::from(r), usize::from(c)))
        .collect();
    if cells.is_empty() {
        cells.push((size / 2, size / 2));
    }
    let r_min = cells.iter().map(|c| c.0).min().unwrap_or(0);
    let r_max = cells.iter().map(|c| c.0).max().unwrap_or(0);
    let c_min = cells.iter().map(|c| c.1).min().unwrap_or(0);
    let c_max = cells.iter().map(|c| c.1).max().unwrap_or(0);
    let (r0, r1) = (r_min.saturating_sub(pad), (size - 1).min(r_max + pad));
    let (c0, c1) = (c_min.saturating_sub(pad), (size - 1).min(c_max + pad));
    #[allow(clippy::cast_possible_truncation, reason = "board columns are letters")]
    let letters: Vec<String> = (c0..=c1)
        .map(|c| char::from(b'A'.wrapping_add(c as u8)).to_string())
        .collect();
    let mut lines = vec![format!("{indent}    {}", letters.join(" "))];
    for r in (r0..=r1).rev() {
        #[allow(clippy::cast_possible_truncation, reason = "size <= 25")]
        let row: Vec<String> = (c0..=c1)
            .map(|c| {
                let cell = (r as u8, c as u8);
                mark_at(cell)
                    .or_else(|| grid.get(&cell).copied())
                    .unwrap_or('.')
                    .to_string()
            })
            .collect();
        lines.push(format!("{indent}{:3} {}", r + 1, row.join(" ")));
    }
    lines.join("\n")
}

/// The engine labels of A and B.
pub struct Labels<'a> {
    /// A's label.
    pub a: &'a str,
    /// B's label.
    pub b: &'a str,
}

/// One blunder; with the game's `moves`, also the position before it
/// (Python's `format_blunder`).
#[must_use]
pub fn format_blunder(
    blunder: &Blunder,
    labels: &Labels<'_>,
    moves: Option<&[Cell]>,
    size: usize,
) -> String {
    let (key, label) = match blunder.engine {
        Side::A => ("A", labels.a),
        Side::B => ("B", labels.b),
    };
    let who = format!("{key} ({label}, {})", stone_name(blunder.stone));
    let mut lines = vec![
        format!(
            "game {}, move {}: {who} played {} \u{2014} {}: {}",
            blunder.game + 1,
            blunder.ply + 1,
            cell_name(Some(blunder.played)),
            blunder.kind.text(),
            blunder.detail
        ),
        format!(
            "    decision: {}, {:.1} s",
            blunder
                .path
                .as_deref()
                .filter(|p| !p.is_empty())
                .unwrap_or("n/a"),
            blunder.ms / 1000.0
        ),
    ];
    if !blunder.attempts.is_empty() {
        let tried: Vec<String> = blunder
            .attempts
            .iter()
            .map(|a| {
                let mark = match a.good {
                    Some(true) => "ok",
                    Some(false) => "no",
                    None => "?",
                };
                let took = a.ms.map_or_else(
                    || "timeout".to_owned(),
                    |ms| format!("{:.1} s", ms / 1000.0),
                );
                format!("{} {mark} {} ({took})", a.variant, cell_name(a.mv))
            })
            .collect();
        lines.push(format!("    retried: {}", tried.join(" | ")));
    }
    lines.push(format!(
        "    => {}: {}",
        blunder.verdict.label(),
        blunder.remedy
    ));
    if let Some(moves) = moves {
        let mut marks = vec![(blunder.played, '!')];
        if let Some(better) = blunder.better {
            marks.push((better, '*'));
        }
        if let Some(claim) = blunder.claim_ply
            && claim != blunder.ply
        {
            lines.push(format!(
                "    when the win was claimed (move {}, ! played):",
                claim + 1
            ));
            lines.push(render_board(
                &moves[..claim],
                &[(moves[claim], '!')],
                size,
                2,
                "    ",
            ));
            lines.push(format!(
                "    where the claim broke (move {}):",
                blunder.ply + 1
            ));
        }
        lines.push(render_board(&moves[..blunder.ply], &marks, size, 2, "    "));
    }
    lines.join("\n")
}

/// The review report; with `boards`, each blunder's position is drawn
/// (Python's `format_report`).
#[must_use]
pub fn format_report(label_a: &str, label_b: &str, reviews: &[GameReview], boards: bool) -> String {
    let labels = Labels {
        a: label_a,
        b: label_b,
    };
    let totals = tally(reviews);
    let mut blunders: Vec<&Blunder> = reviews.iter().flat_map(|r| &r.blunders).collect();
    blunders.sort_by_key(|b| (b.engine != Side::B, b.game, b.ply));
    let mut text = format!(
        "Reviewed {} games, {} engine moves.",
        reviews.len(),
        totals.a.moves + totals.b.moves
    );
    for (side, key, label) in [(Side::A, "A", label_a), (Side::B, "B", label_b)] {
        let t = totals.get(side);
        let kinds: Vec<String> = Kind::ALL
            .iter()
            .zip(t.by_kind)
            .filter(|(_, n)| *n > 0)
            .map(|(k, n)| format!("{} {n}", k.text()))
            .collect();
        let kinds = if kinds.is_empty() {
            "none".to_owned()
        } else {
            kinds.join(", ")
        };
        let _ = write!(
            text,
            "\n{key} ({label}): {} blunder(s) in {} moves ({kinds}); {} fixable by tuning the \
             brain's settings, {} need a fix in the brain's code",
            t.blunders, t.moves, t.tuning, t.bugs
        );
        if t.disputed > 0 {
            let _ = write!(text, ", {} disputed by the second oracle", t.disputed);
        }
    }
    if !blunders.is_empty() {
        text.push('\n');
        if boards {
            text.push('\n');
            text.push_str(BOARD_LEGEND);
        }
        for b in blunders {
            // Python keys games by index; the last review with it wins.
            let game = reviews.iter().rev().find(|r| r.index == b.game);
            let moves = game.filter(|_| boards).map(|g| g.record.moves.as_slice());
            let size = game.map_or(15, |g| g.size);
            text.push('\n');
            text.push_str(&format_blunder(b, &labels, moves, size));
        }
    }
    let (status, reason) = verdict(&totals);
    let _ = write!(text, "\n\nVerdict: {} \u{2014} {reason}", status.as_str());
    text
}

fn cell_json(cell: Option<Cell>) -> PyJson {
    cell.map_or(PyJson::Null, |(r, c)| {
        PyJson::List(vec![PyJson::Int(r.into()), PyJson::Int(c.into())])
    })
}

fn opt_str(text: Option<&str>) -> PyJson {
    text.map_or(PyJson::Null, PyJson::from)
}

/// A blunder as Python's `asdict(blunder)`.
pub(crate) fn blunder_json(b: &Blunder) -> PyJson {
    let attempts = b
        .attempts
        .iter()
        .map(|a| {
            PyJson::Dict(vec![
                ("variant".into(), a.variant.as_str().into()),
                (
                    "overrides".into(),
                    PyJson::from(&serde_json::Value::Object(a.overrides.clone())),
                ),
                ("move".into(), cell_json(a.mv)),
                ("ms".into(), a.ms.into()),
                ("good".into(), a.good.map_or(PyJson::Null, PyJson::Bool)),
                ("path".into(), opt_str(a.path.as_deref())),
            ])
        })
        .collect();
    PyJson::Dict(vec![
        ("game".into(), b.game.into()),
        ("ply".into(), b.ply.into()),
        ("engine".into(), b.engine.key().into()),
        ("stone".into(), stone_name(b.stone).into()),
        ("kind".into(), b.kind.key().into()),
        ("played".into(), cell_json(Some(b.played))),
        ("better".into(), cell_json(b.better)),
        ("detail".into(), b.detail.as_str().into()),
        ("path".into(), opt_str(b.path.as_deref())),
        ("ms".into(), b.ms.into()),
        ("attempts".into(), PyJson::List(attempts)),
        ("verdict".into(), b.verdict.key().into()),
        ("remedy".into(), b.remedy.as_str().into()),
        (
            "claim_ply".into(),
            b.claim_ply.map_or(PyJson::Null, PyJson::from),
        ),
    ])
}

/// The `--out` file (Python's `save_review`): `json.dumps(payload,
/// indent=1)`.
#[must_use]
pub fn review_json(label_a: &str, label_b: &str, reviews: &[GameReview]) -> String {
    let totals = tally(reviews);
    let (status, reason) = verdict(&totals);
    let games = reviews
        .iter()
        .map(|r| {
            PyJson::Dict(vec![
                ("game".into(), r.index.into()),
                ("record".into(), r.record.to_py_json()),
                (
                    "oracle".into(),
                    PyJson::List(
                        r.statuses
                            .iter()
                            .map(|s| {
                                s.map_or(PyJson::Null, |(status, mv)| {
                                    PyJson::Dict(vec![
                                        ("status".into(), status.as_str().into()),
                                        ("move".into(), cell_json(mv)),
                                    ])
                                })
                            })
                            .collect(),
                    ),
                ),
                (
                    "blunders".into(),
                    PyJson::List(r.blunders.iter().map(blunder_json).collect()),
                ),
            ])
        })
        .collect();
    PyJson::Dict(vec![
        ("a".into(), label_a.into()),
        ("b".into(), label_b.into()),
        (
            "verdict".into(),
            PyJson::Dict(vec![
                ("status".into(), status.as_str().into()),
                ("reason".into(), reason.as_str().into()),
            ]),
        ),
        (
            "totals".into(),
            PyJson::Dict(vec![
                ("a".into(), totals.a.to_py_json()),
                ("b".into(), totals.b.to_py_json()),
            ]),
        ),
        ("games".into(), PyJson::List(games)),
    ])
    .dumps_indent(1)
}

/// The progress line of a reviewed game (Python's `game_line`).
#[must_use]
pub fn game_line(review: &GameReview, done: usize, total: usize) -> String {
    let r = &review.record;
    let outcome = match r.winner {
        Some(Side::A) => "A wins",
        Some(Side::B) => "B wins",
        None => "draw",
    };
    let colour = if r.a_is_black { "black" } else { "white" };
    let count = |side| review.blunders.iter().filter(|b| b.engine == side).count();
    format!(
        "[{done}/{total}] opening {} (A {colour}): {outcome} in {} moves \u{2014} blunders A {}  B {}",
        r.opening,
        r.moves.len(),
        count(Side::A),
        count(Side::B)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_board_crops_and_marks() {
        let text = render_board(
            &[(7, 7), (7, 8), (8, 7)],
            &[((9, 7), '!'), ((6, 7), '*')],
            15,
            1,
            "",
        );
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                "    G H I J",
                " 11 . . . .",
                " 10 . ! . .",
                "  9 . x . .",
                "  8 . X O .",
                "  7 . * . .",
                "  6 . . . .",
            ]
        );
        assert_eq!(render_board(&[], &[], 5, 0, ">"), ">    C\n>  3 .");
    }

    #[test]
    fn verdicts() {
        let totals = |a_bugs, b_bugs, b_blunders, b_disputed| Totals {
            a: EngineTally {
                moves: 10,
                blunders: a_bugs,
                bugs: a_bugs,
                ..EngineTally::default()
            },
            b: EngineTally {
                moves: 10,
                blunders: b_blunders,
                bugs: b_bugs,
                disputed: b_disputed,
                ..EngineTally::default()
            },
        };
        for (a, b, n, d, expected) in [
            (0, 0, 0, 0, Verdict::Pass),
            (0, 0, 2, 0, Verdict::Warn),
            (1, 1, 1, 0, Verdict::Warn),
            (0, 1, 1, 0, Verdict::Fail),
            (1, 2, 2, 0, Verdict::Fail),
            (0, 0, 1, 1, Verdict::Warn),
        ] {
            assert_eq!(verdict(&totals(a, b, n, d)).0, expected);
        }
    }
}

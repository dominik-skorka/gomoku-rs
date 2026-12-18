//! What `gomoku match` prints and writes (Python's `format_summary`,
//! `progress_printer` and `save_records`).

use std::fmt::Write as _;
use std::path::Path;

use super::game::{GameRecord, Side};
use super::stats::MatchSummary;
use crate::pyfmt::PyJson;

/// Python's `f"{value:.1%}"`.
fn percent(value: f64) -> String {
    format!("{:.1}%", value * 100.0)
}

/// Python's `f"{round(value) + 0:+d}"`, or `bound` for `None`.
fn signed_elo(value: Option<f64>, bound: &str) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "Elo of a score strictly between 0 and 1 is finite and small"
    )]
    value.map_or_else(
        || bound.to_owned(),
        |v| format!("{:+}", v.round_ties_even() as i64),
    )
}

/// The plain-text report (Python's `format_summary`), without a trailing
/// newline.
#[must_use]
pub fn format_summary(label_a: &str, label_b: &str, s: &MatchSummary) -> String {
    let mut lines = vec![
        format!("A: {label_a}"),
        format!("B: {label_b}"),
        String::new(),
        format!(
            "Games: {}   A wins {}   B wins {}   draws {}",
            s.games, s.wins_a, s.wins_b, s.draws
        ),
        format!(
            "A wins as black/white: {}/{}   B wins as black/white: {}/{}",
            s.a_wins_as_black, s.a_wins_as_white, s.b_wins_as_black, s.b_wins_as_white
        ),
        format!(
            "A score: {}  (95% interval {} to {}, from {} opening pairs)",
            percent(s.score),
            percent(s.score_low),
            percent(s.score_high),
            s.pairs
        ),
        format!(
            "Elo difference (A - B): {}  (95% interval {} to {})",
            signed_elo(s.elo, "n/a"),
            signed_elo(s.elo_low, "-inf"),
            signed_elo(s.elo_high, "+inf")
        ),
    ];
    if let Some(los) = s.los {
        let los = if los < 0.001 {
            "<0.1%".to_owned()
        } else if los > 0.999 {
            ">99.9%".to_owned()
        } else {
            percent(los)
        };
        lines.push(format!("Likelihood A is stronger: {los}"));
    }
    lines.push(format!(
        "Think time per move: A {:.0} ms   B {:.0} ms",
        s.a_ms_per_move, s.b_ms_per_move
    ));
    lines.join("\n")
}

/// Counts finished games and formats one progress line per game, in the
/// order they finish (Python's `progress_printer`).
#[derive(Debug, Clone)]
pub struct Progress {
    total: usize,
    done: usize,
    a: usize,
    b: usize,
    draws: usize,
}

impl Progress {
    /// A tally for a match of `total` games.
    #[must_use]
    pub fn new(total: usize) -> Self {
        Self {
            total,
            done: 0,
            a: 0,
            b: 0,
            draws: 0,
        }
    }

    /// Count `record` and return its line.
    pub fn line(&mut self, record: &GameRecord) -> String {
        self.done += 1;
        let outcome = match record.winner {
            Some(Side::A) => {
                self.a += 1;
                "A wins"
            }
            Some(Side::B) => {
                self.b += 1;
                "B wins"
            }
            None => {
                self.draws += 1;
                "draw"
            }
        };
        let colour = if record.a_is_black { "black" } else { "white" };
        let mut line = format!(
            "[{}/{}] opening {} (A {colour}): {outcome} in {} moves ({})",
            self.done,
            self.total,
            record.opening,
            record.moves.len(),
            record.reason
        );
        let _ = write!(
            line,
            "  \u{2014} A {}  B {}  = {}",
            self.a, self.b, self.draws
        );
        line
    }
}

/// The JSON text Python's `save_records` writes: both labels, the summary
/// and every game, as `json.dumps(payload, indent=1)`.
#[must_use]
pub fn records_json(
    label_a: &str,
    label_b: &str,
    records: &[GameRecord],
    summary: &MatchSummary,
) -> String {
    PyJson::Dict(vec![
        ("a".into(), label_a.into()),
        ("b".into(), label_b.into()),
        ("summary".into(), summary.to_py_json()),
        (
            "games".into(),
            PyJson::List(records.iter().map(GameRecord::to_py_json).collect()),
        ),
    ])
    .dumps_indent(1)
}

/// Write [`records_json`] to `path` (Python's `save_records`).
///
/// # Errors
///
/// The file could not be written.
pub fn save_records(
    path: &Path,
    label_a: &str,
    label_b: &str,
    records: &[GameRecord],
    summary: &MatchSummary,
) -> std::io::Result<()> {
    std::fs::write(path, records_json(label_a, label_b, records, summary))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use serde_json::Value as Json;

    use super::*;
    use crate::engine::protocol::overrides_from_json;
    use crate::engine::spec::EngineSpec;
    use crate::match_cmd::stats::summarize;

    fn fixture() -> Vec<Json> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/parity/match_summary.json");
        let text = std::fs::read_to_string(&path).expect("fixture match_summary.json exists");
        let json: Json = serde_json::from_str(&text).expect("fixture is JSON");
        json["cases"].as_array().expect("cases").clone()
    }

    fn spec(json: &Json) -> EngineSpec {
        let text = |key: &str| json[key].as_str().map(str::to_owned);
        EngineSpec {
            brain: text("brain").expect("brain"),
            rev: text("rev"),
            config: text("config").map(PathBuf::from),
            overrides: overrides_from_json(json["overrides"].as_object().expect("overrides"))
                .expect("valid overrides"),
        }
    }

    fn floats(json: &Json) -> Vec<f64> {
        json.as_array()
            .expect("list")
            .iter()
            .map(|v| v.as_f64().expect("float"))
            .collect()
    }

    /// A game record from Python's `asdict(record)`.
    pub(crate) fn record(json: &Json) -> GameRecord {
        GameRecord {
            opening: usize::try_from(json["opening"].as_u64().expect("opening")).unwrap(),
            a_is_black: json["a_is_black"].as_bool().expect("a_is_black"),
            winner: match json["winner"].as_str() {
                Some("a") => Some(Side::A),
                Some("b") => Some(Side::B),
                None => None,
                Some(other) => panic!("winner {other}"),
            },
            reason: json["reason"].as_str().expect("reason").to_owned(),
            moves: json["moves"]
                .as_array()
                .expect("moves")
                .iter()
                .map(|m| {
                    let cell = |i: usize| u8::try_from(m[i].as_u64().expect("cell")).unwrap();
                    (cell(0), cell(1))
                })
                .collect(),
            a_ms: floats(&json["a_ms"]),
            b_ms: floats(&json["b_ms"]),
            paths: json["paths"].as_array().map_or_else(Vec::new, |paths| {
                paths
                    .iter()
                    .map(|p| p.as_str().map(str::to_owned))
                    .collect()
            }),
        }
    }

    fn opt(json: &Json) -> Option<f64> {
        json.as_f64()
    }

    /// Every case of `match_summary.json`: the summary (floats compared
    /// exactly), the report text and the saved file byte for byte.
    #[test]
    fn summary_report_and_file_equal_python() {
        let cases = fixture();
        assert_eq!(cases.len(), 30);
        for case in &cases {
            let id = case["id"].as_str().expect("id");
            let specs: Vec<EngineSpec> = case["specs"]
                .as_array()
                .expect("specs")
                .iter()
                .map(spec)
                .collect();
            for (spec, json) in specs.iter().zip(case["specs"].as_array().unwrap()) {
                assert_eq!(spec.label(), json["label"].as_str().unwrap(), "{id}: label");
            }
            let payload: Json = serde_json::from_str(case["payload"].as_str().unwrap()).unwrap();
            let records: Vec<GameRecord> = payload["games"]
                .as_array()
                .expect("games")
                .iter()
                .map(record)
                .collect();

            let s = summarize(&records);
            let e = &case["summary"];
            let count = |key: &str| usize::try_from(e[key].as_u64().expect(key)).unwrap();
            let got_counts = [
                s.games,
                s.wins_a,
                s.wins_b,
                s.draws,
                s.a_wins_as_black,
                s.a_wins_as_white,
                s.b_wins_as_black,
                s.b_wins_as_white,
                s.pairs,
            ];
            let want_counts = [
                "games",
                "wins_a",
                "wins_b",
                "draws",
                "a_wins_as_black",
                "a_wins_as_white",
                "b_wins_as_black",
                "b_wins_as_white",
                "pairs",
            ]
            .map(count);
            assert_eq!(got_counts, want_counts, "{id}: counts");
            let got_floats = [
                Some(s.score),
                Some(s.score_low),
                Some(s.score_high),
                s.elo,
                s.elo_low,
                s.elo_high,
                s.los,
                Some(s.a_ms_per_move),
                Some(s.b_ms_per_move),
            ];
            let want_floats = [
                "score",
                "score_low",
                "score_high",
                "elo",
                "elo_low",
                "elo_high",
                "los",
                "a_ms_per_move",
                "b_ms_per_move",
            ]
            .map(|key| opt(&e[key]));
            assert_eq!(
                got_floats.map(|f| f.map(f64::to_bits)),
                want_floats.map(|f| f.map(f64::to_bits)),
                "{id}: floats {got_floats:?} != {want_floats:?}"
            );

            let (a, b) = (specs[0].label(), specs[1].label());
            assert_eq!(
                format_summary(&a, &b, &s),
                case["report"].as_str().unwrap(),
                "{id}: report"
            );
            assert_eq!(
                records_json(&a, &b, &records, &s),
                case["payload"].as_str().unwrap(),
                "{id}: payload"
            );
        }
    }

    #[test]
    fn progress_lines_count_in_finishing_order() {
        let game = |opening, a_is_black, winner, reason: &str| GameRecord {
            opening,
            a_is_black,
            winner,
            reason: reason.to_owned(),
            moves: vec![(7, 7); 9],
            a_ms: Vec::new(),
            b_ms: Vec::new(),
            paths: Vec::new(),
        };
        let mut progress = Progress::new(4);
        assert_eq!(
            progress.line(&game(1, false, Some(Side::A), "five in a row")),
            "[1/4] opening 1 (A white): A wins in 9 moves (five in a row)  \u{2014} A 1  B 0  = 0"
        );
        assert_eq!(
            progress.line(&game(0, true, None, "move limit")),
            "[2/4] opening 0 (A black): draw in 9 moves (move limit)  \u{2014} A 1  B 0  = 1"
        );
        assert_eq!(
            progress.line(&game(0, false, Some(Side::B), "illegal move H8")),
            "[3/4] opening 0 (A white): B wins in 9 moves (illegal move H8)  \u{2014} A 1  B 1  = 1"
        );
    }
}

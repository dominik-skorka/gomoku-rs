//! Match statistics (Python's `MatchSummary` and `summarize`).

use std::collections::HashMap;

use super::erf::erf;
use super::game::{GameRecord, Side};
use crate::pyfmt::PyJson;

/// Aggregate result from engine A's point of view (Python's
/// `MatchSummary`).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchSummary {
    /// Games played.
    pub games: usize,
    /// Games A won.
    pub wins_a: usize,
    /// Games B won.
    pub wins_b: usize,
    /// Drawn games.
    pub draws: usize,
    /// Games A won as Black.
    pub a_wins_as_black: usize,
    /// Games A won as White.
    pub a_wins_as_white: usize,
    /// Games B won as Black.
    pub b_wins_as_black: usize,
    /// Games B won as White.
    pub b_wins_as_white: usize,
    /// A's score: wins plus half the draws, over games (0.5 without games).
    pub score: f64,
    /// Lower end of the 95% interval of the score.
    pub score_low: f64,
    /// Upper end of the 95% interval of the score.
    pub score_high: f64,
    /// Elo difference A - B implied by the score (`None` at 0 or 1).
    pub elo: Option<f64>,
    /// Elo at `score_low`.
    pub elo_low: Option<f64>,
    /// Elo at `score_high`.
    pub elo_high: Option<f64>,
    /// Likelihood that A is stronger (`None` without games).
    pub los: Option<f64>,
    /// Opening pairs the interval is computed over.
    pub pairs: usize,
    /// A's mean think time per move, in milliseconds.
    pub a_ms_per_move: f64,
    /// B's mean think time per move, in milliseconds.
    pub b_ms_per_move: f64,
}

impl MatchSummary {
    /// Python's `asdict(summary)`, in field order.
    #[must_use]
    pub fn to_py_json(&self) -> PyJson {
        PyJson::Dict(vec![
            ("games".into(), self.games.into()),
            ("wins_a".into(), self.wins_a.into()),
            ("wins_b".into(), self.wins_b.into()),
            ("draws".into(), self.draws.into()),
            ("a_wins_as_black".into(), self.a_wins_as_black.into()),
            ("a_wins_as_white".into(), self.a_wins_as_white.into()),
            ("b_wins_as_black".into(), self.b_wins_as_black.into()),
            ("b_wins_as_white".into(), self.b_wins_as_white.into()),
            ("score".into(), self.score.into()),
            ("score_low".into(), self.score_low.into()),
            ("score_high".into(), self.score_high.into()),
            ("elo".into(), self.elo.into()),
            ("elo_low".into(), self.elo_low.into()),
            ("elo_high".into(), self.elo_high.into()),
            ("los".into(), self.los.into()),
            ("pairs".into(), self.pairs.into()),
            ("a_ms_per_move".into(), self.a_ms_per_move.into()),
            ("b_ms_per_move".into(), self.b_ms_per_move.into()),
        ])
    }
}

/// Elo difference implied by an expected score; `None` at 0 or 1.
fn elo(score: f64) -> Option<f64> {
    if score <= 0.0 || score >= 1.0 {
        return None;
    }
    Some(-400.0 * (1.0 / score - 1.0).log10())
}

/// A's score in one game: 1 win, 0.5 draw, 0 loss.
fn game_score(record: &GameRecord) -> f64 {
    match record.winner {
        Some(Side::A) => 1.0,
        Some(Side::B) => 0.0,
        None => 0.5,
    }
}

/// Python's built-in `sum` of floats: Neumaier's compensated summation,
/// as `CPython` has done since 3.12.
fn py_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut total = 0.0_f64;
    let mut compensation = 0.0_f64;
    for x in values {
        let t = total + x;
        if total.abs() >= x.abs() {
            compensation += (total - t) + x;
        } else {
            compensation += (x - t) + total;
        }
        total = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        total += compensation;
    }
    total
}

#[allow(
    clippy::cast_precision_loss,
    reason = "counts of games are far below 2^52"
)]
fn mean(values: &[f64]) -> f64 {
    py_sum(values.iter().copied()) / values.len() as f64
}

/// Summarise `records` (Python's `summarize`): score with a 95% interval
/// over opening pairs (with one virtual lost and one virtual won pair in
/// the variance), Elo and the likelihood of superiority.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of games are far below 2^52"
)]
pub fn summarize(records: &[GameRecord]) -> MatchSummary {
    let n = records.len();
    let count = |f: &dyn Fn(&GameRecord) -> bool| records.iter().filter(|r| f(r)).count();
    let wins_a = count(&|r| r.winner == Some(Side::A));
    let wins_b = count(&|r| r.winner == Some(Side::B));
    let draws = n - wins_a - wins_b;
    let score = if n == 0 {
        0.5
    } else {
        (wins_a as f64 + 0.5 * draws as f64) / n as f64
    };

    // Openings in order of first appearance, as Python's dict.
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut by_opening: Vec<Vec<f64>> = Vec::new();
    for record in records {
        let slot = *index.entry(record.opening).or_insert_with(|| {
            by_opening.push(Vec::new());
            by_opening.len() - 1
        });
        by_opening[slot].push(game_score(record));
    }
    let pair_scores: Vec<f64> = by_opening.iter().map(|v| mean(v)).collect();
    let mut samples = pair_scores.clone();
    samples.extend([0.0, 1.0]);
    let sample_mean = mean(&samples);
    let variance =
        py_sum(samples.iter().map(|x| (x - sample_mean).powi(2))) / (samples.len() - 1) as f64;
    let se = (variance / pair_scores.len().max(1) as f64).sqrt();
    let margin = 1.96 * se;
    let low = py_max(0.0, score - margin);
    let high = py_min(1.0, score + margin);
    #[allow(clippy::manual_midpoint, reason = "Python's formula, kept as written")]
    let los = (n > 0).then(|| 0.5 * (1.0 + erf((score - 0.5) / (se * 2.0_f64.sqrt()))));

    let a_ms: Vec<f64> = records
        .iter()
        .flat_map(|r| r.a_ms.iter().copied())
        .collect();
    let b_ms: Vec<f64> = records
        .iter()
        .flat_map(|r| r.b_ms.iter().copied())
        .collect();
    let per_move = |ms: &[f64]| if ms.is_empty() { 0.0 } else { mean(ms) };
    MatchSummary {
        games: n,
        wins_a,
        wins_b,
        draws,
        a_wins_as_black: count(&|r| r.winner == Some(Side::A) && r.a_is_black),
        a_wins_as_white: count(&|r| r.winner == Some(Side::A) && !r.a_is_black),
        b_wins_as_black: count(&|r| r.winner == Some(Side::B) && !r.a_is_black),
        b_wins_as_white: count(&|r| r.winner == Some(Side::B) && r.a_is_black),
        score,
        score_low: low,
        score_high: high,
        elo: elo(score),
        elo_low: elo(low),
        elo_high: elo(high),
        los,
        pairs: pair_scores.len(),
        a_ms_per_move: per_move(&a_ms),
        b_ms_per_move: per_move(&b_ms),
    }
}

/// Python's `max(first, x)`: `x` only when it is greater.
fn py_max(first: f64, x: f64) -> f64 {
    if x > first { x } else { first }
}

/// Python's `min(first, x)`: `x` only when it is smaller.
fn py_min(first: f64, x: f64) -> f64 {
    if x < first { x } else { first }
}

/// Whether `--fail-if-weaker` fails: A's 95% score interval lies above
/// 50%, so B is significantly weaker.
#[must_use]
pub fn b_is_significantly_weaker(summary: &MatchSummary) -> bool {
    summary.score_low > 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sum_is_compensated_like_python() {
        // sum([0.1] * 10) == 1.0 in Python 3.12+, unlike a plain fold.
        assert_eq!(py_sum(std::iter::repeat_n(0.1, 10)), 1.0);
        assert_ne!(std::iter::repeat_n(0.1, 10).sum::<f64>(), 1.0);
        // sum([1e100, 1.0, -1e100, 1.0]) == 2.0
        assert_eq!(py_sum([1e100, 1.0, -1e100, 1.0]), 2.0);
        assert_eq!(py_sum([]), 0.0);
    }

    fn records(outcomes: &[(Option<Side>, Option<Side>)]) -> Vec<GameRecord> {
        outcomes
            .iter()
            .enumerate()
            .flat_map(|(opening, &(black, white))| {
                [(true, black), (false, white)].map(|(a_is_black, winner)| GameRecord {
                    opening,
                    a_is_black,
                    winner,
                    reason: String::new(),
                    moves: Vec::new(),
                    a_ms: Vec::new(),
                    b_ms: Vec::new(),
                    paths: Vec::new(),
                })
            })
            .collect()
    }

    #[test]
    fn fail_if_weaker_needs_the_whole_interval_above_half() {
        // Python's TestFailIfWeaker outcome sets (20 pairs each), plus a
        // single swept pair and no games.
        let (a, b) = (Some(Side::A), Some(Side::B));
        assert!(b_is_significantly_weaker(&summarize(&records(
            &[(a, a); 20]
        ))));
        assert!(!b_is_significantly_weaker(&summarize(&records(
            &[(a, b); 20]
        ))));
        assert!(!b_is_significantly_weaker(&summarize(&records(
            &[(b, b); 20]
        ))));
        assert!(!b_is_significantly_weaker(&summarize(&records(&[(a, a)]))));
        assert!(!b_is_significantly_weaker(&summarize(&[])));
    }
}

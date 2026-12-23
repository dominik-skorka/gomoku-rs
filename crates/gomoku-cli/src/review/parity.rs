//! Parity with Python's review on recorded answers (`review.json`).
//!
//! Every oracle query, settings request and retry Python made is in the
//! fixture with its reply. The replay implementations below answer in that
//! order and fail on any request that differs from Python's, byte for
//! byte, so Rust must ask exactly what Python asked.

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::time::Duration;

use gomoku_core::{Move, Stone};
use serde_json::{Map, Value as Json};

use super::judge::{
    Oracle, OracleConfig, Retry, Settle, parse_settings, parse_status, retry_request, review_game,
    settings_request, settle, status_request,
};
use super::report::{blunder_json, format_report, game_line, review_json, tally, verdict};
use super::rules::{Cell, escalations};
use super::{Answer, GameReview, Kind};
use crate::engine::client::{EngineError, Thought};
use crate::engine::protocol::Request;
use crate::match_cmd::report::tests::record;
use crate::pyfmt::PyJson;

fn fixture() -> Json {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/parity/review.json");
    let text = std::fs::read_to_string(&path).expect("fixture review.json exists");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// One role's recorded requests and replies.
struct Log {
    role: String,
    entries: VecDeque<(String, Json)>,
}

impl Log {
    fn new(role: &str, json: &Json) -> Self {
        let entries = json
            .as_array()
            .expect("log")
            .iter()
            .map(|e| (e[0].as_str().expect("request").to_owned(), e[1].clone()))
            .collect();
        Self {
            role: role.to_owned(),
            entries,
        }
    }

    /// Python's reply to `request`, which must be Python's next request.
    fn answer(&mut self, request: &Request) -> Json {
        let text = serde_json::to_string(request).expect("requests serialise");
        let (expected, reply) = self.entries.pop_front().unwrap_or_else(|| {
            panic!(
                "{}: Rust asked {text}, Python asked nothing more",
                self.role
            )
        });
        assert_eq!(
            text, expected,
            "{}: request differs from Python's",
            self.role
        );
        reply
    }

    fn assert_done(&self) {
        assert!(
            self.entries.is_empty(),
            "{}: Python also asked {:?}",
            self.role,
            self.entries.front()
        );
    }
}

struct ReplayOracle {
    log: Log,
    config: OracleConfig,
    brain_space: bool,
}

impl Oracle for ReplayOracle {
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
        let reply = self.log.answer(&request);
        Ok(parse_status(reply.as_object().expect("status reply").clone()).expect("a status"))
    }
}

struct ReplayRetry {
    log: Log,
    settings: Option<(String, Map<String, Json>)>,
}

impl Retry for ReplayRetry {
    fn settings(&mut self) -> Result<(String, Map<String, Json>), EngineError> {
        // Python's `_EngineSlot` asks once and remembers, as `EngineSlot`.
        if self.settings.is_none() {
            let reply = self.log.answer(&settings_request());
            self.settings = Some(
                parse_settings(reply.as_object().expect("settings").clone()).expect("settings"),
            );
        }
        Ok(self.settings.clone().expect("set above"))
    }

    fn retry(
        &mut self,
        moves: &[Cell],
        overrides: &Map<String, Json>,
        _timeout: Duration,
    ) -> Result<Option<Thought>, EngineError> {
        let reply = self.log.answer(&retry_request(moves, overrides));
        if reply.is_null() {
            return Ok(None); // Python's engine failed or timed out
        }
        let mv = &reply["move"];
        let cell = |i: usize| u8::try_from(mv[i].as_u64().expect("cell")).expect("small");
        Ok(Some(Thought {
            mv: Move::new(cell(0), cell(1)),
            ms: reply["ms"].as_f64().expect("ms"),
            path: reply["path"].as_str().map(str::to_owned),
        }))
    }
}

fn config(json: &Json) -> OracleConfig {
    let int = |key: &str| json[key].as_u64().expect("int");
    let float = |key: &str| json[key].as_f64().expect("float");
    OracleConfig {
        nodes: int("nodes"),
        time_s: float("time_s"),
        screen_nodes: int("screen_nodes"),
        screen_time_s: float("screen_time_s"),
        screen_moves: usize::try_from(int("screen_moves")).expect("small"),
    }
}

fn usize_of(json: &Json) -> usize {
    usize::try_from(json.as_u64().expect("int")).expect("small")
}

/// Review one fixture game on the replayed answers.
fn replay_game(game: &Json) -> GameReview {
    let logs = &game["logs"];
    let config = config(&game["config"]);
    let mut oracle = ReplayOracle {
        log: Log::new("oracle", &logs["oracle"]),
        config,
        brain_space: false,
    };
    let mut second = ReplayOracle {
        log: Log::new("second oracle", &logs["second"]),
        config,
        brain_space: true,
    };
    let mut a = ReplayRetry {
        log: Log::new("engine a", &logs["a"]),
        settings: None,
    };
    let mut b = ReplayRetry {
        log: Log::new("engine b", &logs["b"]),
        settings: None,
    };
    let use_second = game["second"].as_bool().expect("second");
    let mut review = review_game(
        usize_of(&game["index"]),
        record(&game["record"]),
        usize_of(&game["opening_len"]),
        &mut oracle,
        use_second.then_some(&mut second as &mut dyn Oracle),
        usize_of(&game["size"]),
    )
    .expect("replayed answers never fail");
    let rules = Settle {
        escalate: game["escalate"].as_bool().expect("escalate"),
        timeout: Duration::from_secs_f64(game["timeout_s"].as_f64().expect("timeout")),
    };
    settle(&mut review, &mut oracle, &mut a, &mut b, rules).expect("replayed answers never fail");
    for log in [&oracle.log, &second.log, &a.log, &b.log] {
        log.assert_done();
    }
    review
}

fn to_json(value: &PyJson) -> Json {
    serde_json::from_str(&value.dumps_indent(1)).expect("PyJson writes JSON")
}

/// Every case of `review.json`: the requests, the oracle statuses, the
/// blunders, the progress lines, both reports and the `--out` file.
#[test]
fn reviews_equal_python_s_on_recorded_answers() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    let (mut kinds, mut grades, mut verdicts) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for case in cases {
        let id = case["id"].as_str().expect("id");
        let games = case["games"].as_array().expect("games");
        let reviews: Vec<GameReview> = games.iter().map(replay_game).collect();
        for (review, game) in reviews.iter().zip(games) {
            let statuses: Vec<Json> = review
                .statuses
                .iter()
                .map(|s| {
                    s.map_or(Json::Null, |(status, mv)| {
                        serde_json::json!([status.as_str(), mv.map(|(r, c)| [r, c])])
                    })
                })
                .collect();
            assert_eq!(Json::Array(statuses), game["statuses"], "{id}: statuses");
            let blunders: Vec<Json> = review
                .blunders
                .iter()
                .map(|b| to_json(&blunder_json(b)))
                .collect();
            assert_eq!(Json::Array(blunders), game["blunders"], "{id}: blunders");
            for b in &review.blunders {
                kinds.insert(b.kind.key());
                grades.insert(b.verdict.key());
            }
        }
        let lines: Vec<String> = reviews
            .iter()
            .enumerate()
            .map(|(i, r)| game_line(r, i + 1, reviews.len()))
            .collect();
        assert_eq!(
            serde_json::json!(lines),
            case["lines"],
            "{id}: progress lines"
        );
        let labels = case["labels"].as_array().expect("labels");
        let (a, b) = (
            labels[0].as_str().expect("a"),
            labels[1].as_str().expect("b"),
        );
        assert_eq!(
            format_report(a, b, &reviews, true),
            case["report"].as_str().expect("report"),
            "{id}: report"
        );
        assert_eq!(
            format_report(a, b, &reviews, false),
            case["report_plain"].as_str().expect("report"),
            "{id}: report without boards"
        );
        assert_eq!(
            review_json(a, b, &reviews),
            case["payload"].as_str().expect("payload"),
            "{id}: file"
        );
        let status = verdict(&tally(&reviews)).0.as_str();
        assert_eq!(
            status,
            case["verdict"].as_str().expect("verdict"),
            "{id}: verdict"
        );
        verdicts.insert(status);
    }
    assert_eq!(
        kinds,
        Kind::ALL.iter().map(|k| k.key()).collect(),
        "every blunder kind occurs"
    );
    assert_eq!(
        grades,
        BTreeSet::from(["bug", "disputed", "tuning", "unclassified"]),
        "every classification occurs"
    );
    assert_eq!(
        verdicts,
        BTreeSet::from(["FAIL", "PASS", "WARN"]),
        "every verdict line occurs"
    );
    assert!(cases.len() >= 39, "{} cases", cases.len());
}

/// `escalations()` for the settings tables of every brain type.
#[test]
fn escalations_equal_python_s() {
    let fixture = fixture();
    let tables = fixture["escalations"].as_array().expect("escalations");
    let mut types = BTreeSet::new();
    for table in tables {
        let brain_type = table[0].as_str().expect("type");
        let settings = table[1].as_object().expect("settings");
        let expected: Vec<(String, String)> = table[2]
            .as_array()
            .expect("variants")
            .iter()
            .map(|v| {
                (
                    v[0].as_str().expect("name").to_owned(),
                    v[1].as_str().expect("overrides").to_owned(),
                )
            })
            .collect();
        let actual: Vec<(String, String)> = escalations(brain_type, settings)
            .expect("valid settings")
            .into_iter()
            .map(|(name, overrides)| {
                (
                    name.to_owned(),
                    Json::Object(overrides.to_json()).to_string(),
                )
            })
            .collect();
        assert_eq!(actual, expected, "{brain_type} {settings:?}");
        types.insert(brain_type);
    }
    assert_eq!(
        types,
        BTreeSet::from([
            "alphabeta",
            "alphabeta_basic",
            "minimax",
            "negamax",
            "random",
            "threat"
        ])
    );
}

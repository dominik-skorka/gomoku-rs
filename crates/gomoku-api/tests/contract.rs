//! The answers of the server against the `OpenAPI` document it serves, from
//! which clients are generated.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use gomoku_core::settings::Settings;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const PROBLEM: &str = "application/problem+json";

const CONFIG: &str = "[brains.broken]\ntype = \"alphabeta\"\ndepth = 99\n";

fn app(config: &str) -> Router {
    let settings = Settings::from_toml_str(config).unwrap();
    gomoku_api::router(settings, NonZeroUsize::MIN, None).unwrap()
}

async fn document() -> Value {
    let request = Request::get("/v1/openapi.json")
        .body(Body::empty())
        .unwrap();
    let response = app("").oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

/// What `part` of the document says, also when it refers to another part.
fn resolved<'d>(document: &'d Value, part: &'d Value) -> &'d Value {
    match part["$ref"].as_str() {
        Some(path) => document.pointer(path.strip_prefix('#').unwrap()).unwrap(),
        None => part,
    }
}

/// Every `$ref` in `value`.
fn references(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            found.extend(
                fields
                    .get("$ref")
                    .map(|path| path.as_str().unwrap().to_owned()),
            );
            fields.values().for_each(|value| references(value, found));
        }
        Value::Array(items) => items.iter().for_each(|item| references(item, found)),
        _ => {}
    }
}

/// Adds to `problems` where `value` does not fit `schema` of the document, or
/// has a field that is not described. Knows the keywords that the document
/// uses and fails on any other, so that none is passed over.
fn check(document: &Value, schema: &Value, value: &Value, at: &str, problems: &mut Vec<String>) {
    let mut wrong = |text: String| problems.push(format!("{at}: {text}"));
    let limit = |limit: &Value| limit.as_f64().unwrap();
    let schema_of = schema.as_object().unwrap();
    for (keyword, rule) in schema_of {
        match keyword.as_str() {
            "type" if !has_type(value, rule.as_str().unwrap()) => wrong(format!("not {rule}")),
            "enum" if !rule.as_array().unwrap().contains(value) => wrong(format!("not in {rule}")),
            "minimum" if value.as_f64() < Some(limit(rule)) => wrong(format!("below {rule}")),
            "maximum" if value.as_f64() > Some(limit(rule)) => wrong(format!("above {rule}")),
            "format" if !is_date(value) => wrong(format!("not a {rule}")),
            "format" => assert_eq!(rule, "date"),
            "required" => {
                let names = rule.as_array().unwrap().iter();
                for name in names.filter(|name| value[name.as_str().unwrap()].is_null()) {
                    // No required field of this API may be null.
                    wrong(format!("no {name}"));
                }
            }
            "description"
            | "default"
            | "readOnly"
            | "type"
            | "enum"
            | "minimum"
            | "maximum"
            | "properties"
            | "additionalProperties"
            | "items"
            | "anyOf"
            | "$ref" => {}
            other => panic!("{at}: the test does not know {other}"),
        }
    }
    if schema_of.contains_key("$ref") {
        check(document, resolved(document, schema), value, at, problems);
    }
    if let Some(options) = schema["anyOf"].as_array() {
        let fits = options.iter().any(|option| {
            let mut problems = Vec::new();
            check(document, option, value, at, &mut problems);
            problems.is_empty()
        });
        if !fits {
            problems.push(format!("{at}: fits no part of {}", schema["anyOf"]));
        }
    }
    for (index, item) in value.as_array().into_iter().flatten().enumerate() {
        check(
            document,
            &schema["items"],
            item,
            &format!("{at}/{index}"),
            problems,
        );
    }
    // Free fields, such as the settings of a brain, are not looked at.
    let is_free = schema["additionalProperties"] == true || schema["type"] != "object";
    for (name, field) in value.as_object().filter(|_| !is_free).into_iter().flatten() {
        let at = format!("{at}/{name}");
        match schema["properties"].get(name) {
            Some(schema) => check(document, schema, field, &at, problems),
            None => problems.push(format!("{at}: not described")),
        }
    }
}

fn has_type(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        other => panic!("the test does not know the type {other}"),
    }
}

/// `YYYY-MM-DD`.
fn is_date(value: &Value) -> bool {
    let parts: Vec<_> = value.as_str().unwrap_or_default().split('-').collect();
    let digits = |text: &&str| text.bytes().all(|byte| byte.is_ascii_digit());
    parts.iter().all(digits) && parts.iter().map(|part| part.len()).eq([4, 2, 2])
}

fn problems(document: &Value, schema: &Value, value: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    check(document, schema, value, "#", &mut problems);
    problems
}

fn check_schema(document: &Value, schema: &Value, body: &Value, context: &str) {
    let problems = problems(document, schema, body);
    assert!(problems.is_empty(), "{context}: {problems:?}");
}

/// The other tests are worth something only if the check finds these.
#[tokio::test]
async fn a_reply_that_does_not_fit_is_found() {
    let document = document().await;
    let found = |name: &str, value: Value| {
        let schema = json!({"$ref": format!("#/components/schemas/{name}")});
        problems(&document, &schema, &value)
    };
    let version = |field: &str, value: Value| {
        let mut version = json!({
            "version": "v1", "path": "/v1", "openapi": "/v1/openapi.json", "status": "stable",
            "released": "2026-12-31", "deprecated": null, "sunset": null, "successor": null,
        });
        version[field] = value;
        found("VersionInfo", version)
    };
    assert_eq!(version("path", json!("/v1")), [""; 0]);
    assert_eq!(version("path", json!(1)), ["#/path: not \"string\""]);
    assert_eq!(
        version("status", json!("new"))[0],
        "#/status: not in [\"stable\",\"deprecated\"]"
    );
    assert_eq!(
        version("released", json!("today")),
        ["#/released: not a \"date\""]
    );
    assert_eq!(version("extra", json!(1)), ["#/extra: not described"]);
    assert_eq!(version("sunset", json!(1)).len(), 1, "anyOf");
    let cell = |row: i32| json!({"row": row, "col": 0, "position": "A1"});
    assert_eq!(found("Move", cell(-1)), ["#/row: below 0.0"]);
    assert_eq!(
        found("Move", json!({"row": 0, "col": 0})),
        ["#: no \"position\""]
    );
    assert_eq!(found("Board", json!({"size": 26})), ["#/size: above 25.0"]);
    assert_eq!(
        found("Board", json!({"grid": [[0, 3]]})),
        ["#/grid/0/1: not in [0,1,2]"]
    );
}

fn request_schema(operation: &Value) -> &Value {
    let schema = &operation["requestBody"]["content"]["application/json"]["schema"];
    assert!(schema.is_object(), "no request body: {operation}");
    schema
}

/// Sends the request and checks the reply against the document; the status
/// and the body.
async fn call(
    app: &Router,
    document: &Value,
    method: &str,
    path: &str,
    body: &Value,
) -> (u16, Value) {
    let text = match body {
        Value::Null => String::new(),
        Value::String(raw) => raw.clone(),
        body => body.to_string(),
    };
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(text))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let reply = response.into_body().collect().await.unwrap().to_bytes();
    let reply: Value = serde_json::from_slice(&reply).unwrap();

    let context = format!("{method} {path}: {status} {reply}");
    let content_type = headers[header::CONTENT_TYPE].to_str().unwrap();
    let expected = if status == 200 {
        "application/json"
    } else {
        PROBLEM
    };
    assert_eq!(content_type, expected, "{context}");
    let template = match path.strip_prefix("/v1/brains/") {
        Some(_) => "/v1/brains/{name}/settings",
        None => path,
    };
    let operation = &document["paths"][template][method.to_lowercase()];
    if status == 200 && *body != Value::Null {
        // What the server takes, a client must be able to send.
        check_schema(document, request_schema(operation), body, &context);
    }
    if operation.is_null() {
        // Not in the document, e.g. an unknown path: still the same schema.
        let schema = json!({"$ref": "#/components/schemas/Problem"});
        check_schema(document, &schema, &reply, &context);
    } else {
        let described = resolved(document, &operation["responses"][status.to_string()]);
        let schema = &described["content"][content_type]["schema"];
        assert!(schema.is_object(), "not described: {context}");
        check_schema(document, schema, &reply, &context);
        let retry = headers.get(header::RETRY_AFTER);
        let described = &described["headers"]["Retry-After"]["schema"];
        assert_eq!(retry.is_some(), described.is_object(), "{context}");
        if let Some(retry) = retry {
            let seconds: u64 = retry.to_str().unwrap().parse().unwrap();
            assert!(seconds >= 1, "{context}");
        }
    }
    if status != 200 {
        assert_eq!(reply["status"], status, "{context}");
    }
    (status, reply)
}

fn move_of(brain: &str, overrides: &Value) -> Value {
    json!({"board": {"size": 5}, "side_to_move": 1, "brain": brain, "brain_overrides": overrides})
}

fn game_of(brain: &str, size: usize, win_length: usize) -> Value {
    let mut body = move_of(brain, &json!({}));
    body["board"]["size"] = json!(size);
    body["win_length"] = json!(win_length);
    body
}

/// Whatever the board: each brain would look for five in a row.
#[tokio::test]
async fn a_brain_plays_only_its_game() {
    let document = document().await;
    let app = app("[brains.minimax]\ntype = \"minimax\"\ndepth = 1\n\
                   [brains.negamax]\ntype = \"negamax\"\ndepth = 1\n\
                   [api]\nrate_limit_compute = \"\"\nmax_time_limit_s = 0.2\n");
    for brain in ["alphabeta", "minimax", "negamax", "random", "threat"] {
        for (size, win_length, plays) in [
            (3, 3, false),
            (4, 4, false),
            (4, 5, false),
            (5, 4, false),
            (9, 6, false),
            (5, 5, true),
        ] {
            let body = game_of(brain, size, win_length);
            let (status, reply) = call(&app, &document, "POST", "/v1/move", &body).await;
            let game = format!("{brain}, {win_length} on {size}: {reply}");
            assert_eq!(status, if plays { 200 } else { 422 }, "{game}");
            if !plays {
                assert_eq!(reply["code"], "unsupported_game", "{game}");
            }
        }
    }
    let (_, reply) = call(
        &app,
        &document,
        "POST",
        "/v1/move",
        &game_of("random", 3, 3),
    )
    .await;
    let detail = "brain \"random\" does not play 3 in a row on a 3x3 board";
    assert_eq!(reply["detail"], detail);
}

#[tokio::test]
async fn tictactoe_is_listed_and_plays_its_own_game_only() {
    let document = document().await;
    let app = app("");
    let (_, listed) = call(&app, &document, "GET", "/v1/brains", &json!(null)).await;
    let brains = listed["brains"].as_array().unwrap();
    let brain = brains.iter().find(|brain| brain["name"] == "tictactoe");
    let strength = &brain.unwrap()["settings_schema"]["properties"]["strength"];
    assert_eq!(strength["default"], "hard");
    assert_eq!(strength["pattern"], "^(easy|medium|hard)$");

    for strength in ["easy", "medium", "hard"] {
        let mut body = game_of("tictactoe", 3, 3);
        body["brain_overrides"] = json!({"strength": strength});
        // Black has two in the first row, and White's only good move is there.
        body["board"]["grid"] = json!([[1, 1, 0], [0, 2, 0], [0, 0, 0]]);
        body["side_to_move"] = json!(2);
        let (status, reply) = call(&app, &document, "POST", "/v1/move", &body).await;
        assert_eq!(status, 200, "{strength}: {reply}");
        assert_eq!(reply["settings"], json!({"strength": strength}));
        if strength != "easy" {
            assert_eq!(reply["move"]["position"], "C1", "{strength}");
        }
    }
    for (size, win_length) in [(4, 3), (5, 3), (15, 5)] {
        let body = game_of("tictactoe", size, win_length);
        let (status, reply) = call(&app, &document, "POST", "/v1/move", &body).await;
        let code = reply["code"].as_str();
        assert_eq!((status, code), (422, Some("unsupported_game")), "{size}");
    }
    let mut body = game_of("tictactoe", 3, 3);
    body["brain_overrides"] = json!({"strength": "expert"});
    let (status, reply) = call(&app, &document, "POST", "/v1/move", &body).await;
    assert_eq!(status, 422);
    assert_eq!(reply["code"], "invalid_brain_overrides");
}

#[tokio::test]
async fn replies_are_as_described() {
    let document = document().await;
    let app = app(CONFIG);
    for (method, path, body) in [
        ("GET", "/v1", json!(null)),
        ("GET", "/v1/brains", json!(null)),
        ("GET", "/v1/brains/threat/settings", json!(null)),
        (
            "POST",
            "/v1/brains/threat/settings",
            json!({"brain_overrides": {"depth": 2}}),
        ),
        (
            "POST",
            "/v1/move",
            move_of("alphabeta", &json!({"depth": 1})),
        ),
        (
            "POST",
            "/v1/evaluate",
            json!({"board": {}, "side_to_move": 2}),
        ),
    ] {
        let (status, reply) = call(&app, &document, method, path, &body).await;
        assert_eq!(status, 200, "{method} {path}: {reply}");
    }
}

/// Method, path, body, and the status and code of the refusal.
type Refusal = (&'static str, &'static str, Value, u16, &'static str);

const RANDOM: &str = "/v1/brains/random/settings";
const NOBODY: &str = "/v1/brains/nobody/settings";
const BROKEN: &str = "/v1/brains/broken/settings";

/// Paths, methods and brains that this server does not have.
fn missing() -> Vec<Refusal> {
    let nobody = move_of("nobody", &json!({}));
    vec![
        ("GET", "/v1/nothing", json!(null), 404, "not_found"),
        (
            "GET",
            "/v1/brains/%FF/settings",
            json!(null),
            404,
            "not_found",
        ),
        ("GET", "/v9/brains", json!(null), 404, "unsupported_version"),
        ("PUT", "/v1/move", json!(null), 405, "method_not_allowed"),
        ("POST", "/v1/move", nobody, 404, "unknown_brain"),
        ("GET", NOBODY, json!(null), 404, "unknown_brain"),
        ("POST", NOBODY, json!({}), 404, "unknown_brain"),
    ]
}

/// Bodies that are no request, and settings that do not fit.
fn invalid() -> Vec<Refusal> {
    let huge = json!(" ".repeat((256 << 10) + 1));
    let small = json!({"board": {"size": 1}});
    let empty_side = json!({"board": {}, "side_to_move": 0});
    let mut full = move_of("random", &json!({}));
    full["board"]["grid"] = json!(vec![vec![1; 5]; 5]);
    let tic_tac_toe = game_of("random", 3, 3);
    let tiny = json!({"board": {"size": 4}, "side_to_move": 1});
    let broken = move_of("broken", &json!({}));
    let deep = move_of("alphabeta", &json!({"depth": 99}));
    let book = json!({"brain_overrides": {"opening_book": "x"}});
    let alphabeta = "/v1/brains/alphabeta/settings";
    vec![
        ("POST", "/v1/move", huge.clone(), 413, "body_too_large"),
        ("POST", "/v1/evaluate", huge.clone(), 413, "body_too_large"),
        ("POST", RANDOM, huge, 413, "body_too_large"),
        ("POST", "/v1/move", json!("{"), 422, "invalid_body"),
        ("POST", "/v1/move", small, 422, "invalid_body"),
        ("POST", "/v1/evaluate", json!({}), 422, "invalid_body"),
        ("POST", RANDOM, json!([]), 422, "invalid_body"),
        (
            "POST",
            "/v1/evaluate",
            empty_side,
            422,
            "invalid_side_to_move",
        ),
        ("POST", "/v1/move", full, 422, "board_full"),
        ("POST", "/v1/move", tic_tac_toe, 422, "unsupported_game"),
        ("POST", "/v1/evaluate", tiny, 422, "unsupported_game"),
        ("GET", BROKEN, json!(null), 422, "brain_resolution_failed"),
        ("POST", BROKEN, json!({}), 422, "brain_resolution_failed"),
        ("POST", "/v1/move", broken, 422, "brain_resolution_failed"),
        ("POST", "/v1/move", deep, 422, "invalid_brain_overrides"),
        ("POST", alphabeta, book, 422, "invalid_brain_overrides"),
    ]
}

#[tokio::test]
async fn refusals_are_as_described() {
    let document = document().await;
    let app = app(CONFIG);
    for (method, path, body, status, code) in missing().into_iter().chain(invalid()) {
        let (actual, reply) = call(&app, &document, method, path, &body).await;
        assert_eq!(
            (actual, &reply["code"]),
            (status, &json!(code)),
            "{path}: {reply}"
        );
    }
}

#[tokio::test]
async fn every_endpoint_may_refuse_too_many_requests() {
    let document = document().await;
    let app = app("[api]\nrate_limit_default = \"1/hour\"\n");
    for (method, path) in [
        ("GET", "/v1"),
        ("GET", "/v1/brains"),
        ("GET", RANDOM),
        ("POST", RANDOM),
        ("POST", "/v1/move"),
        ("POST", "/v1/evaluate"),
    ] {
        call(&app, &document, method, path, &json!(null)).await;
        let (status, reply) = call(&app, &document, method, path, &json!(null)).await;
        let expected = json!("rate_limit_exceeded");
        assert_eq!((status, &reply["code"]), (429, &expected), "{path}");
    }
}

/// One search runs, and most of the other requests wait in vain.
#[tokio::test]
async fn a_busy_server_is_as_described() {
    let document = document().await;
    let app = app("[api]\nmax_time_limit_s = 0.2\nmax_parallel_searches = 1\n");
    let mut long = move_of("alphabeta", &json!({"depth": 10, "max_candidates": 60}));
    let mut grid = vec![vec![0; 15]; 15];
    for (row, col, stone) in [(7, 7, 1), (7, 8, 2), (8, 6, 1), (6, 8, 2)] {
        grid[row][col] = stone;
    }
    long["board"] = json!({"size": 15, "grid": grid});
    let mut searches = tokio::task::JoinSet::new();
    for _ in 0..12 {
        let (app, document, long) = (app.clone(), document.clone(), long.clone());
        searches.spawn(async move { call(&app, &document, "POST", "/v1/move", &long).await });
    }
    let replies = searches.join_all().await;
    let refused: Vec<_> = replies
        .iter()
        .filter(|(status, _)| *status != 200)
        .collect();
    assert!(refused.len() >= 5, "{} refused", refused.len());
    for (status, reply) in refused {
        assert_eq!((*status, &reply["code"]), (429, &json!("server_busy")));
    }
}

#[tokio::test]
async fn the_document_lists_every_code() {
    let refusals = missing().into_iter().chain(invalid());
    let mut codes: BTreeSet<_> = refusals.map(|(.., code)| code).collect();
    // The two tests above, and the one in `error.rs`.
    codes.extend(["rate_limit_exceeded", "server_busy", "internal_error"]);
    let document = document().await;
    let code = &document["components"]["schemas"]["Problem"]["properties"]["code"];
    let text = code["description"].as_str().unwrap();
    // Every second part is in backticks.
    let named = text.split('`').skip(1).step_by(2);
    let listed: BTreeSet<_> = named.filter(|name| *name != "status").collect();
    assert_eq!(listed, codes);
}

/// The document and the server must agree on which requests are valid.
#[tokio::test]
async fn requests_are_as_described() {
    let document = document().await;
    let app = app("");
    let position = json!({"board": {"size": 5}, "side_to_move": 1});
    let with = |body: &Value, field: &str, value: Value| {
        let mut body = body.clone();
        body[field] = value;
        body
    };
    let request = with(&position, "brain", json!("random"));
    let settings = json!({"brain_overrides": {}});
    let mut cases = vec![
        ("/v1/move", request.clone(), true),
        (
            "/v1/move",
            with(&request, "brain_overrides", json!({})),
            true,
        ),
        (
            "/v1/move",
            with(&request, "brain_overrides", json!(null)),
            true,
        ),
        (
            "/v1/move",
            with(&request, "brain_overrides", json!(1)),
            false,
        ),
        ("/v1/move", with(&request, "brain", json!(1)), false),
        ("/v1/evaluate", position.clone(), true),
        (RANDOM, settings.clone(), true),
        (RANDOM, json!({}), true),
        (RANDOM, json!({"brain_overrides": null}), true),
        (RANDOM, json!({"brain_overrides": 1}), false),
    ];
    for (path, body) in [("/v1/move", &request), ("/v1/evaluate", &position)] {
        for name in body.as_object().unwrap().keys() {
            let mut body = body.clone();
            body.as_object_mut().unwrap().remove(name);
            cases.push((path, body, false));
        }
        // 3 and 4 are boards, but not for these brains: see `unsupported_game`.
        for (size, valid) in [(2, false), (5, true), (25, true), (26, false)] {
            cases.push((path, with(body, "board", json!({"size": size})), valid));
        }
        for (cell, valid) in [(0, true), (1, true), (2, true), (3, false), (-1, false)] {
            let mut grid = vec![vec![0; 5]; 5];
            grid[2][2] = cell;
            let board = json!({"size": 5, "grid": grid});
            cases.push((path, with(body, "board", board), valid));
        }
        for (side, valid) in [(1, true), (2, true), (3, false)] {
            cases.push((path, with(body, "side_to_move", json!(side)), valid));
        }
    }
    for length in [json!(2), json!(26), json!(null), json!(4.5)] {
        cases.push(("/v1/move", with(&request, "win_length", length), false));
    }
    // With every field that the server takes.
    let whole = with(&request, "brain_overrides", json!({}));
    let whole = with(&whole, "win_length", json!(5));
    cases.push(("/v1/move", whole.clone(), true));
    for (path, body) in [
        ("/v1/move", &whole),
        ("/v1/evaluate", &position),
        (RANDOM, &settings),
    ] {
        cases.push((path, with(body, "extra", json!(1)), false));
        let template = path.replace("/random/", "/{name}/");
        let schema = request_schema(&document["paths"][template]["post"]);
        let closed = &resolved(&document, schema)["additionalProperties"];
        assert_eq!(closed, false, "{path}: unknown fields are refused");
        let names = |fields: &Value| -> BTreeSet<String> {
            fields.as_object().unwrap().keys().cloned().collect()
        };
        let described = &resolved(&document, schema)["properties"];
        assert_eq!(names(described), names(body), "{path}");
    }
    for (path, body, valid) in cases {
        let (status, _) = call(&app, &document, "POST", path, &body).await;
        assert_eq!(status, if valid { 200 } else { 422 }, "{path}: {body}");
        let template = path.replace("/random/", "/{name}/");
        let schema = request_schema(&document["paths"][template]["post"]);
        let problems = problems(&document, schema, &body);
        assert_eq!(problems.is_empty(), valid, "{path}: {body}: {problems:?}");
    }
}

#[tokio::test]
async fn move_diagnostics_are_no_field() {
    let document = document().await;
    for value in [json!(false), json!(true), json!(null)] {
        let mut body = move_of("random", &json!({}));
        body["diagnostics"] = value;
        let (status, reply) = call(&app(""), &document, "POST", "/v1/move", &body).await;
        assert_eq!(status, 422);
        let expected = json!([
            {"pointer": "#/diagnostics", "code": "extra_forbidden", "detail": "unknown field"}
        ]);
        assert_eq!(reply["errors"], expected);
    }
}

#[tokio::test]
async fn the_document_is_whole() {
    let document = document().await;
    let paths = document["paths"].as_object().unwrap();
    let operations = paths.iter().flat_map(|(path, methods)| {
        let methods = methods.as_object().unwrap().iter();
        methods.map(move |(method, operation)| {
            (
                operation["operationId"].as_str().unwrap(),
                method.as_str(),
                path.as_str(),
            )
        })
    });
    // Generated clients name their methods after these.
    let expected = [
        ("checkBrainSettings", "post", "/v1/brains/{name}/settings"),
        ("chooseMove", "post", "/v1/move"),
        ("evaluate", "post", "/v1/evaluate"),
        ("getBrainSettings", "get", "/v1/brains/{name}/settings"),
        ("getVersion", "get", "/v1"),
        ("listBrains", "get", "/v1/brains"),
    ];
    assert_eq!(operations.collect::<BTreeSet<_>>(), expected.into());

    // Every part is used, and every part used is there.
    let mut used = BTreeSet::new();
    references(&document, &mut used);
    let components = document["components"].as_object().unwrap().iter();
    let there = components.flat_map(|(kind, parts)| {
        let names = parts.as_object().unwrap().keys();
        names.map(move |name| format!("#/components/{kind}/{name}"))
    });
    assert_eq!(there.collect::<BTreeSet<_>>(), used);
}

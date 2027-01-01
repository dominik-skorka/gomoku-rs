//! Behaviour of the server around the moves: health, headers, waiting
//! searches, body limit, clients.

use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use gomoku_core::settings::Settings;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::ServiceExt;

/// Longer than any reply that needs no search takes.
const SEARCH_TIME: Duration = Duration::from_millis(1500);

/// How long a search may take to stop after its client has gone: 0.5 s in a
/// release build, more in a debug build on a busy machine.
const SOON: Duration = Duration::from_millis(if cfg!(debug_assertions) { 3000 } else { 500 });

/// A server where every `alphabeta` search takes [`SEARCH_TIME`].
fn app(parallel_searches: usize) -> Router {
    let api = format!("max_time_limit_s = {}", SEARCH_TIME.as_secs_f64());
    app_with(&format!("[api]\n{api}\n"), parallel_searches)
}

fn app_with(settings: &str, parallel_searches: usize) -> Router {
    gomoku_api::router(
        Settings::from_toml_str(settings).unwrap(),
        NonZeroUsize::new(parallel_searches).unwrap(),
        None,
    )
    .unwrap()
}

/// A search far deeper than the time limit allows.
fn long_search() -> Request<Body> {
    post_move(body_of_long_search().to_string())
}

fn body_of_long_search() -> Value {
    let mut grid = vec![vec![0; 15]; 15];
    for (row, col, stone) in [(7, 7, 1), (7, 8, 2), (8, 6, 1), (6, 8, 2), (9, 9, 1)] {
        grid[row][col] = stone;
    }
    json!({
        "board": {"size": 15, "grid": grid},
        "side_to_move": 2,
        "brain": "alphabeta",
        "brain_overrides": {"depth": 10, "max_candidates": 60},
    })
}

fn body_of_quick_move() -> Value {
    json!({"board": {}, "side_to_move": 1, "brain": "random"})
}

fn quick_move() -> Request<Body> {
    post_move(body_of_quick_move().to_string())
}

fn post_move(body: String) -> Request<Body> {
    post("/v1/move", body)
}

fn post(path: &str, body: String) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap()
}

async fn send(app: &Router, request: Request<Body>) -> Response {
    app.clone().oneshot(request).await.unwrap()
}

async fn json_of(response: Response) -> Value {
    let body = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

// One thread runs the server, so a search on it would block `/healthz`.
#[tokio::test]
async fn health_answers_during_a_search() {
    let app = app(1);
    let search = tokio::spawn({
        let app = app.clone();
        async move { send(&app, long_search()).await.status() }
    });
    tokio::time::sleep(SEARCH_TIME / 5).await;
    let response = send(&app, get("/healthz")).await;
    assert!(!search.is_finished(), "the search ended too early");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_of(response).await, json!({"status": "ok"}));
    assert_eq!(search.await.unwrap(), StatusCode::OK);
}

#[tokio::test]
async fn searches_wait_for_a_free_slot_and_keep_their_time() {
    let app = app(1);
    let start = Instant::now();
    let (first, second) = tokio::join!(send(&app, long_search()), send(&app, long_search()));
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(second.status(), StatusCode::OK);
    // One after the other, each with its whole time limit.
    assert!(start.elapsed() >= SEARCH_TIME * 2, "{:?}", start.elapsed());
}

#[tokio::test]
async fn a_request_that_waits_too_long_is_told_that_the_server_is_busy() {
    let app = app(1);
    let start = Instant::now();
    let mut searches = tokio::task::JoinSet::new();
    for _ in 0..4 {
        let app = app.clone();
        searches.spawn(async move { (send(&app, long_search()).await, start.elapsed()) });
    }
    let mut served = 0;
    for (reply, after) in searches.join_all().await {
        if reply.status() == StatusCode::OK {
            served += 1;
            continue;
        }
        assert_eq!(reply.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(reply.headers()[header::RETRY_AFTER], "5");
        assert!(after > SEARCH_TIME, "refused after {after:?}");
        assert_eq!(json_of(reply).await["code"], "server_busy");
    }
    // One that ran, one that waited for it, and two that waited in vain.
    assert_eq!(served, 2);
}

#[tokio::test]
async fn without_a_time_limit_a_request_waits_as_long_as_it_takes() {
    let app = app_with("[api]\nmax_time_limit_s = 0\n", 1);
    let mut search = body_of_long_search();
    search["brain_overrides"]["time_limit_s"] = json!(SEARCH_TIME.as_secs_f64());
    let search = || post_move(search.to_string());
    let (first, second) = tokio::join!(send(&app, search()), send(&app, search()));
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(second.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_settings_say_how_many_searches_run_at_once() {
    let time = SEARCH_TIME.as_secs_f64();
    let settings = format!(
        "[api]\nmax_time_limit_s = {time}\nmax_parallel_searches = 2\nmax_searches_per_client = 2\n"
    );
    let app = app_with(&settings, 1);
    let start = Instant::now();
    let (first, second) = tokio::join!(send(&app, long_search()), send(&app, long_search()));
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(second.status(), StatusCode::OK);
    assert!(start.elapsed() < SEARCH_TIME * 2, "{:?}", start.elapsed());
}

/// Without the limit these take hours. Generous, because the machine may be
/// busy; `parity_search_timeout.rs` checks the exact stop.
#[tokio::test]
async fn the_deepest_full_width_searches_end() {
    let app = app_with("[api]\nmax_time_limit_s = 0.2\n", 1);
    for brain in ["minimax", "negamax"] {
        for size in [15, 25] {
            let mut grid = vec![vec![0; size]; size];
            for (row, col, stone) in [(7, 7, 1), (7, 8, 2), (8, 6, 1), (6, 8, 2)] {
                grid[row][col] = stone;
            }
            let body = json!({
                "board": {"size": size, "grid": grid},
                "side_to_move": 1,
                "brain": brain,
                "brain_overrides": {"depth": 10, "time_limit_s": 0},
            });
            let start = Instant::now();
            let reply = send(&app, post_move(body.to_string())).await;
            assert_eq!(reply.status(), StatusCode::OK);
            assert_eq!(json_of(reply).await["settings"]["time_limit_s"], 0.2);
            assert!(start.elapsed() < Duration::from_secs(5), "{brain}, {size}");
        }
    }
}

/// Two searches of one client, one after the other although there are two
/// places: half of them are one client's.
#[tokio::test]
async fn a_client_has_half_of_the_places_by_default() {
    let app = app(2);
    let start = Instant::now();
    let (first, second) = tokio::join!(send(&app, long_search()), send(&app, long_search()));
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(second.status(), StatusCode::OK);
    assert!(start.elapsed() >= SEARCH_TIME * 2, "{:?}", start.elapsed());
}

/// One client sends more searches than one place can serve in time: some of
/// them are refused, while another client is served.
#[tokio::test]
async fn a_busy_client_does_not_keep_others_from_being_served() {
    let app = app(1);
    let from = |last: u8, mut request: Request<Body>| {
        let peer = SocketAddr::from(([192, 0, 2, last], 5000));
        request.extensions_mut().insert(ConnectInfo(peer));
        let app = app.clone();
        async move { send(&app, request).await }
    };
    let mut busy = tokio::task::JoinSet::new();
    for _ in 0..4 {
        busy.spawn(from(1, long_search()));
    }
    tokio::time::sleep(SEARCH_TIME / 5).await;
    let start = Instant::now();
    assert_eq!(from(2, quick_move()).await.status(), StatusCode::OK);
    assert!(start.elapsed() < SEARCH_TIME, "{:?}", start.elapsed());
    let mut refused = 0;
    for reply in busy.join_all().await {
        if reply.status() == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(json_of(reply).await["code"], "server_busy");
            refused += 1;
        }
    }
    assert!(refused >= 1);
}

/// A server on a port of its own, with one place for searches.
async fn listen(settings: &str) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = app_with(settings, 1).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

/// Sends a move over a connection of its own.
async fn connect(address: SocketAddr, body: &Value) -> TcpStream {
    let body = body.to_string();
    let length = body.len();
    let head = "POST /v1/move HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
                Content-Type: application/json\r\n";
    let request = format!("{head}Content-Length: {length}\r\n\r\n{body}");
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    stream
}

/// Asks for a random move. Returns how long it took.
async fn quick_move_over_tcp(address: SocketAddr) -> Duration {
    let start = Instant::now();
    let mut stream = connect(address, &body_of_quick_move()).await;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    start.elapsed()
}

/// The server has no time limit here, so without the connection a search
/// would go on for minutes.
#[tokio::test]
async fn a_closed_connection_stops_its_search() {
    let address = listen("[api]\nmax_time_limit_s = 0\nrate_limit_compute = \"\"\n").await;
    let wide = json!({"depth": 10, "max_candidates": 60, "time_limit_s": 0});
    for (brain, overrides) in [
        ("minimax", json!({"depth": 10, "time_limit_s": 0})),
        ("negamax", json!({"depth": 10, "time_limit_s": 0})),
        ("alphabeta", wide.clone()),
        (
            "alphabeta",
            json!({"depth": 10, "max_candidates": 60, "time_limit_s": 300}),
        ),
        (
            "threat",
            json!({"time_limit_s": 0, "probe_threads": 4, "fallback": wide}),
        ),
    ] {
        let mut body = body_of_long_search();
        body["brain"] = json!(brain);
        body["brain_overrides"] = overrides;
        let abandoned = connect(address, &body).await;
        let running = tokio::time::timeout(SEARCH_TIME / 5, quick_move_over_tcp(address)).await;
        assert!(running.is_err(), "{brain} left its place by itself");
        drop(abandoned);
        let took = quick_move_over_tcp(address).await;
        assert!(took < SOON, "{brain}: {took:?}");
    }
}

/// A client that leaves while it waits is not served later.
#[tokio::test]
async fn a_closed_connection_loses_its_turn() {
    let address = listen("[api]\nmax_time_limit_s = 0\nrate_limit_compute = \"\"\n").await;
    // Endless, so that one that is served later would keep the place.
    let mut search = body_of_long_search();
    search["brain_overrides"]["time_limit_s"] = json!(0);
    let running = connect(address, &search).await;
    tokio::time::sleep(SEARCH_TIME / 10).await;
    let waiting = connect(address, &search).await;
    tokio::time::sleep(SEARCH_TIME / 10).await;
    drop(waiting);
    tokio::time::sleep(SEARCH_TIME / 10).await;
    drop(running);
    let took = quick_move_over_tcp(address).await;
    assert!(took < SOON, "{took:?}");
}

#[tokio::test]
async fn unknown_paths_and_methods() {
    let app = app(1);
    let response = send(&app, get("/v1/nothing")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "not_found");
    let mut wrong_method = post_move(String::new());
    *wrong_method.method_mut() = Method::PUT;
    let response = send(&app, wrong_method).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[header::ALLOW], "POST");
    assert_eq!(json_of(response).await["code"], "method_not_allowed");
}

#[tokio::test]
async fn a_huge_body_is_refused() {
    let response = send(&app(1), post_move(" ".repeat((256 << 10) + 1))).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(response).await["code"], "body_too_large");
}

#[tokio::test]
async fn every_reply_has_a_request_id() {
    let app = app(1);
    let id_of = async |path: &str, id: Option<&str>| {
        let mut request = get(path);
        if let Some(id) = id {
            request
                .headers_mut()
                .insert("x-request-id", id.parse().unwrap());
        }
        let response = send(&app, request).await;
        response.headers()["x-request-id"]
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(id_of("/healthz", Some("  game 7 ")).await, "game 7");
    assert_eq!(id_of("/nothing", Some("game 7")).await, "game 7");
    let long = "0123456789".repeat(7);
    assert_eq!(id_of("/healthz", Some(&long)).await, long[..64]);

    let mut created = Vec::new();
    for id in [None, None, Some("  "), Some("\u{7f}é")] {
        let Some(id) = id.filter(|id| !id.is_ascii()) else {
            created.push(id_of("/healthz", id).await);
            continue;
        };
        let mut request = get("/healthz");
        let value = axum::http::HeaderValue::from_bytes(&id.as_bytes()[1..]).unwrap();
        request.headers_mut().insert("x-request-id", value);
        let response = send(&app, request).await;
        created.push(response.headers()["x-request-id"].to_str().unwrap().into());
    }
    for id in &created {
        assert_eq!(id.len(), 32, "{id}");
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
    }
    created.sort_unstable();
    created.dedup();
    assert_eq!(created.len(), 4, "ids differ");
}

#[tokio::test]
async fn brain_names_in_a_path_are_decoded() {
    let app = app_with("[brains.\"zażółć 1\"]\ntype = \"negamax\"\n", 1);
    let path = "/v1/brains/za%C5%BC%C3%B3%C5%82%C4%87%201/settings";
    let response = send(&app, get(path)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_of(response).await["name"], "zażółć 1");

    let response = send(&app, get("/v1/brains/%FF/settings")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "not_found");
}

#[tokio::test]
async fn the_settings_of_a_brain_name_the_engine() {
    let toml = "[brains.quick]\ntype = \"alphabeta\"\ndepth = 2\n";
    for (given, shown) in [
        (Some("0123abc"), "0123abc"),
        (Some(""), "unknown"),
        (None, "unknown"),
    ] {
        let settings = Settings::from_toml_str(toml).unwrap();
        let app = gomoku_api::router(settings, NonZeroUsize::MIN, given).unwrap();
        let brains = json_of(send(&app, get("/v1/brains")).await).await;
        let brains = brains["brains"].as_array().unwrap().iter();
        let names = brains.map(|brain| brain["name"].as_str().unwrap());
        for name in names.chain(["quick"]) {
            let path = format!("/v1/brains/{name}/settings");
            let reply = json_of(send(&app, get(&path)).await).await;
            let version = env!("CARGO_PKG_VERSION");
            let engine = json!({"name": "gomoku-rs", "version": version, "revision": shown});
            assert_eq!(reply["engine"], engine, "{name}, {given:?}");
        }
    }
}

/// The reply to a request for a move of `brain` on a small empty board.
async fn moved(app: &Router, brain: &str, overrides: Value) -> Value {
    let body = json!({
        "board": {"size": 5},
        "side_to_move": 1,
        "brain": brain,
        "brain_overrides": overrides,
    });
    let response = send(app, post_move(body.to_string())).await;
    assert_eq!(response.status(), StatusCode::OK, "{brain}");
    json_of(response).await
}

const ALIASES: &str = "[brains.quick]\ntype = \"alphabeta\"\ndepth = 1\n\
                       [brains.threat]\ntype = \"threat\"\n\
                       [brains.threat.fallback]\ndepth = 2\n";

#[tokio::test]
async fn a_move_says_what_it_was_played_with() {
    let app = app_with(ALIASES, 1);
    for brain in [
        "alphabeta",
        "minimax",
        "negamax",
        "random",
        "threat",
        "quick",
    ] {
        let reply = moved(&app, brain, json!({})).await;
        let path = format!("/v1/brains/{brain}/settings");
        let configured = json_of(send(&app, get(&path)).await).await;
        for field in ["settings", "engine"] {
            assert_eq!(reply[field], configured[field], "{brain}: {field}");
        }
    }
}

#[tokio::test]
async fn a_move_shows_its_overrides_as_the_search_used_them() {
    let toml = format!("[api]\nmax_time_limit_s = 2.0\n{ALIASES}");
    let app = app_with(&toml, 1);

    let settings =
        &moved(&app, "quick", json!({"time_limit_s": 30, "lmr": true})).await["settings"];
    assert_eq!(settings["time_limit_s"], 2.0, "capped");
    assert_eq!(settings["lmr"], true, "from the request");
    assert_eq!(settings["depth"], 1, "from the alias");
    assert!(settings.get("defence_policy").is_none(), "the server's own");

    // A table given in part replaces the alias's table; defaults fill it.
    let overrides = json!({"fallback": {"vcf_depth": 6, "time_limit_s": 30}});
    let settings = &moved(&app, "threat", overrides).await["settings"];
    let fallback = &settings["fallback"];
    assert_eq!(fallback["vcf_depth"], 6);
    assert_eq!(fallback["time_limit_s"], 2.0, "capped");
    assert_eq!(fallback["depth"], 4, "the default, not the alias's 2");
    assert!(fallback.get("defence_policy").is_none(), "the server's own");

    // What was shown, sent back, is played again.
    let again = moved(&app, "threat", settings.clone()).await;
    assert_eq!(&again["settings"], settings);
}

/// Its settings endpoint names only the time limit of such a fallback,
/// because the rest follows the depth; for a move the depth is known.
#[tokio::test]
async fn a_move_shows_the_fallback_that_follows_the_depth() {
    // Also without a time cap (0).
    for cap in ["2.0", "0"] {
        let app = app_with(&format!("[api]\nmax_time_limit_s = {cap}\n"), 1);
        let overrides = json!({"depth": 3, "time_limit_s": 1.0});
        let settings = &moved(&app, "threat", overrides).await["settings"];
        let fallback = &settings["fallback"];
        assert_eq!(fallback["depth"], 3, "cap {cap}");
        assert!(fallback["max_candidates"].is_u64(), "cap {cap}");
        assert!(fallback.get("defence_policy").is_none(), "cap {cap}");
    }
}

/// The reply to the question whether `brain` can play with `overrides`.
async fn checked(app: &Router, brain: &str, overrides: &Value) -> (u16, Value) {
    let path = format!("/v1/brains/{brain}/settings");
    let body = json!({"brain_overrides": overrides}).to_string();
    let response = send(app, post(&path, body)).await;
    (response.status().as_u16(), json_of(response).await)
}

#[tokio::test]
async fn checked_settings_are_those_a_move_reports() {
    let toml = format!("[api]\nmax_time_limit_s = 2.0\n{ALIASES}");
    let app = app_with(&toml, 1);
    for (brain, brain_type, overrides) in [
        ("alphabeta", "alphabeta", json!({"depth": 1})),
        ("minimax", "minimax", json!({"depth": 1})),
        ("negamax", "negamax", json!({"depth": 1})),
        ("random", "random", json!({})),
        ("quick", "alphabeta", json!({"time_limit_s": 30})),
        ("quick", "alphabeta", json!(null)),
        ("threat", "threat", json!({"depth": 1, "fallback": null})),
        (
            "threat",
            "threat",
            json!({"fallback": {"depth": 1, "time_limit_s": 30}}),
        ),
    ] {
        let context = format!("{brain}, {overrides}");
        let (status, reply) = checked(&app, brain, &overrides).await;
        assert_eq!(status, 200, "{context}: {reply}");
        let played = moved(&app, brain, overrides).await;
        let expected = json!({
            "name": brain,
            "type": brain_type,
            "settings": played["settings"],
            "engine": played["engine"],
        });
        assert_eq!(reply, expected, "{context}");
        // What a move reports, a saved game holds and asks about later.
        assert_eq!(
            checked(&app, brain, &reply["settings"]).await,
            (200, expected)
        );
    }
}

#[tokio::test]
async fn settings_that_do_not_fit_are_named() {
    let app = app_with(ALIASES, 1);
    for (brain, overrides, fields) in [
        ("alphabeta", json!({"gone": 1}), json!(["gone"])),
        ("quick", json!({"depth": 99}), json!(["depth"])),
        ("quick", json!({"type": "threat"}), json!(["type"])),
        ("quick", json!({"depth": null}), json!(["depth"])),
        ("alphabeta", json!({"evaluator": "x"}), json!(["evaluator"])),
        (
            "threat",
            json!({"depth": 2, "threats": {"defence": {}, "own": {"threes": true, "fours": null}}}),
            json!(["threats.own.fours"]),
        ),
        (
            "threat",
            json!({"threats": {"own": null}}),
            json!(["threats.own"]),
        ),
        (
            "alphabeta",
            json!({"move_generator": "x"}),
            json!(["move_generator"]),
        ),
        (
            "threat",
            json!({"fallback": {"evaluator": "x"}}),
            json!(["fallback.evaluator"]),
        ),
        (
            "threat",
            json!({"threats": {"own": {"gone": true}}}),
            json!(["threats.own.gone"]),
        ),
        (
            "threat",
            json!({"defence_search_time_s": 9.0, "fallback": {"top_candidates": 9}}),
            json!(["defence_search_time_s", "fallback.top_candidates"]),
        ),
    ] {
        let context = format!("{brain}, {overrides}");
        let (status, reply) = checked(&app, brain, &overrides).await;
        assert_eq!(status, 422, "{context}: {reply}");
        assert_eq!(reply["code"], "invalid_brain_overrides", "{context}");
        let mut named = reply["fields"].clone();
        named
            .as_array_mut()
            .unwrap()
            .sort_by_key(ToString::to_string);
        assert_eq!(named, fields, "{context}");

        // A move with them is refused in the same way.
        let body = json!({"board": {"size": 5}, "side_to_move": 1, "brain": brain,
                          "brain_overrides": overrides});
        let refused = json_of(send(&app, post_move(body.to_string())).await).await;
        assert_eq!(refused, reply, "{context}");
    }
}

#[tokio::test]
async fn a_question_about_settings_that_cannot_be_answered() {
    let toml = format!("{ALIASES}[brains.broken]\ntype = \"alphabeta\"\ndepth = 99\n");
    let app = app_with(&toml, 1);
    for brain in ["none", "mcts", "alphabeta_basic"] {
        let (status, reply) = checked(&app, brain, &json!({})).await;
        assert_eq!(status, 404, "{brain}");
        assert_eq!(reply["code"], "unknown_brain", "{brain}");
    }
    let (status, reply) = checked(&app, "broken", &json!({"depth": 1})).await;
    assert_eq!(status, 422);
    assert_eq!(reply["code"], "brain_resolution_failed");
    assert!(reply.get("fields").is_none(), "not the client's");

    let path = "/v1/brains/quick/settings";
    for (body, kind, field) in [
        (
            json!({"brain_overrides": 1}),
            "dict_type",
            "brain_overrides",
        ),
        (json!({"depth": 1}), "extra_forbidden", "depth"),
    ] {
        let response = send(&app, post(path, body.to_string())).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let issue = &json_of(response).await["errors"][0];
        assert_eq!(issue["code"], kind);
        assert_eq!(issue["pointer"], format!("#/{field}"));
    }
    let response = send(&app, post("/v1/brains/%FF/settings", "{}".into())).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

/// The settings are those of [`long_search`], and the only slot is taken.
#[tokio::test]
async fn settings_are_checked_without_a_search() {
    let app = app(1);
    let search = tokio::spawn({
        let app = app.clone();
        async move { send(&app, long_search()).await.status() }
    });
    tokio::time::sleep(SEARCH_TIME / 5).await;
    let overrides = json!({"depth": 10, "max_candidates": 60});
    assert_eq!(checked(&app, "alphabeta", &overrides).await.0, 200);
    assert!(!search.is_finished(), "the search ended too early");
    assert_eq!(search.await.unwrap(), StatusCode::OK);
}

#[tokio::test]
async fn questions_about_settings_have_the_default_limit() {
    let toml = "[api]\nrate_limit_default = \"1/hour\"\nrate_limit_compute = \"9/hour\"\n";
    let app = app_with(toml, 1);
    assert_eq!(checked(&app, "random", &json!({})).await.0, 200);
    assert_eq!(checked(&app, "random", &json!({})).await.0, 429);
    // Reading the settings counts on its own.
    let response = send(&app, get("/v1/brains/random/settings")).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn clients_are_limited_by_their_address() {
    let app = app_with("[api]\nrate_limit_default = \"1/hour\"\n", 1);
    let status = async |peer: &str, forwarded: &str| {
        let mut request = get("/healthz");
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let forwarded = forwarded.parse().unwrap();
        request.headers_mut().insert("x-forwarded-for", forwarded);
        send(&app, request).await.status().as_u16()
    };
    // The port changes with every connection.
    assert_eq!(status("192.0.2.1:1000", "192.0.2.7").await, 200);
    assert_eq!(status("192.0.2.1:1001", "192.0.2.8").await, 429);
    assert_eq!(status("192.0.2.2:1000", "192.0.2.7").await, 200);
    assert_eq!(status("127.0.0.1:1000", "192.0.2.3").await, 200);
    assert_eq!(status("127.0.0.1:1001", "192.0.2.3").await, 429);
    assert_eq!(status("127.0.0.1:1002", "192.0.2.1").await, 429);
    assert_eq!(status("127.0.0.1:1003", "192.0.2.4").await, 200);
}

#[tokio::test]
async fn clients_behind_a_listed_proxy_are_limited_apart() {
    let toml = "[api]\nrate_limit_compute = \"1/hour\"\ntrusted_proxies = [\"172.16.0.0/12\"]\n";
    let app = app_with(toml, 1);
    let status = async |peer: &str, forwarded: &str| {
        // An unknown brain: the move limit counts the request, without a search.
        let mut request =
            post_move(json!({"board": {}, "side_to_move": 1, "brain": "none"}).to_string());
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let forwarded = forwarded.parse().unwrap();
        request.headers_mut().insert("x-forwarded-for", forwarded);
        send(&app, request).await.status().as_u16()
    };
    assert_eq!(status("172.18.0.3:1000", "192.0.2.1").await, 404);
    assert_eq!(status("172.18.0.3:1001", "192.0.2.1").await, 429);
    assert_eq!(status("172.18.0.3:1002", "192.0.2.2").await, 404);
    // Not listed: whatever it says, it is one client.
    assert_eq!(status("198.51.100.1:1000", "192.0.2.3").await, 404);
    assert_eq!(status("198.51.100.1:1001", "192.0.2.4").await, 429);
}

#[test]
fn invalid_limits_and_origins_are_errors() {
    for (field, value) in [
        ("rate_limit_default", "\"often\""),
        ("rate_limit_compute", "\"5/fortnight\""),
        ("cors_origins", "[\"http://localhost:5173/\"]"),
        ("cors_origins", "[\"*\", \"localhost\"]"),
        ("cors_origins", "[\"http://a\\nb\"]"),
        ("cors_origins", "[\"\"]"),
        ("trusted_proxies", "[\"172.16.0.0/12\", \"edge\"]"),
    ] {
        let settings = Settings::from_toml_str(&format!("[api]\n{field} = {value}\n")).unwrap();
        let error = gomoku_api::router(settings, NonZeroUsize::MIN, None).unwrap_err();
        let expected = format!("api.{field}");
        assert_eq!(error.field(), Some(expected.as_str()), "{value}");
    }
}

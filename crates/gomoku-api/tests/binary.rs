//! The binary `gomoku-api`: a real port, `gomoku.toml`, stop signals.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const SEARCH_TIME: Duration = Duration::from_secs(2);
const REVISION: &str = "0123abc";

/// A running server, killed when dropped.
struct Server {
    child: Child,
    address: String,
    config: PathBuf,
}

impl Server {
    /// Starts the server on a free port; its searches take `limit`, one at a
    /// time, and it
    /// answers 3 requests of a client to an endpoint.
    fn start(name: &str, limit: Duration) -> Self {
        let file = format!("gomoku-api-{}-{name}.toml", std::process::id());
        let config = std::env::temp_dir().join(file);
        let toml = format!(
            "[api]\nmax_time_limit_s = {}\nmax_parallel_searches = 1\nrate_limit_default = \"3/hour\"\n[brains.slow]\ntype = \"alphabeta\"\ndepth = 10\n",
            limit.as_secs_f64()
        );
        std::fs::write(&config, toml).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_gomoku-api"))
            .args(["--port", "0"])
            .env("GOMOKU_CONFIG", &config)
            .env("GOMOKU_BUILD_REVISION", REVISION)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        stdout.read_line(&mut line).unwrap();
        let address = line
            .trim()
            .strip_prefix("Listening on http://")
            .unwrap_or_else(|| panic!("unexpected output {line:?}"))
            .to_owned();
        Self {
            child,
            address,
            config,
        }
    }

    /// Sends a move request for the slow brain, without reading the reply.
    fn request_slow_move(&self) -> TcpStream {
        let body = r#"{"board":{"size":9,"grid":[]},"side_to_move":1,"brain":"slow"}"#;
        // Two stones, so that no opening rule answers at once.
        let mut rows = vec![vec![0; 9]; 9];
        rows[4][4] = 1;
        rows[4][5] = 2;
        let body = body.replace("[]", &format!("{rows:?}").replace(' ', ""));
        let mut stream = TcpStream::connect(&self.address).unwrap();
        write!(
            stream,
            "POST /v1/move HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        stream
    }

    /// The whole reply to a GET request that comes through a proxy.
    fn get(&self, path: &str, client: &str) -> String {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
             X-Forwarded-For: {client}\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    }

    fn signal(&self, name: &str) {
        let status = Command::new("kill")
            .args([format!("-{name}"), self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Both fail only when there is nothing left to clean up.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.config);
    }
}

#[test]
fn a_stop_signal_lets_a_running_search_finish() {
    for signal in ["TERM", "INT"] {
        let mut server = Server::start(signal, SEARCH_TIME);
        let mut stream = server.request_slow_move();
        thread::sleep(SEARCH_TIME / 4);
        server.signal(signal);
        thread::sleep(SEARCH_TIME / 4);
        assert!(
            TcpStream::connect(&server.address).is_err(),
            "SIG{signal}: new connections are refused"
        );
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
        assert!(reply.contains(r#""brain":"alphabeta""#), "{reply}");
        let status = server.child.wait().unwrap();
        assert!(status.success(), "SIG{signal}: {status}");
    }
}

#[test]
fn a_client_that_leaves_while_it_waits_loses_its_turn() {
    let server = Server::start("leaves", SEARCH_TIME);
    let start = Instant::now();
    let _running = server.request_slow_move();
    thread::sleep(SEARCH_TIME / 6);
    let leaves = server.request_slow_move();
    thread::sleep(SEARCH_TIME / 6);
    let mut stays = server.request_slow_move();
    drop(leaves);
    let mut reply = String::new();
    stays.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    // Two searches one after the other, not three.
    assert!(
        start.elapsed() < SEARCH_TIME * 5 / 2,
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_second_signal_stops_at_once() {
    let mut server = Server::start("twice", Duration::from_secs(60));
    let _stream = server.request_slow_move();
    thread::sleep(Duration::from_millis(500));
    let start = Instant::now();
    server.signal("TERM");
    thread::sleep(Duration::from_millis(500));
    assert!(
        server.child.try_wait().unwrap().is_none(),
        "still searching"
    );
    server.signal("TERM");
    assert!(server.child.wait().unwrap().success());
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn an_invalid_config_is_an_error() {
    for (index, (field, value)) in [
        ("max_time_limit_s", "601"),
        ("rate_limit_compute", "\"often\""),
        ("cors_origins", "[\"localhost\"]"),
    ]
    .into_iter()
    .enumerate()
    {
        let file = format!("gomoku-api-{}-bad{index}.toml", std::process::id());
        let config = std::env::temp_dir().join(file);
        std::fs::write(&config, format!("[api]\n{field} = {value}\n")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_gomoku-api"))
            .args(["--port", "0"])
            .env("GOMOKU_CONFIG", &config)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A server that started would never end by itself.
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(20) {
            thread::sleep(Duration::from_millis(20));
        }
        // Fails only when it has ended.
        let _ = child.kill();
        let output = child.wait_with_output().unwrap();
        std::fs::remove_file(&config).unwrap();
        assert_eq!(output.status.code(), Some(1), "{field}");
        assert!(output.stdout.is_empty(), "{field}: the server started");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(&format!("api.{field}")), "{stderr}");
    }
}

/// What the server says when it does not start with this environment.
fn refusal(variables: &[(&str, &str)]) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_gomoku-api"))
        .args(["--port", "0"])
        .env("GOMOKU_CONFIG", "/no/such/file")
        .envs(variables.iter().copied())
        .current_dir(std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(20));
    }
    // Fails only when it has ended.
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{variables:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn an_invalid_variable_is_an_error_that_names_it() {
    for variable in [
        ("GOMOKU_API__MAX_TIME_LIMIT_S", "601"),
        ("GOMOKU_API__RATE_LIMIT_COMPUTE", "often"),
        ("GOMOKU_API__TRUSTED_PROXIES", "[\"edge\"]"),
    ] {
        // A valid one beside it is not blamed.
        let stderr = refusal(&[("GOMOKU_API__RATE_LIMIT_DEFAULT", "9/minute"), variable]);
        assert!(stderr.contains(variable.0), "{stderr}");
        assert!(!stderr.contains("RATE_LIMIT_DEFAULT"), "{stderr}");
    }
}

/// The server knows the peer's address, or every client would share a limit.
#[test]
fn a_proxy_on_this_machine_names_its_clients() {
    let server = Server::start("proxy", SEARCH_TIME);
    let status = |client: &str| {
        let reply = server.get("/healthz", client);
        reply.split(' ').nth(1).unwrap().to_owned()
    };
    for _ in 0..3 {
        assert_eq!(status("192.0.2.1"), "200");
    }
    assert_eq!(status("192.0.2.1"), "429");
    assert_eq!(status("192.0.2.2"), "200");
}

#[test]
fn the_commit_comes_from_the_environment() {
    let server = Server::start("revision", SEARCH_TIME);
    let reply = server.get("/v1/brains/slow/settings", "192.0.2.1");
    let revision = format!(r#""revision":"{REVISION}""#);
    assert!(reply.contains(&revision), "{reply}");
}

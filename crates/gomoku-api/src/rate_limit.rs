//! Limits on the number of requests of one client, as `slowapi` applies them
//! in Python: a fixed window that starts with the client's first request.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt;
use std::future;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;

use crate::error::ApiError;
use crate::proxies::TrustedProxies;

/// The units of a limit's period, in seconds, as in Python's `limits`.
const UNITS: [(&str, u64); 6] = [
    ("second", 1),
    ("minute", 60),
    ("hour", 60 * 60),
    ("day", 24 * 60 * 60),
    ("month", 30 * 24 * 60 * 60),
    ("year", 12 * 30 * 24 * 60 * 60),
];

/// So many requests in a period. Shown as Python shows it: `5 per 1 minute`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    requests: u64,
    periods: u64,
    unit: &'static str,
    window: Duration,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} per {} {}", self.requests, self.periods, self.unit)
    }
}

impl Limit {
    /// The limits in `text`, e.g. `5/minute` or `10 per 2 hours; 50/day`,
    /// separated by `;`, `,` or `|`. An empty text means no limit; `None` is
    /// returned for a text that is not a limit.
    pub fn parse_many(text: &str) -> Option<Vec<Self>> {
        if text.is_empty() {
            return Some(Vec::new());
        }
        text.split([';', ',', '|']).map(Self::parse).collect()
    }

    fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        let (requests, period) = text.split_once('/').or_else(|| text.split_once("per"))?;
        let period = period.trim_start();
        let digits = period.len()
            - period
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .len();
        let (periods, name) = period.split_at(digits);
        let name = name.trim_start();
        let name = name.strip_suffix('s').unwrap_or(name);
        let &(unit, seconds) = UNITS.iter().find(|(unit, _)| *unit == name)?;
        // Python also reads 0 periods as 1.
        let periods = match periods {
            "" => 1,
            digits => number(digits)?.max(1),
        };
        Some(Self {
            requests: number(requests.trim_end())?,
            periods,
            unit,
            window: Duration::from_secs(seconds.checked_mul(periods)?),
        })
    }
}

/// A number of digits only: `u64::from_str` also takes a sign.
fn number(digits: &str) -> Option<u64> {
    let only_digits = digits.bytes().all(|byte| byte.is_ascii_digit());
    only_digits.then(|| digits.parse().ok())?
}

/// Counts the requests of each client.
#[derive(Debug)]
pub struct RateLimiter(Mutex<Vec<Counter>>);

/// One limit and the windows of the clients that are using it.
#[derive(Debug)]
struct Counter {
    limit: Limit,
    windows: HashMap<Client, Window>,
    /// When ended windows were last removed.
    cleaned: Option<Instant>,
}

#[derive(Debug)]
struct Window {
    start: Instant,
    requests: u64,
}

impl RateLimiter {
    /// A limiter that has counted nothing yet. No `limits`: no limit.
    pub fn new(limits: Vec<Limit>) -> Self {
        let counter = |limit| Counter {
            limit,
            windows: HashMap::new(),
            cleaned: None,
        };
        Self(Mutex::new(limits.into_iter().map(counter).collect()))
    }

    /// Counts a request of `client` at the time `now`; an error if the client
    /// has used up a limit. As in Python, the limits after that one do not
    /// count the request.
    pub fn check(&self, client: Client, now: Instant) -> Result<(), ApiError> {
        // A panic cannot leave a count half changed.
        let mut counters = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for counter in counters.iter_mut() {
            if !counter.admits(client, now) {
                return Err(ApiError::RateLimited(counter.limit.to_string()));
            }
        }
        Ok(())
    }
}

impl Counter {
    fn admits(&mut self, client: Client, now: Instant) -> bool {
        let length = self.limit.window;
        let ended = |start| now.saturating_duration_since(start) >= length;
        // Once per window, so that the cost per request stays constant.
        if self.cleaned.is_none_or(ended) {
            self.windows.retain(|_, window| !ended(window.start));
            self.cleaned = Some(now);
        }
        let new = Window {
            start: now,
            requests: 0,
        };
        let window = self.windows.entry(client).or_insert(new);
        if ended(window.start) {
            window.start = now;
            window.requests = 0;
        }
        window.requests = window.requests.saturating_add(1);
        window.requests <= self.limit.requests
    }
}

/// Whose requests are counted together: an address, or all clients of a
/// server that was not told the address (see [`crate::router`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Client(Option<IpAddr>);

impl Client {
    /// The client at an address.
    #[cfg(test)]
    pub(crate) fn at(address: impl Into<IpAddr>) -> Self {
        Self(Some(address.into()))
    }

    /// The client behind the connection from `peer`. A trusted proxy names
    /// its client in `X-Forwarded-For`. From another peer the header is
    /// ignored: a client could avoid the limits by changing it.
    fn new(peer: Option<IpAddr>, headers: &HeaderMap, proxies: &TrustedProxies) -> Self {
        let peer = peer.map(|address| address.to_canonical());
        if !peer.is_some_and(|address| proxies.trusts(address)) {
            return Self(peer);
        }
        // Each proxy adds its peer at the end, so the last address that is
        // not a trusted proxy is the client.
        let mut forwarded = headers
            .get_all("x-forwarded-for")
            .iter()
            // A line that is no text is an unusable entry, not a missing one:
            // the lines before it may be the client's.
            .map(|value| value.to_str().unwrap_or_default())
            .flat_map(|value| value.split(','))
            .rev()
            .map(forwarded_address);
        let mut first = None;
        let client = forwarded.find(|&address| {
            first = address;
            !address.is_some_and(|address| proxies.trusts(address))
        });
        // Only trusted addresses: a client in the proxies' network, which the
        // first proxy saw. This machine's own address says nothing.
        let inside = || first.filter(|address| !address.is_loopback());
        Self(client.unwrap_or_else(inside).or(peer))
    }
}

/// An address with or without a port, IPv6 with or without brackets.
fn forwarded_address(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    let with_port = || text.parse().map(|address: SocketAddr| address.ip());
    text.trim_matches(['[', ']'])
        .parse()
        .or_else(|_| with_port())
        .ok()
        .map(|address: IpAddr| address.to_canonical())
}

impl<S: Sync> FromRequestParts<S> for Client {
    type Rejection = Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Infallible>> {
        let client = parts.extensions.get::<Self>().copied();
        future::ready(Ok(client.unwrap_or(Self(None))))
    }
}

/// Middleware: finds out the client, once for all limits of a request.
pub async fn identify(
    State(proxies): State<Arc<TrustedProxies>>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>();
    let peer = peer.map(|peer| peer.0.ip());
    let client = Client::new(peer, request.headers(), &proxies);
    request.extensions_mut().insert(client);
    next.run(request).await
}

/// Middleware: answers 429 instead of the handler once the client has used
/// up a limit.
pub async fn enforce(
    State(limiter): State<Arc<RateLimiter>>,
    client: Client,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    limiter.check(client, Instant::now())?;
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use axum::http::HeaderValue;
    use serde_json::Value;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn limiter(text: &str) -> RateLimiter {
        RateLimiter::new(Limit::parse_many(text).unwrap())
    }

    fn address(text: &str) -> Client {
        Client(Some(text.parse().unwrap()))
    }

    /// Whether each request, `at` so many seconds, was let through.
    fn run(text: &str, at: &[u32]) -> Vec<bool> {
        let limiter = limiter(text);
        let start = Instant::now();
        let client = address("192.0.2.1");
        at.iter()
            .map(|&at| limiter.check(client, start + SECOND * at).is_ok())
            .collect()
    }

    #[test]
    fn limits_are_read_as_in_python() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/parity/api_service.json");
        let fixture: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        let cases = fixture["limit_texts"].as_array().unwrap();
        assert!(cases.len() >= 30, "{} cases", cases.len());
        for case in cases {
            let text = case["text"].as_str().unwrap();
            let limits = Limit::parse_many(text)
                .map(|limits| limits.iter().map(Limit::to_string).collect::<Vec<_>>());
            assert_eq!(serde_json::json!(limits), case["limits"], "{text:?}");
        }
        assert_eq!(Limit::parse_many(""), Some(Vec::new()));
        for bad in ["+5/minute", "5/99999999999999999 years", "5//minute"] {
            assert_eq!(Limit::parse_many(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_starts_with_the_first_request_and_ends() {
        let expected = [true, true, false, false, true, true, false];
        assert_eq!(run("2/minute", &[0, 50, 59, 59, 60, 119, 119]), expected);
        assert_eq!(run("1/2 seconds", &[5, 6, 7]), [true, false, true]);
        assert_eq!(run("0/minute", &[0, 60]), [false, false]);
        assert_eq!(run("", &[0; 1000]), [true; 1000]);
    }

    #[test]
    fn refused_requests_do_not_count_for_the_next_limit() {
        let at = [0, 0, 0, 0, 60, 60, 120];
        let expected = [true, true, false, false, true, false, false];
        assert_eq!(run("2/minute; 3/hour", &at), expected);
    }

    #[test]
    fn clients_are_counted_apart() {
        let limiter = limiter("1/minute");
        let now = Instant::now();
        for client in ["192.0.2.1", "192.0.2.2", "2001:db8::1"] {
            assert_eq!(limiter.check(address(client), now), Ok(()));
        }
        let error = ApiError::RateLimited("1 per 1 minute".to_owned());
        assert_eq!(limiter.check(address("192.0.2.1"), now), Err(error));
    }

    #[test]
    fn ended_windows_are_removed() {
        let limiter = limiter("1/minute");
        let start = Instant::now();
        for second in 0..6000 {
            let client = Client(Some(IpAddr::V4(second.into())));
            let now = start + SECOND * second;
            assert_eq!(limiter.check(client, now), Ok(()));
            let windows = limiter.0.lock().unwrap()[0].windows.len();
            assert!(windows <= 120, "{windows} windows after {second} s");
        }
    }

    #[test]
    fn only_a_proxy_on_this_machine_names_the_client() {
        let client = |peer: &str, forwarded: &[&'static str]| {
            let mut headers = HeaderMap::new();
            for value in forwarded {
                headers.append("x-forwarded-for", value.parse().unwrap());
            }
            Client::new(
                Some(peer.parse().unwrap()),
                &headers,
                &TrustedProxies::default(),
            )
        };
        let peer = "198.51.100.1";
        assert_eq!(client(peer, &["192.0.2.1"]), address(peer));
        for proxy in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            let expected = address("192.0.2.1");
            for forwarded in [
                &["192.0.2.1"] as &[_],
                &["192.0.2.1:4711"],
                &["::ffff:192.0.2.1"],
                &["203.0.113.9, 192.0.2.1"],
                &["203.0.113.9", "192.0.2.1, 127.0.0.1"],
            ] {
                assert_eq!(client(proxy, forwarded), expected, "{proxy} {forwarded:?}");
            }
            let expected = address("2001:db8::1");
            for forwarded in ["2001:db8::1", "[2001:db8::1]", "[2001:db8::1]:4711"] {
                assert_eq!(client(proxy, &[forwarded]), expected, "{proxy} {forwarded}");
            }
        }
        // Nothing usable: the proxy itself.
        for forwarded in [&[] as &[_], &["", "127.0.0.1"], &["203.0.113.9, unknown"]] {
            assert_eq!(client("127.0.0.1", forwarded), address("127.0.0.1"));
        }
    }

    #[test]
    fn a_header_line_that_is_no_text_ends_the_search() {
        let mut headers = HeaderMap::new();
        headers.append("x-forwarded-for", "203.0.113.9".parse().unwrap());
        let line = HeaderValue::from_bytes(b"\xff, 192.0.2.1").unwrap();
        headers.append("x-forwarded-for", line);
        let peer = "127.0.0.1".parse().unwrap();
        let client = Client::new(Some(peer), &headers, &TrustedProxies::default());
        assert_eq!(client, Client(Some(peer)));
    }

    #[test]
    fn listed_proxies_name_the_client() {
        let proxies = ["172.16.0.0/12", "2001:db8::/32"].map(str::to_owned);
        let proxies = TrustedProxies::parse(&proxies).unwrap();
        let client = |peer: &str, forwarded: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert("x-forwarded-for", forwarded.parse().unwrap());
            Client::new(Some(peer.parse().unwrap()), &headers, &proxies)
        };
        for (peer, forwarded, expected) in [
            ("172.18.0.3", "192.0.2.1", "192.0.2.1"),
            ("::ffff:172.18.0.3", "192.0.2.1", "192.0.2.1"),
            ("2001:db8::3", "192.0.2.1", "192.0.2.1"),
            // What a client claims stands before what the proxies add.
            ("172.18.0.3", "203.0.113.9, 192.0.2.1", "192.0.2.1"),
            (
                "172.18.0.3",
                "203.0.113.9, 192.0.2.1, 172.18.0.2",
                "192.0.2.1",
            ),
            // A client in the proxies' network, such as Docker's gateway.
            ("172.18.0.3", "172.18.0.1", "172.18.0.1"),
            ("172.18.0.3", "172.18.0.1, 172.18.0.2", "172.18.0.1"),
            ("127.0.0.1", "172.18.0.1", "172.18.0.1"),
            // Nothing usable: the proxy itself.
            ("172.18.0.3", "", "172.18.0.3"),
            ("172.18.0.3", "127.0.0.1", "172.18.0.3"),
            ("172.18.0.3", "192.0.2.1, unknown", "172.18.0.3"),
            // Not a listed proxy.
            ("192.168.0.3", "192.0.2.1", "192.168.0.3"),
        ] {
            assert_eq!(
                client(peer, forwarded),
                address(expected),
                "{peer} {forwarded}"
            );
        }
    }
}

//! Python's errors as this server words them, for the parity tests: it is
//! the reference for what is refused and why, not for the form of an error.

use serde_json::{Map, Value, json};

/// The error for Python's `reply` with `status`, without texts for people.
pub fn problem(status: u64, reply: &Value) -> Value {
    let mut problem = Map::new();
    let detail = &reply["detail"];
    let code = match detail {
        Value::Array(issues) => {
            let errors: Vec<_> = issues.iter().map(invalid_field).collect();
            problem.insert("errors".to_owned(), json!(errors));
            "invalid_body"
        }
        Value::Object(detail) => {
            if let Some(names) = detail.get("available") {
                // mcts is not ported, and Python has no tictactoe.
                let names = names.as_array().unwrap().iter();
                let names = names.filter_map(Value::as_str);
                let mut names: Vec<_> = names.filter(|name| *name != "mcts").collect();
                names.push("tictactoe");
                names.sort_unstable();
                problem.insert("available".to_owned(), json!(names));
            }
            if let Some(settings) = detail.get("server_only") {
                problem.insert("fields".to_owned(), settings.clone());
            }
            detail["error"].as_str().unwrap()
        }
        // `slowapi` answers for the default limit itself.
        _ if reply["error"].is_string() => "rate_limit_exceeded",
        _ if reply["versions"].is_string() => "unsupported_version",
        _ if detail == "Not Found" => "not_found",
        _ if detail == "Method Not Allowed" => "method_not_allowed",
        _ => panic!("an unknown error: {reply}"),
    };
    problem.insert("code".to_owned(), json!(code));
    problem.insert("status".to_owned(), json!(status));
    problem.into()
}

/// Takes Python's objection to a 4x4 board out of its `reply` to `body`: here
/// the board may be from 3x3. Whether it did; then the list of problems may be
/// empty.
#[allow(dead_code, reason = "parity_brains.rs sends no board")]
pub fn allow_small_board(body: &Value, reply: &mut Value) -> bool {
    let size_is_four = body["board"]["size"] == 4;
    let issues = reply.get_mut("detail").and_then(Value::as_array_mut);
    let Some(issues) = issues.filter(|_| size_is_four) else {
        return false;
    };
    let before = issues.len();
    issues.retain(|issue| issue["loc"] != json!(["body", "board", "size"]));
    issues.len() < before
}

/// pydantic's `type` and `loc`, whose first item is `body`.
fn invalid_field(issue: &Value) -> Value {
    let code = &issue["type"];
    let mut pointer = "#".to_owned();
    // Of a JSON error Python gives the position, here it is in the text.
    let path = issue["loc"].as_array().unwrap()[1..].iter();
    for step in path.filter(|_| code != "json_invalid") {
        let step = step.as_str().map_or(step.to_string(), str::to_owned);
        assert!(
            !step.contains(['~', '/', '%', ' ']),
            "to be escaped: {step}"
        );
        pointer = format!("{pointer}/{step}");
    }
    json!({"pointer": pointer, "code": code})
}

/// This server's error `reply` without texts for people, after a check that
/// they are there, to be compared with [`problem`] of `python`.
pub fn without_texts(mut reply: Value, python: &Value) -> Value {
    let fields = reply.as_object_mut().unwrap();
    assert!(fields.remove("title").is_some_and(|text| text.is_string()));
    let detail = fields.remove("detail").unwrap();
    let detail = detail.as_str().unwrap();
    // The limit is in the text only.
    let limit = python["error"]
        .as_str()
        .or(python["detail"]["limit"].as_str());
    if let Some(limit) = limit {
        let limit = limit.trim_start_matches("Rate limit exceeded: ");
        assert!(detail.ends_with(limit), "{detail}: {limit}");
    }
    // Python names only the server's own settings.
    if fields["code"] == "invalid_brain_overrides" && python["detail"]["server_only"].is_null() {
        let named = fields.remove("fields").unwrap();
        assert_eq!(named.as_array().unwrap().len(), 1, "{named}");
    }
    for issue in fields
        .get_mut("errors")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let detail = issue.as_object_mut().unwrap().remove("detail");
        assert!(detail.is_some_and(|text| text.is_string()));
    }
    reply
}

//! Text exactly as Python writes it: `repr` of a float and
//! `json.dumps(value, indent=1)`.
//!
//! `gomoku match --out` must write the same file as Python's
//! `save_records`, and `serde_json` differs in float form (`1e-5` against
//! Python's `1e-05`), escapes (UTF-8 against `\uXXXX`) and non-finite
//! numbers, so this small writer replaces it for that file.

use std::fmt::Write as _;

/// Python's `repr` of a float: shortest digits, `.0` for whole numbers,
/// exponent form (`1e+20`, `1e-05`) below 1e-4 and from 1e16, `inf`,
/// `nan`. Where two equally short digit strings tie (only from about 1e15,
/// e.g. `1831900817763100.25`), Rust may pick the other one.
pub fn py_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    let magnitude = f.abs();
    if magnitude != 0.0 && !(1e-4..1e16).contains(&magnitude) {
        let text = format!("{f:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let (sign, digits) = match exponent.strip_prefix('-') {
            Some(digits) => ('-', digits),
            None => ('+', exponent),
        };
        return format!("{mantissa}e{sign}{digits:0>2}");
    }
    if f.fract() == 0.0 {
        format!("{f:.1}")
    } else {
        format!("{f}")
    }
}

/// A JSON value as Python's `json` module sees it: integers and floats
/// stay apart (`1` against `1.0`) and objects keep their key order.
#[derive(Debug, Clone, PartialEq)]
pub enum PyJson {
    /// `None`.
    Null,
    /// `True` or `False`.
    Bool(bool),
    /// An `int`.
    Int(i64),
    /// A `float`; non-finite values are written `NaN`, `Infinity`,
    /// `-Infinity`, as Python does.
    Float(f64),
    /// A `str`.
    Str(String),
    /// A `list`.
    List(Vec<PyJson>),
    /// A `dict`, in insertion order.
    Dict(Vec<(String, PyJson)>),
}

impl PyJson {
    /// `json.dumps(self, indent=indent)`: one item per line, `", "`-free
    /// separators (`","` and `": "`), ASCII only, no trailing newline.
    #[must_use]
    pub fn dumps_indent(&self, indent: usize) -> String {
        let mut out = String::new();
        self.write(&mut out, indent, 0);
        out
    }

    fn write(&self, out: &mut String, indent: usize, level: usize) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(i) => {
                let _ = write!(out, "{i}");
            }
            Self::Float(f) => out.push_str(&json_float(*f)),
            Self::Str(s) => write_str(out, s),
            Self::List(items) if items.is_empty() => out.push_str("[]"),
            Self::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, indent, level + 1);
                    item.write(out, indent, level + 1);
                }
                newline(out, indent, level);
                out.push(']');
            }
            Self::Dict(items) if items.is_empty() => out.push_str("{}"),
            Self::Dict(items) => {
                out.push('{');
                for (i, (key, value)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, indent, level + 1);
                    write_str(out, key);
                    out.push_str(": ");
                    value.write(out, indent, level + 1);
                }
                newline(out, indent, level);
                out.push('}');
            }
        }
    }
}

impl From<f64> for PyJson {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<Option<f64>> for PyJson {
    fn from(value: Option<f64>) -> Self {
        value.map_or(Self::Null, Self::Float)
    }
}

impl From<usize> for PyJson {
    fn from(value: usize) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<bool> for PyJson {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<&str> for PyJson {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<&serde_json::Value> for PyJson {
    /// A parsed JSON value as Python's `json.loads` gives it: whole numbers
    /// without a fraction or exponent are `int`, the rest `float`.
    fn from(value: &serde_json::Value) -> Self {
        use serde_json::Value as Json;
        match value {
            Json::Null => Self::Null,
            Json::Bool(b) => Self::Bool(*b),
            Json::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
                (Some(i), _, _) => Self::Int(i),
                (None, Some(u), _) => Self::Int(i64::try_from(u).unwrap_or(i64::MAX)),
                (None, None, f) => Self::Float(f.unwrap_or(f64::NAN)),
            },
            Json::String(s) => Self::Str(s.clone()),
            Json::Array(items) => Self::List(items.iter().map(Self::from).collect()),
            Json::Object(map) => Self::Dict(
                map.iter()
                    .map(|(k, v)| (k.clone(), Self::from(v)))
                    .collect(),
            ),
        }
    }
}

/// Python's `str(value)` of a parsed JSON scalar (`True`, `None`, `8.0`,
/// text without quotes); lists and tables as JSON text.
#[must_use]
pub fn py_str(value: &serde_json::Value) -> String {
    use serde_json::Value as Json;
    match value {
        Json::Null => "None".to_owned(),
        Json::Bool(true) => "True".to_owned(),
        Json::Bool(false) => "False".to_owned(),
        Json::Number(n) if n.is_f64() => py_float(n.as_f64().unwrap_or(f64::NAN)),
        Json::Number(n) => n.to_string(),
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn newline(out: &mut String, indent: usize, level: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', indent * level));
}

/// `float.__repr__`, with Python's JSON spellings of the non-finite values.
fn json_float(f: f64) -> String {
    if f.is_nan() {
        "NaN".to_owned()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else {
        py_float(f)
    }
}

/// Python's `encode_basestring_ascii`: `\"`, `\\`, the short escapes, and
/// `\uXXXX` (lower-case hex, surrogate pairs) for everything outside
/// printable ASCII.
fn write_str(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_print_like_python() {
        assert_eq!(py_float(8.0), "8.0");
        assert_eq!(py_float(2.5), "2.5");
        assert_eq!(py_float(0.1), "0.1");
        assert_eq!(py_float(f64::INFINITY), "inf");
        assert_eq!(py_float(1e20), "1e+20");
        assert_eq!(py_float(1.5e16), "1.5e+16");
        assert_eq!(py_float(1e15), "1000000000000000.0");
        assert_eq!(py_float(1e-5), "1e-05");
        assert_eq!(py_float(0.0001), "0.0001");
        assert_eq!(py_float(-2.5e-7), "-2.5e-07");
        assert_eq!(py_float(0.0), "0.0");
        assert_eq!(py_float(-0.0), "-0.0");
        assert_eq!(
            py_float(1.382_227_665_658_319_9e-14),
            "1.3822276656583199e-14"
        );
    }

    #[test]
    fn dumps_matches_python_indent_one() {
        // json.dumps({"a": [1, 2.0, None, True], "b": {}, "c": [],
        //             "d": {"e": "é\x7f\"\\\n😀"}, "f": float("inf")}, indent=1)
        let value = PyJson::Dict(vec![
            (
                "a".into(),
                PyJson::List(vec![
                    PyJson::Int(1),
                    PyJson::Float(2.0),
                    PyJson::Null,
                    PyJson::Bool(true),
                ]),
            ),
            ("b".into(), PyJson::Dict(vec![])),
            ("c".into(), PyJson::List(vec![])),
            (
                "d".into(),
                PyJson::Dict(vec![("e".into(), "é\u{7f}\"\\\n😀".into())]),
            ),
            ("f".into(), PyJson::Float(f64::INFINITY)),
        ]);
        let expected = "{\n \"a\": [\n  1,\n  2.0,\n  null,\n  true\n ],\n \"b\": {},\n \"c\": [],\n \
                        \"d\": {\n  \"e\": \"\\u00e9\\u007f\\\"\\\\\\n\\ud83d\\ude00\"\n },\n \
                        \"f\": Infinity\n}";
        assert_eq!(value.dumps_indent(1), expected);
    }
}

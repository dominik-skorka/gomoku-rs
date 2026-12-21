//! `brain=NAME[,rev=REV][,config=PATH][,KEY=VALUE...]` (Python's
//! `EngineSpec`).

use std::fmt::Write as _;
use std::path::PathBuf;

use toml::Value;

use crate::pyfmt::py_float;
use crate::spec::{OverrideError, parse_overrides, py_repr, split_parts};

/// Which brain to run, from which code, with which config and settings.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineSpec {
    /// Brain type or `[brains.<alias>]` name.
    pub brain: String,
    /// Git revision the engine is built from; `None` is the running binary
    /// (Python's "working tree").
    pub rev: Option<String>,
    /// Config file the engine reads instead of the default one.
    pub config: Option<PathBuf>,
    /// Brain settings changed on top of the config (`KEY=VALUE` parts), in
    /// the order given; a dotted key is a nested table.
    pub overrides: Vec<(String, Value)>,
}

/// The `review` oracle: a status-only engine (`gomoku engine` without
/// `--brain`, #61) built from `rev`, or the running binary. Python starts
/// its oracle as a `random` engine, whose brain never plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleSpec {
    /// Git revision the oracle is built from; `None` is the running binary.
    pub rev: Option<String>,
}

impl OracleSpec {
    /// `oracle`, or `oracle@REV`.
    #[must_use]
    pub fn label(&self) -> String {
        match &self.rev {
            Some(rev) => format!("oracle@{rev}"),
            None => "oracle".to_owned(),
        }
    }
}

/// An engine spec that could not be parsed, in Python's wording.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Invalid engine spec {}: {reason}", py_repr(.text))]
pub struct EngineSpecError {
    /// The spec as given.
    pub text: String,
    /// What is wrong with it.
    pub reason: SpecProblem,
}

/// What is wrong with an engine spec.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecProblem {
    /// A part that is not `KEY=VALUE`, an empty value, or `brain`, `rev`
    /// or `config` given twice.
    #[error("expected brain=NAME[,rev=REV][,config=PATH][,KEY=VALUE...]")]
    Usage,
    /// An invalid setting part.
    #[error(transparent)]
    Override(OverrideError),
    /// No `brain` part.
    #[error("no brain given")]
    NoBrain,
    /// A `rev` that git would read as an option.
    #[error("rev must not start with '-'")]
    RevLooksLikeOption,
    /// A `config` file that does not exist.
    #[error("config file {} does not exist", py_repr(&.0.to_string_lossy()))]
    MissingConfig(PathBuf),
}

impl EngineSpec {
    /// Parse `brain=NAME[,rev=REV][,config=PATH][,KEY=VALUE...]`; a bare
    /// first part names the brain.
    ///
    /// Other `KEY=VALUE` parts change brain settings, as in `gomoku play`;
    /// the worker checks the keys.
    ///
    /// # Errors
    ///
    /// Python's messages, all starting with `Invalid engine spec`: a part
    /// that is not `KEY=VALUE`, an empty value, `brain`, `rev` or `config`
    /// given twice, invalid settings, no brain, or a config file that does
    /// not exist.
    pub fn parse(text: &str) -> Result<Self, EngineSpecError> {
        let invalid = |reason: SpecProblem| EngineSpecError {
            text: text.to_owned(),
            reason,
        };
        let usage = || invalid(SpecProblem::Usage);
        let (mut brain, mut rev, mut config) = (None, None, None);
        let mut settings = Vec::new();
        for (i, part) in split_parts(text).into_iter().enumerate() {
            let (key, value) = match part.split_once('=') {
                Some((key, value)) => (key.trim(), value),
                None if i == 0 => ("brain", part.as_str()),
                None => return Err(usage()),
            };
            let value = value.trim();
            if value.is_empty() {
                return Err(usage());
            }
            let slot = match key {
                "brain" => &mut brain,
                "rev" => &mut rev,
                "config" => &mut config,
                _ => {
                    settings.push(part.clone());
                    continue;
                }
            };
            if slot.is_some() {
                return Err(usage());
            }
            *slot = Some(value.to_owned());
        }
        let overrides =
            parse_overrides(&settings).map_err(|e| invalid(SpecProblem::Override(e)))?;
        let brain = brain.ok_or_else(|| invalid(SpecProblem::NoBrain))?;
        if rev.as_deref().is_some_and(|r| r.starts_with('-')) {
            // git would read it as an option.
            return Err(invalid(SpecProblem::RevLooksLikeOption));
        }
        let config = config.map(PathBuf::from);
        if let Some(path) = &config
            && !path.is_file()
        {
            // The settings loader would quietly fall back to another config.
            return Err(invalid(SpecProblem::MissingConfig(path.clone())));
        }
        Ok(Self {
            brain,
            rev,
            config,
            overrides,
        })
    }

    /// `NAME(KEY=VALUE,...)@REV[config-file-name]`, as Python's `label`.
    #[must_use]
    pub fn label(&self) -> String {
        let mut label = self.brain.clone();
        if !self.overrides.is_empty() {
            let pairs: Vec<(&String, &Value)> =
                self.overrides.iter().map(|(k, v)| (k, v)).collect();
            let _ = write!(label, "({})", describe(&pairs, ""));
        }
        if let Some(rev) = &self.rev {
            let _ = write!(label, "@{rev}");
        }
        if let Some(name) = self.config.as_ref().and_then(|p| p.file_name()) {
            let _ = write!(label, "[{}]", name.to_string_lossy());
        }
        label
    }
}

/// `depth=8,fallback.depth=8` for `{depth: 8, fallback: {depth: 8}}`
/// (Python's `describe`). Nested tables list their keys in sorted order
/// (`toml::Table`), where Python keeps the order typed.
fn describe(overrides: &[(&String, &Value)], prefix: &str) -> String {
    let parts: Vec<String> = overrides
        .iter()
        .map(|&(key, value)| match value {
            Value::Table(nested) => {
                let nested: Vec<(&String, &Value)> = nested.iter().collect();
                describe(&nested, &format!("{prefix}{key}."))
            }
            other => format!("{prefix}{key}={}", py_str(other)),
        })
        .filter(|p| !p.is_empty())
        .collect();
    parts.join(",")
}

/// Python's `str()` of a settings value (booleans lower-case, as
/// `describe` writes them).
fn py_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) => py_float(*f),
        Value::Boolean(b) => b.to_string(),
        Value::Datetime(d) => d.to_string(),
        Value::Array(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::String(s) => py_repr(s),
                    Value::Boolean(true) => "True".to_owned(),
                    Value::Boolean(false) => "False".to_owned(),
                    other => py_str(other),
                })
                .collect();
            format!("[{}]", items.join(", "))
        }
        Value::Table(table) => {
            let items: Vec<String> = table
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(k), py_str(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gomoku-engine-spec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, "").unwrap();
        path
    }

    #[test]
    fn a_bare_name_is_a_brain() {
        assert_eq!(
            EngineSpec::parse("threat").unwrap(),
            EngineSpec {
                brain: "threat".into(),
                rev: None,
                config: None,
                overrides: Vec::new(),
            }
        );
    }

    #[test]
    fn a_full_spec_has_python_s_label() {
        let config = temp_config("alt.toml");
        let text = format!("brain=threat, rev=master, config={}", config.display());
        let spec = EngineSpec::parse(&text).unwrap();
        assert_eq!(spec.brain, "threat");
        assert_eq!(spec.rev.as_deref(), Some("master"));
        assert_eq!(spec.config.as_deref(), Some(config.as_path()));
        assert_eq!(spec.label(), "threat@master[alt.toml]");
    }

    #[test]
    fn overrides_are_settings_and_appear_in_the_label() {
        let spec = EngineSpec::parse("threat,depth=8,fallback.depth=8,threat_search=vct,rev=main")
            .unwrap();
        assert_eq!(spec.overrides.len(), 3);
        assert_eq!(spec.overrides[0], ("depth".into(), Value::Integer(8)));
        assert_eq!(
            spec.label(),
            "threat(depth=8,fallback.depth=8,threat_search=vct)@main"
        );
        let spec =
            EngineSpec::parse("alphabeta,vcf_breaker_time_s=2.0,use_null_move=false").unwrap();
        assert_eq!(
            spec.label(),
            "alphabeta(vcf_breaker_time_s=2.0,use_null_move=false)"
        );
    }

    #[test]
    fn a_missing_config_is_rejected() {
        let missing = std::env::temp_dir().join("gomoku-engine-spec-missing.toml");
        let err = EngineSpec::parse(&format!("brain=threat,config={}", missing.display()))
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("Invalid engine spec"), "{err}");
        assert!(err.ends_with("does not exist"), "{err}");
    }

    #[test]
    fn invalid_specs_are_rejected() {
        // Python's test_invalid_specs_are_rejected cases.
        for text in [
            "rev=master",
            "brain=",
            "brain=x,depth",
            "x,y",
            "brain=x,brain=y",
            "x,fallback=1,fallback.depth=2",
            "",
            "x,brain=y",
            "x,rev=a,rev=b",
            "x,depth= ",
            "x,rev=--output=/tmp/x",
        ] {
            let err = EngineSpec::parse(text).unwrap_err().to_string();
            assert!(err.starts_with("Invalid engine spec"), "{text:?}: {err}");
        }
    }
}

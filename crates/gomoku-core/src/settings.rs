//! Settings from `gomoku.toml`.
//!
//! Port of the parts of `gomoku/settings.py` that phase 1 uses: config file
//! discovery and the `[game]` and `[recording]` tables. Values are coerced
//! like pydantic's lax mode for the cases covered by the parity fixtures
//! (an integer may be written as `9`, `9.0` or `"9"`; a boolean as `true`
//! or `1`). Unknown keys inside a table are ignored and unknown top-level
//! keys are errors, as in Python. The `[brains]` table is kept as raw TOML
//! for `gomoku-brain`, which resolves brain aliases from it. Of
//! `[diagnostics]` only `top_candidates` is read (the CLI gives it to
//! `alphabeta` brains), and of `[api]` not the settings for Python's logging.
//! The other tables Python knows (`evaluation`, `bitboard`) are accepted and
//! not interpreted.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::error::ConfigError;
use crate::models::{GameConfig, MAX_BOARD_SIZE, MIN_BOARD_SIZE, MIN_WIN_LENGTH};

/// Canonical config file name.
pub const CONFIG_FILENAME: &str = "gomoku.toml";

/// Environment variable naming the config file explicitly.
pub const CONFIG_ENV: &str = "GOMOKU_CONFIG";

/// Files or directories that mark a project root, where the walk-up stops.
const PROJECT_ROOT_MARKERS: [&str; 2] = ["pyproject.toml", ".git"];

/// Top-level tables Python defines that this crate does not interpret (yet).
const OTHER_PYTHON_TABLES: [&str; 2] = ["evaluation", "bitboard"];

/// `[game]`: board geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSettings {
    /// Board side (3-25), default 15.
    pub board_size: usize,
    /// Stones in a row to win (at least 3), default 5. Not checked against
    /// `board_size` here, as in Python; [`GameSettings::config`] checks it.
    pub win_length: usize,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            board_size: 15,
            win_length: 5,
        }
    }
}

impl GameSettings {
    /// The validated game configuration.
    ///
    /// # Errors
    ///
    /// [`ConfigError::WinLengthExceedsBoard`] when `win_length > board_size`.
    pub fn config(&self) -> Result<GameConfig, ConfigError> {
        GameConfig::new(self.board_size, self.win_length)
    }
}

/// `[recording]`: automatic game recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSettings {
    /// Record games, default `false`.
    pub enabled: bool,
    /// Where recordings are written, default `recordings`.
    pub directory: PathBuf,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            directory: PathBuf::from("recordings"),
        }
    }
}

/// `[api]`: the REST server (`gomoku-api`).
#[derive(Debug, Clone, PartialEq)]
pub struct ApiSettings {
    /// Upper limit of a request's search time in seconds (0-600), default
    /// 10; 0 turns the limit off.
    pub max_time_limit_s: f64,
    /// Searches that may run at the same time, default 0: one per CPU core.
    pub max_parallel_searches: usize,
    /// How many of them one client may have, default 0: half of them, but at
    /// least one. Rust only.
    pub max_searches_per_client: usize,
    /// Origins whose pages may call the API from a browser, default none;
    /// `*` allows every origin.
    pub cors_origins: Vec<String>,
    /// Requests that one client may send to one endpoint, default
    /// `120/minute`; empty: no limit. Checked by the server.
    pub rate_limit_default: String,
    /// Moves that one client may ask for, default `30/minute`; empty: no
    /// limit of their own. Checked by the server.
    pub rate_limit_compute: String,
    /// Addresses and networks of proxies whose `X-Forwarded-For` names the
    /// client, besides those on the same machine; default none. Rust only.
    /// Checked by the server.
    pub trusted_proxies: Vec<String>,
}

impl ApiSettings {
    /// These settings with those of environment variables on top, named as
    /// in Python, e.g. `GOMOKU_API__RATE_LIMIT_DEFAULT`. A list is a JSON
    /// array. `value` gives the value of a variable, if it is set.
    ///
    /// # Errors
    ///
    /// [`SettingsError::Invalid`] with the variable's name as the field.
    pub fn with_env(self, value: impl Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        let mut table = Table::new();
        for (key, is_list) in [
            ("max_time_limit_s", false),
            ("max_parallel_searches", false),
            ("max_searches_per_client", false),
            ("cors_origins", true),
            ("rate_limit_default", false),
            ("rate_limit_compute", false),
            ("trusted_proxies", true),
        ] {
            let name = env_name(&format!("api.{key}"));
            let Some(text) = value(&name) else { continue };
            let setting = if is_list {
                let list: Vec<String> = serde_json::from_str(&text)
                    .map_err(|_| invalid(&name, "expected a JSON list of strings"))?;
                Value::from(list)
            } else {
                Value::from(text)
            };
            table.insert(key.to_owned(), setting);
        }
        // Only settings from the environment are read here.
        parse_api(&table, self).map_err(|error| match error {
            SettingsError::Invalid { field, reason } => invalid(&env_name(&field), reason),
            other => other,
        })
    }
}

/// The environment variable for the setting `field`, as in Python:
/// `GOMOKU_API__CORS_ORIGINS` for `api.cors_origins`. Only the `[api]`
/// settings can be set this way ([`ApiSettings::with_env`]).
#[must_use]
pub fn env_name(field: &str) -> String {
    format!("GOMOKU_{}", field.to_uppercase().replace('.', "__"))
}

impl Default for ApiSettings {
    fn default() -> Self {
        Self {
            max_time_limit_s: 10.0,
            max_parallel_searches: 0,
            max_searches_per_client: 0,
            cors_origins: Vec::new(),
            rate_limit_default: "120/minute".to_owned(),
            rate_limit_compute: "30/minute".to_owned(),
            trusted_proxies: Vec::new(),
        }
    }
}

/// The settings of `gomoku.toml` that the Rust port reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    /// `[game]`.
    pub game: GameSettings,
    /// `[recording]`.
    pub recording: RecordingSettings,
    /// `[diagnostics] top_candidates`; the rest of `[diagnostics]` is not
    /// interpreted.
    pub diagnostics: DiagnosticsSettings,
    /// `[api]` without the settings for Python's logging, which are not
    /// interpreted.
    pub api: ApiSettings,
    /// `[brains]` as written: one `[brains.<alias>]` table per alias, not
    /// validated here (Python validates an alias only when it is used).
    pub brains: Table,
}

/// Invalid settings or an unreadable config file.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The file could not be read.
    #[error("{path}: {source}")]
    Io {
        /// The config file.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The file is not valid TOML.
    #[error("{path}: {source}")]
    Toml {
        /// The config file.
        path: PathBuf,
        /// The underlying error.
        source: Box<toml::de::Error>,
    },
    /// A setting has an invalid value or an unknown top-level key was found.
    #[error("invalid setting {field}: {reason}")]
    Invalid {
        /// Dotted path of the setting, as pydantic reports it (e.g. `game.board_size`).
        field: String,
        /// What is wrong.
        reason: String,
    },
}

impl SettingsError {
    /// Dotted path of the offending setting, for [`SettingsError::Invalid`].
    #[must_use]
    pub fn field(&self) -> Option<&str> {
        match self {
            Self::Invalid { field, .. } => Some(field),
            _ => None,
        }
    }
}

fn invalid(field: &str, reason: impl Into<String>) -> SettingsError {
    SettingsError::Invalid {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

/// Locate the active `gomoku.toml`.
///
/// 1. `GOMOKU_CONFIG`, if set and not blank: that file if it exists, else
///    `None` (no fallback to the walk-up).
/// 2. Walk up from `start` (default: the current directory): return the
///    first `gomoku.toml`; stop with `None` at a directory that has
///    `pyproject.toml` or `.git` but no `gomoku.toml`.
#[must_use]
pub fn find_config_file(start: Option<&Path>) -> Option<PathBuf> {
    let from_env = env::var(CONFIG_ENV).ok();
    find_config_file_with(from_env.as_deref(), start)
}

/// [`find_config_file`] with the value of `GOMOKU_CONFIG` passed in.
#[must_use]
pub fn find_config_file_with(config_env: Option<&str>, start: Option<&Path>) -> Option<PathBuf> {
    match explicit_config(config_env) {
        Explicit::Found(path) => return Some(path),
        Explicit::Missing => return None,
        Explicit::Unset => {}
    }
    let start = match start {
        Some(dir) => dir.to_path_buf(),
        None => env::current_dir().ok()?,
    };
    let start = start.canonicalize().unwrap_or(start);
    for dir in start.ancestors() {
        let candidate = dir.join(CONFIG_FILENAME);
        if candidate.is_file() {
            return Some(candidate);
        }
        if PROJECT_ROOT_MARKERS
            .iter()
            .any(|marker| dir.join(marker).exists())
        {
            return None;
        }
    }
    None
}

/// What `GOMOKU_CONFIG` decides.
enum Explicit {
    /// Not set or blank: discovery continues with the walk-up.
    Unset,
    /// Set to an existing file.
    Found(PathBuf),
    /// Set to a missing file: no config file, no walk-up.
    Missing,
}

fn explicit_config(config_env: Option<&str>) -> Explicit {
    match config_env.map(str::trim).filter(|v| !v.is_empty()) {
        None => Explicit::Unset,
        Some(value) => {
            let path = expand_home(value);
            if path.is_file() {
                Explicit::Found(path)
            } else {
                Explicit::Missing
            }
        }
    }
}

fn expand_home(value: &str) -> PathBuf {
    match (value.strip_prefix("~/"), env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ if value == "~" => {
            env::var_os("HOME").map_or_else(|| PathBuf::from(value), PathBuf::from)
        }
        _ => PathBuf::from(value),
    }
}

impl Settings {
    /// Settings from the discovered config file, or defaults without one.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the file cannot be read or holds invalid settings.
    pub fn load() -> Result<Self, SettingsError> {
        let config_env = env::var(CONFIG_ENV).ok();
        // An explicit, existing GOMOKU_CONFIG needs no working directory.
        if let Explicit::Found(path) = explicit_config(config_env.as_deref()) {
            return Self::from_file(&path);
        }
        let cwd = env::current_dir().map_err(|source| SettingsError::Io {
            path: PathBuf::from("."),
            source,
        })?;
        Self::load_from(config_env.as_deref(), &cwd)
    }

    /// [`Settings::load`] with the value of `GOMOKU_CONFIG` and the current
    /// directory passed in.
    ///
    /// As in Python, when [`find_config_file_with`] finds nothing (including
    /// a `GOMOKU_CONFIG` that names a missing file), `gomoku.toml` in `cwd`
    /// is still read if it exists; otherwise defaults apply.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the file cannot be read or holds invalid settings.
    pub fn load_from(config_env: Option<&str>, cwd: &Path) -> Result<Self, SettingsError> {
        let path = find_config_file_with(config_env, Some(cwd))
            .unwrap_or_else(|| cwd.join(CONFIG_FILENAME));
        if path.is_file() {
            Self::from_file(&path)
        } else {
            Ok(Self::default())
        }
    }

    /// Settings from a TOML file.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the file cannot be read or holds invalid settings.
    pub fn from_file(path: &Path) -> Result<Self, SettingsError> {
        let text = fs::read_to_string(path).map_err(|source| SettingsError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let table: Table = text.parse().map_err(|source| SettingsError::Toml {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        Self::from_table(&table)
    }

    /// Settings from TOML text.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the text is not TOML or holds invalid settings.
    pub fn from_toml_str(text: &str) -> Result<Self, SettingsError> {
        let table: Table = text.parse().map_err(|source| SettingsError::Toml {
            path: PathBuf::new(),
            source: Box::new(source),
        })?;
        Self::from_table(&table)
    }

    fn from_table(table: &Table) -> Result<Self, SettingsError> {
        let mut settings = Self::default();
        for (key, value) in table {
            match key.as_str() {
                "game" => settings.game = parse_game(sub_table(value, "game")?)?,
                "recording" => {
                    settings.recording = parse_recording(sub_table(value, "recording")?)?;
                }
                "brains" => settings.brains = sub_table(value, "brains")?.clone(),
                "diagnostics" => {
                    settings.diagnostics = parse_diagnostics(sub_table(value, "diagnostics")?)?;
                }
                "api" => {
                    settings.api = parse_api(sub_table(value, "api")?, ApiSettings::default())?;
                }
                other if OTHER_PYTHON_TABLES.contains(&other) => {}
                other => return Err(invalid(other, "unknown setting")),
            }
        }
        Ok(settings)
    }
}

fn sub_table<'a>(value: &'a Value, field: &str) -> Result<&'a Table, SettingsError> {
    value
        .as_table()
        .ok_or_else(|| invalid(field, "expected a table"))
}

fn parse_game(table: &Table) -> Result<GameSettings, SettingsError> {
    let mut game = GameSettings::default();
    if let Some(value) = table.get("board_size") {
        let size =
            lax_usize(value).ok_or_else(|| invalid("game.board_size", "expected an integer"))?;
        if !(MIN_BOARD_SIZE..=MAX_BOARD_SIZE).contains(&size) {
            return Err(invalid(
                "game.board_size",
                format!("must be {MIN_BOARD_SIZE}-{MAX_BOARD_SIZE}"),
            ));
        }
        game.board_size = size;
    }
    if let Some(value) = table.get("win_length") {
        let length =
            lax_usize(value).ok_or_else(|| invalid("game.win_length", "expected an integer"))?;
        if length < MIN_WIN_LENGTH {
            return Err(invalid(
                "game.win_length",
                format!("must be at least {MIN_WIN_LENGTH}"),
            ));
        }
        game.win_length = length;
    }
    Ok(game)
}

fn parse_recording(table: &Table) -> Result<RecordingSettings, SettingsError> {
    let mut recording = RecordingSettings::default();
    if let Some(value) = table.get("enabled") {
        recording.enabled =
            lax_bool(value).ok_or_else(|| invalid("recording.enabled", "expected a boolean"))?;
    }
    if let Some(value) = table.get("directory") {
        let text = value
            .as_str()
            .ok_or_else(|| invalid("recording.directory", "expected a path string"))?;
        recording.directory = PathBuf::from(text);
    }
    Ok(recording)
}

/// `api` with the settings in `table`.
fn parse_api(table: &Table, mut api: ApiSettings) -> Result<ApiSettings, SettingsError> {
    const FIELD: &str = "api.max_time_limit_s";
    if let Some(value) = table.get("max_time_limit_s") {
        let seconds = lax_f64(value).ok_or_else(|| invalid(FIELD, "expected a number"))?;
        if !(0.0..=600.0).contains(&seconds) {
            return Err(invalid(FIELD, "must be 0-600"));
        }
        api.max_time_limit_s = seconds;
    }
    for (key, count) in [
        ("max_parallel_searches", &mut api.max_parallel_searches),
        ("max_searches_per_client", &mut api.max_searches_per_client),
    ] {
        if let Some(value) = table.get(key) {
            *count = lax_usize(value)
                .ok_or_else(|| invalid(&format!("api.{key}"), "expected a non-negative integer"))?;
        }
    }
    for (key, texts) in [
        ("cors_origins", &mut api.cors_origins),
        ("trusted_proxies", &mut api.trusted_proxies),
    ] {
        if let Some(value) = table.get(key) {
            let list = value.as_array().and_then(|list| {
                let text = |item: &Value| item.as_str().map(str::to_owned);
                list.iter().map(text).collect()
            });
            *texts =
                list.ok_or_else(|| invalid(&format!("api.{key}"), "expected a list of strings"))?;
        }
    }
    for (key, limit) in [
        ("rate_limit_default", &mut api.rate_limit_default),
        ("rate_limit_compute", &mut api.rate_limit_compute),
    ] {
        if let Some(value) = table.get(key) {
            value
                .as_str()
                .ok_or_else(|| invalid(&format!("api.{key}"), "expected a string"))?
                .clone_into(limit);
        }
    }
    Ok(api)
}

/// A non-negative integer written as an integer, an integral float, or a
/// string matching pydantic's integer grammar after trimming whitespace:
/// optional sign, digits with single underscores between them, and an
/// optional fraction of zeros only (`"9"`, `"+9"`, `"1_0"`, `"9.0"`).
/// Booleans are rejected.
///
/// Public so that `gomoku-brain` coerces brain settings with the same rules.
#[must_use]
pub fn lax_usize(value: &Value) -> Option<usize> {
    match value {
        Value::Integer(i) => usize::try_from(*i).ok(),
        Value::Float(f) => integral_float(*f),
        Value::String(s) => parse_python_int(s.trim()),
        _ => None,
    }
}

fn integral_float(f: f64) -> Option<usize> {
    // `+ 0.0` turns `-0.0` into `0.0`, which pydantic reads as 0.
    let f = f + 0.0;
    (f.fract() == 0.0 && (0.0..=1e15).contains(&f))
        .then(|| format!("{f:.0}").parse().ok())
        .flatten()
}

/// `[+-]?digits(_digits)*(.0+)?` as a non-negative integer.
fn parse_python_int(s: &str) -> Option<usize> {
    let (negative, unsigned) = match s.as_bytes().first() {
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if unsigned.contains('.') && (fraction.is_empty() || fraction.chars().any(|c| c != '0')) {
        return None;
    }
    let valid = whole
        .split('_')
        .all(|group| !group.is_empty() && group.chars().all(|c| c.is_ascii_digit()));
    if !valid {
        return None;
    }
    let value: usize = whole.replace('_', "").parse().ok()?;
    (!negative || value == 0).then_some(value)
}

/// A boolean written as a boolean, `0`/`1`, or one of pydantic's boolean words.
///
/// Public so that `gomoku-brain` coerces brain settings with the same rules.
#[must_use]
pub fn lax_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Boolean(b) => Some(*b),
        Value::Integer(0) => Some(false),
        Value::Integer(1) => Some(true),
        // pydantic takes exactly 0.0 (also -0.0) and 1.0, nothing near them.
        #[allow(clippy::float_cmp, reason = "pydantic compares exactly")]
        Value::Float(f) if *f == 0.0 => Some(false),
        #[allow(clippy::float_cmp, reason = "pydantic compares exactly")]
        Value::Float(f) if *f == 1.0 => Some(true),
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "1" | "on" | "t" | "true" | "y" | "yes" => Some(true),
            "0" | "off" | "f" | "false" | "n" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A float as pydantic's lax mode reads it: a float, an integer, a boolean
/// (`1.0` or `0.0`), or a string (`"2.5"`, `" 1e3 "`, `".5"`, `"inf"`,
/// `"1_0.5"`, `"1_e1"`). Range checks, which reject `nan`, are the caller's.
#[must_use]
pub fn lax_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Float(f) => Some(*f),
        #[allow(
            clippy::cast_precision_loss,
            reason = "pydantic converts integers to the nearest float too"
        )]
        Value::Integer(i) => Some(*i as f64),
        Value::Boolean(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => parse_pydantic_float(s),
        _ => None,
    }
}

/// pydantic-core's string-to-float rule: Rust's `f64` grammar (which also
/// takes `inf`, `nan`, `.5`, `3.`) on the trimmed text; failing that, the
/// untrimmed text with its single underscores removed, as long as it neither
/// starts nor ends with `_` nor holds `__`. So `"1_.5"` is 1.5, but
/// `" 1_0"` is rejected: underscores and surrounding whitespace never mix.
fn parse_pydantic_float(text: &str) -> Option<f64> {
    if let Ok(f) = text.trim().parse() {
        return Some(f);
    }
    if text.starts_with('_') || text.ends_with('_') || text.contains("__") {
        return None;
    }
    text.replace('_', "").parse().ok()
}

/// `[diagnostics]`: the setting the CLI passes to brains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticsSettings {
    /// Candidates a diagnostics ranking records per move (1-50), default
    /// 10. The CLI gives it to `alphabeta` brains whose alias does not set
    /// it, as Python does.
    pub top_candidates: usize,
}

impl Default for DiagnosticsSettings {
    fn default() -> Self {
        Self { top_candidates: 10 }
    }
}

/// Smallest and largest `[diagnostics] top_candidates`.
pub const TOP_CANDIDATES_RANGE: std::ops::RangeInclusive<usize> = 1..=50;

fn parse_diagnostics(table: &Table) -> Result<DiagnosticsSettings, SettingsError> {
    let mut diagnostics = DiagnosticsSettings::default();
    if let Some(value) = table.get("top_candidates") {
        let field = "diagnostics.top_candidates";
        // pydantic's lax int also takes a boolean (`true` is 1).
        let n = match value {
            Value::Boolean(b) => Some(usize::from(*b)),
            other => lax_usize(other),
        }
        .ok_or_else(|| invalid(field, "expected an integer"))?;
        if !TOP_CANDIDATES_RANGE.contains(&n) {
            return Err(invalid(
                field,
                format!(
                    "must be {}-{}",
                    TOP_CANDIDATES_RANGE.start(),
                    TOP_CANDIDATES_RANGE.end()
                ),
            ));
        }
        diagnostics.top_candidates = n;
    }
    Ok(diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("gomoku-rs-settings-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir is writable");
        dir
    }

    #[test]
    fn explicit_config_wins_and_does_not_fall_back() {
        let dir = scratch_dir("explicit");
        let file = dir.join("custom.toml");
        fs::write(&file, "").unwrap();
        fs::write(dir.join(CONFIG_FILENAME), "").unwrap();
        let file_str = file.to_str().unwrap();
        assert_eq!(
            find_config_file_with(Some(file_str), Some(&dir)),
            Some(file.clone())
        );
        let missing = dir.join("missing.toml");
        assert_eq!(
            find_config_file_with(Some(missing.to_str().unwrap()), Some(&dir)),
            None
        );
        assert_eq!(
            find_config_file_with(Some("  "), Some(&dir)),
            Some(dir.canonicalize().unwrap().join(CONFIG_FILENAME))
        );
    }

    #[test]
    fn discovery_uses_the_current_environment_and_the_start_directory() {
        let dir = scratch_dir("environment");
        fs::write(dir.join(CONFIG_FILENAME), "").unwrap();
        // Tests cannot set variables, so this compares with the current value.
        let from_env = env::var(CONFIG_ENV).ok();
        assert_eq!(
            find_config_file(Some(&dir)),
            find_config_file_with(from_env.as_deref(), Some(&dir))
        );
    }

    #[test]
    fn a_tilde_is_the_home_directory() {
        // Without `HOME` a tilde stays as it is.
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "~".into()));
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/a/b.toml"), home.join("a/b.toml"));
        for other in ["~a/b.toml", "a/~", "/a/b.toml"] {
            assert_eq!(expand_home(other), PathBuf::from(other));
        }
    }

    #[test]
    fn the_shortest_win_length_is_accepted() {
        let read = |length: usize| {
            Settings::from_toml_str(&format!("[game]\nwin_length = {length}\n"))
                .map(|settings| settings.game.win_length)
        };
        assert_eq!(read(MIN_WIN_LENGTH).unwrap(), MIN_WIN_LENGTH);
        let err = read(MIN_WIN_LENGTH - 1).unwrap_err();
        assert_eq!(err.field(), Some("game.win_length"));
    }

    #[test]
    fn the_smallest_board_is_accepted() {
        let read = |size: usize| {
            Settings::from_toml_str(&format!("[game]\nboard_size = {size}\nwin_length = 3\n"))
                .map(|settings| settings.game.board_size)
        };
        assert_eq!(read(MIN_BOARD_SIZE).unwrap(), MIN_BOARD_SIZE);
        let err = read(MIN_BOARD_SIZE - 1).unwrap_err();
        assert_eq!(err.field(), Some("game.board_size"));
    }

    #[test]
    fn walk_up_finds_parent_config() {
        let dir = scratch_dir("walk");
        fs::write(dir.join(CONFIG_FILENAME), "").unwrap();
        let nested = dir.join("a").join("b");
        fs::create_dir_all(&nested).unwrap();
        assert_eq!(
            find_config_file_with(None, Some(&nested)),
            Some(dir.canonicalize().unwrap().join(CONFIG_FILENAME))
        );
    }

    #[test]
    fn walk_up_stops_at_project_root() {
        for marker in PROJECT_ROOT_MARKERS {
            let dir = scratch_dir(&format!("root-{marker}"));
            fs::write(dir.join(CONFIG_FILENAME), "").unwrap();
            let project = dir.join("project");
            fs::create_dir_all(project.join("src")).unwrap();
            fs::write(project.join(marker), "").unwrap();
            assert_eq!(
                find_config_file_with(None, Some(&project.join("src"))),
                None,
                "marker {marker}"
            );
        }
    }

    #[test]
    fn missing_explicit_config_falls_back_to_cwd_file_like_python() {
        let dir = scratch_dir("fallback");
        fs::write(dir.join(CONFIG_FILENAME), "[game]\nboard_size = 9\n").unwrap();
        let missing = dir.join("missing.toml");
        let settings = Settings::load_from(Some(missing.to_str().unwrap()), &dir).unwrap();
        assert_eq!(settings.game.board_size, 9);
        let empty = scratch_dir("fallback-empty");
        assert_eq!(
            Settings::load_from(Some(missing.to_str().unwrap()), &empty).unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn python_int_strings() {
        assert_eq!(parse_python_int("1_0"), Some(10));
        assert_eq!(parse_python_int("1_0.00"), Some(10));
        assert_eq!(parse_python_int("+9"), Some(9));
        assert_eq!(parse_python_int("-0"), Some(0));
        for rejected in [
            "1__0", "_1", "1_", "", "9.", ".9", "9e0", "9.5", "-9", "+", "9.0.0",
        ] {
            assert_eq!(parse_python_int(rejected), None, "{rejected:?}");
        }
    }

    #[test]
    fn invalid_toml_is_an_error() {
        assert!(matches!(
            Settings::from_toml_str("[game"),
            Err(SettingsError::Toml { .. })
        ));
    }

    #[test]
    fn win_length_is_checked_against_board_size_in_config() {
        let settings =
            Settings::from_toml_str("[game]\nboard_size = 9\nwin_length = 12\n").unwrap();
        assert_eq!(
            settings.game.config(),
            Err(ConfigError::WinLengthExceedsBoard {
                win_length: 12,
                board_size: 9
            })
        );
    }

    #[test]
    fn lax_floats_follow_pydantic() {
        let f = |text: &str| lax_f64(&format!("v = {text}").parse::<Table>().unwrap()["v"]);
        assert_eq!(f("true"), Some(1.0));
        assert_eq!(f("2"), Some(2.0));
        assert_eq!(f("2.5"), Some(2.5));
        for (text, want) in [
            ("1.5", 1.5),
            (" 2.5 ", 2.5),
            ("1_0.5", 10.5),
            ("+3", 3.0),
            ("1e3", 1000.0),
            ("3.", 3.0),
            (".5", 0.5),
            // pydantic drops single underscores anywhere, not only between digits.
            ("1_.5", 1.5),
            ("1_e1", 10.0),
            ("1e_1", 10.0),
            ("._5", 0.5),
            ("+_1", 1.0),
            ("-_1", -1.0),
        ] {
            assert_eq!(f(&format!("\"{text}\"")), Some(want), "{text}");
        }
        assert!(f("\"inf\"").is_some_and(f64::is_infinite));
        assert!(f("\"in_f\"").is_some_and(f64::is_infinite));
        assert!(f("\"nan\"").is_some_and(f64::is_nan));
        // ...but not next to surrounding whitespace, at either end, or doubled.
        for bad in [
            "0x10", "", "abc", "1__0", "_1", "1_", "_", "1.5_", " 1_0", "1_0 ", "1_ .5",
        ] {
            assert_eq!(f(&format!("\"{bad}\"")), None, "{bad}");
        }
        assert_eq!(f("[1]"), None);
    }

    #[test]
    fn diagnostics_top_candidates() {
        let s = Settings::from_toml_str("[diagnostics]\nenabled = true\ntop_candidates = \"5\"\n")
            .unwrap();
        assert_eq!(s.diagnostics.top_candidates, 5);
        assert_eq!(
            Settings::from_toml_str("")
                .unwrap()
                .diagnostics
                .top_candidates,
            10
        );
        let one = Settings::from_toml_str("[diagnostics]\ntop_candidates = true\n").unwrap();
        assert_eq!(
            one.diagnostics.top_candidates, 1,
            "pydantic reads true as 1"
        );
        for bad in ["0", "51", "\"x\"", "false"] {
            let err = Settings::from_toml_str(&format!("[diagnostics]\ntop_candidates = {bad}\n"))
                .unwrap_err();
            assert_eq!(err.field(), Some("diagnostics.top_candidates"), "{bad}");
        }
    }

    #[test]
    fn api_max_time_limit() {
        let read = |text: &str| Settings::from_toml_str(text).map(|s| s.api.max_time_limit_s);
        assert_eq!(read("").unwrap().to_bits(), 10.0_f64.to_bits());
        for (value, want) in [("0", 0.0_f64), ("2.5", 2.5), ("\"600\"", 600.0)] {
            let text = format!("[api]\nrate_limit_default = \"\"\nmax_time_limit_s = {value}\n");
            assert_eq!(read(&text).unwrap().to_bits(), want.to_bits(), "{value}");
        }
        for bad in ["-1", "600.5", "nan", "\"x\"", "[]"] {
            let err = read(&format!("[api]\nmax_time_limit_s = {bad}\n")).unwrap_err();
            assert_eq!(err.field(), Some("api.max_time_limit_s"), "{bad}");
        }
    }

    #[test]
    fn api_numbers_of_searches() {
        let all = |api: &ApiSettings| (api.max_parallel_searches, api.max_searches_per_client);
        let read = |text: &str| Settings::from_toml_str(text).map(|s| all(&s.api));
        assert_eq!(read("").unwrap(), (0, 0));
        let text = "[api]\nmax_parallel_searches = 3\nmax_searches_per_client = 1\n";
        assert_eq!(read(text).unwrap(), (3, 1));
        for key in ["max_parallel_searches", "max_searches_per_client"] {
            for bad in ["-1", "1.5", "\"x\"", "true"] {
                let err = read(&format!("[api]\n{key} = {bad}\n")).unwrap_err();
                assert_eq!(err.field(), Some(&*format!("api.{key}")), "{bad}");
            }
        }
        let api = ApiSettings::default()
            .with_env(|name| match name {
                "GOMOKU_API__MAX_PARALLEL_SEARCHES" => Some("4".to_owned()),
                "GOMOKU_API__MAX_SEARCHES_PER_CLIENT" => Some("2".to_owned()),
                _ => None,
            })
            .unwrap();
        assert_eq!(all(&api), (4, 2));
    }

    #[test]
    fn api_origins_and_rate_limits() {
        let read = |text: &str| Settings::from_toml_str(text).map(|s| s.api);
        let api = read("").unwrap();
        assert_eq!(api.cors_origins, [""; 0]);
        assert_eq!(api.rate_limit_default, "120/minute");
        assert_eq!(api.rate_limit_compute, "30/minute");
        let text = "[api]\ncors_origins = [\"http://a\", \"*\"]\nrate_limit_default = \"\"\n\
                    rate_limit_compute = \"7/hour\"\nlogfire_console = false\n";
        let api = read(text).unwrap();
        assert_eq!(api.cors_origins, ["http://a", "*"]);
        assert_eq!(api.rate_limit_default, "");
        assert_eq!(api.rate_limit_compute, "7/hour");
        for (field, bad) in [
            ("cors_origins", "\"http://a\""),
            ("cors_origins", "[1]"),
            ("rate_limit_default", "5"),
            ("rate_limit_compute", "[]"),
        ] {
            let err = read(&format!("[api]\n{field} = {bad}\n")).unwrap_err();
            assert_eq!(err.field(), Some(format!("api.{field}").as_str()), "{bad}");
        }
    }

    #[test]
    fn lax_booleans() {
        for (text, expected) in [("\"yes\"", true), ("\"OFF\"", false), ("0", false)] {
            let settings =
                Settings::from_toml_str(&format!("[recording]\nenabled = {text}\n")).unwrap();
            assert_eq!(settings.recording.enabled, expected, "{text}");
        }
        assert!(Settings::from_toml_str("[recording]\nenabled = 2\n").is_err());
        let b = |text: &str| lax_bool(&format!("v = {text}").parse::<Table>().unwrap()["v"]);
        assert_eq!(b("1.0"), Some(true));
        assert_eq!(b("0.0"), Some(false));
        assert_eq!(b("-0.0"), Some(false));
        for near in ["1e-20", "0.9999999999999999", "1.0000000000000002"] {
            assert_eq!(
                b(near),
                None,
                "pydantic takes only exactly 0.0 or 1.0: {near}"
            );
        }
    }

    #[test]
    fn lax_integers_read_negative_zero_as_zero() {
        let u = |text: &str| lax_usize(&format!("v = {text}").parse::<Table>().unwrap()["v"]);
        assert_eq!(u("-0.0"), Some(0));
        assert_eq!(u("0.0"), Some(0));
        assert_eq!(u("\"-0\""), Some(0));
        assert_eq!(u("3.0"), Some(3));
        assert_eq!(u("-1.0"), None);
    }
}

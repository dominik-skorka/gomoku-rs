//! Game recordings: capture a game as JSON for later playback.
//!
//! Port of `gomoku/recorder.py`. The JSON matches the Python format
//! (`format_version` 1): Rust reads Python recordings and Python's
//! `load_record` reads Rust recordings.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::{Timestamp, ToSpan as _};
use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};

use crate::game::{GameObserver, ObserverError};
use crate::models::{GameConfig, GameResult, Move, Stone};

/// A single move with timing metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedMove {
    /// Move number, from 1.
    pub number: u32,
    /// Who played it.
    pub stone: Stone,
    /// Where.
    #[serde(rename = "move")]
    pub mv: Move,
    /// When it was recorded (UTC).
    #[serde(with = "py_timestamp")]
    pub timestamp: Timestamp,
    /// Milliseconds since the previous move (or the start).
    pub think_time_ms: u64,
}

/// Identity and configuration of one player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerInfo {
    /// The player's colour.
    pub stone: Stone,
    /// Brain or provider name.
    pub provider: String,
    /// The player's settings as written by the implementation that recorded it.
    #[serde(default)]
    pub settings: serde_json::Map<String, serde_json::Value>,
}

/// A complete (or, while a game runs, partial) recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameRecord {
    /// Recording format version; this crate writes 1.
    #[serde(default = "format_version")]
    pub format_version: u32,
    /// When the game started (UTC).
    #[serde(with = "py_timestamp")]
    pub started_at: Timestamp,
    /// When the game ended, `None` for an unfinished game.
    #[serde(default, with = "py_timestamp::option")]
    pub ended_at: Option<Timestamp>,
    /// Board configuration.
    pub game_config: GameConfig,
    /// Both players.
    pub players: Vec<PlayerInfo>,
    /// Moves in order.
    #[serde(default)]
    pub moves: Vec<RecordedMove>,
    /// The result, `None` for an unfinished game.
    #[serde(default)]
    pub result: Option<GameResult>,
}

fn format_version() -> u32 {
    1
}

/// Reading or writing a recording failed.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    /// File system error.
    #[error("{path}: {source}")]
    Io {
        /// The file or directory involved.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The file is not a valid recording.
    #[error("{path}: invalid recording: {source}")]
    Json {
        /// The file involved.
        path: PathBuf,
        /// The underlying error.
        source: serde_json::Error,
    },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> RecordError + '_ {
    move |source| RecordError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The recording as pretty JSON with two-space indentation, as Python writes it.
///
/// # Panics
///
/// Never: every field serializes to JSON.
#[must_use]
pub fn to_json(record: &GameRecord) -> String {
    serde_json::to_string_pretty(record).expect("a GameRecord always serializes to JSON")
}

/// File name used by Python for a game started at `started_at`:
/// `gomoku_<YYYYmmdd_HHMMSS>.json` (UTC).
#[must_use]
pub fn file_name(started_at: Timestamp) -> String {
    format!("gomoku_{}.json", started_at.strftime("%Y%m%d_%H%M%S"))
}

/// Save `record` as JSON in `directory` (created if missing); returns the path.
///
/// # Errors
///
/// [`RecordError::Io`] when the directory or file cannot be written.
pub fn save_record(record: &GameRecord, directory: &Path) -> Result<PathBuf, RecordError> {
    fs::create_dir_all(directory).map_err(io_error(directory))?;
    let path = directory.join(file_name(record.started_at));
    fs::write(&path, to_json(record)).map_err(io_error(&path))?;
    Ok(path)
}

/// Load a recording from a JSON file.
///
/// # Errors
///
/// [`RecordError::Io`] when the file cannot be read, [`RecordError::Json`]
/// when it is not a valid recording.
pub fn load_record(path: &Path) -> Result<GameRecord, RecordError> {
    let text = fs::read_to_string(path).map_err(io_error(path))?;
    serde_json::from_str(&text).map_err(|source| RecordError::Json {
        path: path.to_path_buf(),
        source,
    })
}

/// Lower-case hex MD5 of `bytes`.
#[must_use]
pub fn md5_hex(bytes: &[u8]) -> String {
    Md5::digest(bytes)
        .iter()
        .fold(String::with_capacity(32), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// A source of the current time, replaceable in tests.
pub type Clock = Box<dyn FnMut() -> Timestamp + Send>;

/// The current UTC time truncated to microseconds, as Python records it.
#[must_use]
pub fn system_now() -> Timestamp {
    truncate_to_micros(Timestamp::now())
}

fn truncate_to_micros(ts: Timestamp) -> Timestamp {
    let extra_nanos = ts.subsec_nanosecond() % 1_000;
    ts.checked_sub(i64::from(extra_nanos).nanoseconds())
        .unwrap_or(ts)
}

/// Milliseconds as Python computes them: `int(delta.total_seconds() * 1000)`,
/// a float product truncated toward zero (1.001 s gives 1000, not 1001).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "mirrors Python's float arithmetic; deltas are far below 2^53 microseconds"
)]
fn think_time_ms(micros: i128) -> u64 {
    let seconds = micros as f64 / 1e6;
    let millis = (seconds * 1000.0).trunc();
    if millis <= 0.0 { 0 } else { millis as u64 }
}

/// Accumulates moves during a game and writes the recording.
///
/// With a directory, the JSON file is created at once and rewritten after
/// every move, so a partial recording survives a crash; [`Self::finalize`]
/// writes the finished file and a companion `.md5sum` (`<md5>  <file name>`).
pub struct GameRecorder {
    game_config: GameConfig,
    players: Vec<PlayerInfo>,
    moves: Vec<RecordedMove>,
    started_at: Timestamp,
    last_timestamp: Timestamp,
    path: Option<PathBuf>,
    clock: Clock,
}

impl GameRecorder {
    /// A recorder using the system clock.
    ///
    /// # Errors
    ///
    /// [`RecordError::Io`] when the directory or the initial file cannot be written.
    pub fn new(
        game_config: GameConfig,
        players: Vec<PlayerInfo>,
        directory: Option<&Path>,
    ) -> Result<Self, RecordError> {
        Self::with_clock(game_config, players, directory, Box::new(system_now))
    }

    /// A recorder using `clock` for every timestamp.
    ///
    /// # Errors
    ///
    /// [`RecordError::Io`] when the directory or the initial file cannot be written.
    pub fn with_clock(
        game_config: GameConfig,
        players: Vec<PlayerInfo>,
        directory: Option<&Path>,
        mut clock: Clock,
    ) -> Result<Self, RecordError> {
        let started_at = clock();
        let path = match directory {
            Some(dir) => {
                fs::create_dir_all(dir).map_err(io_error(dir))?;
                Some(dir.join(file_name(started_at)))
            }
            None => None,
        };
        let recorder = Self {
            game_config,
            players,
            moves: Vec::new(),
            started_at,
            last_timestamp: started_at,
            path,
            clock,
        };
        recorder.write(&recorder.snapshot(None, None))?;
        Ok(recorder)
    }

    /// Path of the recording file, `None` without a directory.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Record a move with its timestamp and think time.
    ///
    /// # Errors
    ///
    /// [`RecordError::Io`] when the file cannot be rewritten.
    pub fn record_move(&mut self, stone: Stone, mv: Move) -> Result<(), RecordError> {
        let now = (self.clock)();
        let think_time_ms = think_time_ms(now.duration_since(self.last_timestamp).as_micros());
        let number = u32::try_from(self.moves.len() + 1).unwrap_or(u32::MAX);
        self.moves.push(RecordedMove {
            number,
            stone,
            mv,
            timestamp: now,
            think_time_ms,
        });
        self.last_timestamp = now;
        self.write(&self.snapshot(None, None))
    }

    /// Build the finished recording, write it and its `.md5sum`.
    ///
    /// # Errors
    ///
    /// [`RecordError::Io`] when a file cannot be written.
    pub fn finalize(&mut self, result: &GameResult) -> Result<GameRecord, RecordError> {
        let ended_at = (self.clock)();
        let record = self.snapshot(Some(ended_at), Some(result.clone()));
        if let Some(path) = &self.path {
            let json = to_json(&record);
            fs::write(path, &json).map_err(io_error(path))?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let sum_path = path.with_extension("md5sum");
            fs::write(&sum_path, format!("{}  {name}\n", md5_hex(json.as_bytes())))
                .map_err(io_error(&sum_path))?;
        }
        Ok(record)
    }

    fn snapshot(&self, ended_at: Option<Timestamp>, result: Option<GameResult>) -> GameRecord {
        GameRecord {
            format_version: format_version(),
            started_at: self.started_at,
            ended_at,
            game_config: self.game_config,
            players: self.players.clone(),
            moves: self.moves.clone(),
            result,
        }
    }

    fn write(&self, record: &GameRecord) -> Result<(), RecordError> {
        match &self.path {
            Some(path) => fs::write(path, to_json(record)).map_err(io_error(path)),
            None => Ok(()),
        }
    }
}

impl GameObserver for GameRecorder {
    fn on_move(&mut self, stone: Stone, mv: Move) -> Result<(), ObserverError> {
        Ok(self.record_move(stone, mv)?)
    }

    fn on_game_end(&mut self, result: &GameResult) -> Result<(), ObserverError> {
        self.finalize(result)?;
        Ok(())
    }
}

/// Timestamps as Python/pydantic writes UTC datetimes: RFC 3339 with `Z`,
/// six fractional digits, or none when the fraction is zero.
mod py_timestamp {
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer, de};

    pub(super) fn format(ts: Timestamp) -> String {
        if ts.subsec_nanosecond() == 0 {
            format!("{ts:.0}")
        } else {
            format!("{ts:.6}")
        }
    }

    pub(super) fn serialize<S: Serializer>(
        ts: &Timestamp,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format(*ts))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Timestamp, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }

    pub(super) mod option {
        use jiff::Timestamp;
        use serde::{Deserialize, Deserializer, Serializer};

        #[allow(clippy::ref_option, reason = "signature required by serde(with)")]
        pub(in super::super) fn serialize<S: Serializer>(
            ts: &Option<Timestamp>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            match ts {
                Some(ts) => serializer.serialize_str(&super::format(*ts)),
                None => serializer.serialize_none(),
            }
        }

        pub(in super::super) fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<Timestamp>, D::Error> {
            Option::<String>::deserialize(deserializer)?
                .map(|text| text.parse().map_err(serde::de::Error::custom))
                .transpose()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_match_python_format() {
        let whole: Timestamp = "2026-04-05T15:00:00Z".parse().unwrap();
        let fraction: Timestamp = "2026-04-05T15:00:06.757Z".parse().unwrap();
        assert_eq!(py_timestamp::format(whole), "2026-04-05T15:00:00Z");
        assert_eq!(
            py_timestamp::format(fraction),
            "2026-04-05T15:00:06.757000Z"
        );
    }

    #[test]
    fn system_time_is_truncated_to_microseconds() {
        let exact: Timestamp = "2026-04-05T15:00:06.123456789Z".parse().unwrap();
        let truncated: Timestamp = "2026-04-05T15:00:06.123456Z".parse().unwrap();
        assert_eq!(truncate_to_micros(exact), truncated);

        let before = truncate_to_micros(Timestamp::now());
        let now = system_now();
        assert_eq!(now.subsec_nanosecond() % 1_000, 0);
        assert!(before <= now && now <= Timestamp::now());
    }

    #[test]
    fn think_time_truncates_like_python() {
        // Python: int(timedelta(microseconds=m).total_seconds() * 1000)
        assert_eq!(think_time_ms(1_001_000), 1000);
        assert_eq!(think_time_ms(1_500_000), 1500);
        assert_eq!(think_time_ms(999), 0);
        assert_eq!(think_time_ms(-5), 0);
    }

    #[test]
    fn md5_of_empty_input() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    }
}

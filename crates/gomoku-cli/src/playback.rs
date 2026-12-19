//! `gomoku playback`: step through a recorded game.
//!
//! Port of `gomoku_cli/playback.py` without the diagnostics overlay. In a
//! terminal, the arrow keys step and `q` quits (raw mode is on only while
//! a key is read). When stdin is not a terminal, lines `n` (next), `p`
//! (previous) and `q` (quit) do the same, and the end of input quits;
//! Python needs a terminal here.

use std::io::{self, BufRead, IsTerminal, Write};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use gomoku_core::recorder::GameRecord;
use gomoku_core::{Board, Stone};

use crate::CliError;
use crate::display::{Style, render_board, render_playback_info, render_result};

/// A navigation command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Next,
    Previous,
    Quit,
    /// Any other key: the position is shown again, as in Python.
    Other,
}

/// Where navigation commands come from.
pub trait KeySource {
    /// The footer naming the keys.
    fn help(&self) -> &'static str;

    /// Wait for the next command.
    ///
    /// # Errors
    ///
    /// Reading the terminal or the input failed.
    fn next_key(&mut self) -> io::Result<Key>;
}

/// Line commands from a pipe or file.
pub struct LineKeys<R: BufRead> {
    input: R,
}

impl<R: BufRead> LineKeys<R> {
    pub fn new(input: R) -> Self {
        Self { input }
    }
}

impl<R: BufRead> KeySource for LineKeys<R> {
    fn help(&self) -> &'static str {
        "  n next  |  p previous  |  q quit"
    }

    fn next_key(&mut self) -> io::Result<Key> {
        let mut line = String::new();
        if self.input.read_line(&mut line)? == 0 {
            return Ok(Key::Quit);
        }
        Ok(match line.trim().to_ascii_lowercase().as_str() {
            "n" => Key::Next,
            "p" => Key::Previous,
            "q" => Key::Quit,
            _ => Key::Other,
        })
    }
}

/// Turns raw mode off when dropped, also on an error or a panic unwinding.
struct RawModeGuard;

impl RawModeGuard {
    fn enable() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        // Nothing more can be done if the terminal refuses here.
        let _ = terminal::disable_raw_mode();
    }
}

/// Single key presses from the terminal.
pub struct TerminalKeys;

impl KeySource for TerminalKeys {
    fn help(&self) -> &'static str {
        "  ← previous  |  → next  |  q quit"
    }

    fn next_key(&mut self) -> io::Result<Key> {
        let _raw = RawModeGuard::enable()?;
        loop {
            // Resize, focus and key release events are skipped.
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                return Ok(match key.code {
                    KeyCode::Right => Key::Next,
                    KeyCode::Left => Key::Previous,
                    KeyCode::Char('q' | 'Q') => Key::Quit,
                    // Raw mode turns Ctrl+C into a key; let it quit too.
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        Key::Quit
                    }
                    _ => Key::Other,
                });
            }
        }
    }
}

/// The position after `index` moves; `index` must not exceed the moves of
/// a record checked by [`check_record`].
fn board_after(record: &GameRecord, index: usize) -> Board {
    let mut board = Board::new(record.game_config.board_size())
        .expect("a loaded GameConfig has a supported board size");
    for m in &record.moves[..index] {
        board = board
            .place_stone(m.mv, m.stone)
            .expect("check_record verified every move");
    }
    board
}

/// Every move must be legal in order, so that playback cannot fail later.
///
/// # Errors
///
/// The first illegal move, or an invalid board size.
pub fn check_record(record: &GameRecord) -> Result<(), PlaybackError> {
    let mut board = Board::new(record.game_config.board_size())?;
    for m in &record.moves {
        if m.stone == Stone::Empty {
            return Err(PlaybackError::NoStone(m.number));
        }
        board = board
            .place_stone(m.mv, m.stone)
            .map_err(|source| PlaybackError::IllegalMove {
                number: m.number,
                mv: m.mv,
                source,
            })?;
    }
    Ok(())
}

/// Why a recording cannot be played back.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlaybackError {
    /// The recorded board size is invalid.
    #[error(transparent)]
    BoardSize(#[from] gomoku_core::ConfigError),
    /// A move without a stone.
    #[error("move {0} has no stone")]
    NoStone(u32),
    /// A move that cannot be placed.
    #[error("move {number} ({mv}): {source}")]
    IllegalMove {
        /// The move's number.
        number: u32,
        /// The move.
        mv: gomoku_core::Move,
        /// Why it cannot be placed.
        source: gomoku_core::MoveError,
    },
}

/// Clamp `--from-move` to `0..=total` like Python.
pub fn start_index(from_move: i64, total: usize) -> usize {
    usize::try_from(from_move.max(0)).map_or(total, |n| n.min(total))
}

/// Show `record` from move `from_move`, navigating with `keys`.
///
/// # Errors
///
/// Writing the output or reading a key failed; the record has an illegal
/// move.
pub fn navigate(
    record: &GameRecord,
    from_move: i64,
    keys: &mut dyn KeySource,
    out: &mut dyn Write,
    style: Style,
) -> Result<(), CliError> {
    check_record(record).map_err(|e| CliError::from(format!("invalid recording: {e}")))?;
    let io_err = CliError::from;
    let total = record.moves.len();
    let mut current = start_index(from_move, total);
    render_playback_info(out, record, style).map_err(io_err)?;
    loop {
        let board = board_after(record, current);
        let last_move = current.checked_sub(1).map(|i| record.moves[i].mv);
        let winning = match &record.result {
            Some(result) if current == total => result.winning_moves.as_deref(),
            _ => None,
        };
        render_board(out, &board, last_move, winning, style).map_err(io_err)?;
        if let Some(i) = current.checked_sub(1) {
            let m = &record.moves[i];
            writeln!(
                out,
                "  Move {}/{total}: {} → {}  (think: {}ms)",
                m.number, m.stone, m.mv, m.think_time_ms
            )
            .map_err(io_err)?;
        } else {
            writeln!(out, "  Start — move 0/{total}").map_err(io_err)?;
        }
        if current == total
            && let Some(result) = &record.result
        {
            render_result(out, result, total, style).map_err(io_err)?;
        }
        writeln!(out, "\n{}", keys.help()).map_err(io_err)?;
        out.flush().map_err(io_err)?;

        match keys.next_key().map_err(io_err)? {
            Key::Quit => return Ok(()),
            Key::Next if current < total => current += 1,
            Key::Previous if current > 0 => current -= 1,
            _ => {}
        }
    }
}

/// Run playback on stdout, with arrow keys when stdin is a terminal and
/// line commands otherwise.
///
/// # Errors
///
/// See [`navigate`].
pub fn run(record: &GameRecord, from_move: i64) -> Result<(), CliError> {
    let style = Style::new(io::stdout().is_terminal());
    let mut out = io::stdout();
    if io::stdin().is_terminal() {
        navigate(record, from_move, &mut TerminalKeys, &mut out, style)
    } else {
        let mut keys = LineKeys::new(io::stdin().lock());
        navigate(record, from_move, &mut keys, &mut out, style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_move_is_clamped() {
        assert_eq!(start_index(-5, 10), 0);
        assert_eq!(start_index(0, 10), 0);
        assert_eq!(start_index(3, 10), 3);
        assert_eq!(start_index(99, 10), 10);
        assert_eq!(start_index(i64::MAX, 0), 0);
    }

    #[test]
    fn line_commands() {
        let mut keys = LineKeys::new("n\n P \nq\nx\n".as_bytes());
        assert_eq!(keys.next_key().unwrap(), Key::Next);
        assert_eq!(keys.next_key().unwrap(), Key::Previous);
        assert_eq!(keys.next_key().unwrap(), Key::Quit);
        assert_eq!(keys.next_key().unwrap(), Key::Other);
        assert_eq!(keys.next_key().unwrap(), Key::Quit);
    }
}

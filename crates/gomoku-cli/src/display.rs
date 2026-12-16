//! Board, result and recording header output.
//!
//! Port of `gomoku_cli/display.py`. Python prints with Rich; this module
//! writes the same layout and texts to any [`Write`], with ANSI colours
//! only when [`Style`] enables them (stdout is a terminal).

use std::io::{self, Write};

use gomoku_core::recorder::GameRecord;
use gomoku_core::{Board, GameResult, Move, Stone};
use serde_json::Value as Json;

/// ANSI SGR parameters for the styles Python's Rich markup uses.
pub mod sgr {
    pub const BOLD: &str = "1";
    pub const BOLD_CYAN: &str = "1;36";
    pub const BOLD_RED: &str = "1;31";
    pub const BOLD_GREEN: &str = "1;32";
    pub const BOLD_YELLOW: &str = "1;33";
    pub const BOLD_BRIGHT_YELLOW: &str = "1;93";
    pub const RED: &str = "31";
    pub const WHITE: &str = "37";
    pub const BRIGHT_WHITE: &str = "97";
    pub const DIM: &str = "2";
}

/// Whether output is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    colour: bool,
}

impl Style {
    /// Colours on or off.
    pub fn new(colour: bool) -> Self {
        Self { colour }
    }

    /// `text` wrapped in the SGR `code` when colours are on.
    pub fn paint(self, text: &str, code: &str) -> String {
        if self.colour {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

fn stone_char(stone: Stone) -> char {
    match stone {
        Stone::Empty => '·',
        Stone::Black => '●',
        Stone::White => '○',
    }
}

fn column_labels(out: &mut dyn Write, size: usize, style: Style) -> io::Result<()> {
    let mut line = String::from("   ");
    for col in 0..size {
        let letter = char::from(b'A' + u8::try_from(col).unwrap_or(0));
        line.push_str(&style.paint(&format!(" {letter}"), sgr::BOLD_CYAN));
    }
    writeln!(out, "{line}")
}

/// The board with column letters above and below, row numbers on both
/// sides, the last move and the winning line highlighted.
///
/// # Errors
///
/// Writing to `out` failed.
pub fn render_board(
    out: &mut dyn Write,
    board: &Board,
    last_move: Option<Move>,
    winning_moves: Option<&[Move]>,
    style: Style,
) -> io::Result<()> {
    let size = board.size();
    column_labels(out, size, style)?;
    for row in 0..size {
        let mut line = style.paint(&format!("{:2} ", row + 1), sgr::BOLD_CYAN);
        for col in 0..size {
            let stone = board.get(row, col).unwrap_or(Stone::Empty);
            let cell = format!(" {}", stone_char(stone));
            let here = |mv: &Move| usize::from(mv.row) == row && usize::from(mv.col) == col;
            let code = if winning_moves.is_some_and(|w| w.iter().any(here)) {
                sgr::BOLD_BRIGHT_YELLOW
            } else if last_move.as_ref().is_some_and(here) {
                if stone == Stone::Black {
                    sgr::BOLD_RED
                } else {
                    sgr::BOLD_GREEN
                }
            } else {
                match stone {
                    Stone::Black => sgr::WHITE,
                    Stone::White => sgr::BRIGHT_WHITE,
                    Stone::Empty => sgr::DIM,
                }
            };
            line.push_str(&style.paint(&cell, code));
        }
        line.push_str(&style.paint(&format!("  {}", row + 1), sgr::BOLD_CYAN));
        writeln!(out, "{line}")?;
    }
    column_labels(out, size, style)
}

/// `Black wins after N moves!` with the winning line, or the draw line.
///
/// # Errors
///
/// Writing to `out` failed.
pub fn render_result(
    out: &mut dyn Write,
    result: &GameResult,
    total_turns: usize,
    style: Style,
) -> io::Result<()> {
    match result.winner {
        None => writeln!(
            out,
            "\n{} Board filled after {total_turns} moves.",
            style.paint("Draw!", sgr::BOLD_YELLOW)
        ),
        Some(winner) => {
            writeln!(
                out,
                "\n{} after {total_turns} moves!",
                style.paint(&format!("{winner} wins"), sgr::BOLD_GREEN)
            )?;
            match result.winning_moves.as_deref() {
                Some(moves) if !moves.is_empty() => {
                    let line: Vec<String> = moves.iter().map(|m| m.position()).collect();
                    let text = format!("Winning line: {}", line.join(", "));
                    writeln!(out, "{}", style.paint(&text, sgr::DIM))
                }
                _ => Ok(()),
            }
        }
    }
}

/// A JSON setting value as Python's `str()` prints the loaded value.
fn py_str(value: &Json) -> String {
    match value {
        Json::String(s) => s.clone(),
        other => py_repr(other),
    }
}

/// A JSON value as Python's `repr()` prints the loaded value.
fn py_repr(value: &Json) -> String {
    match value {
        Json::Null => "None".to_owned(),
        Json::Bool(true) => "True".to_owned(),
        Json::Bool(false) => "False".to_owned(),
        Json::Number(n) => n.to_string(),
        Json::String(s) => crate::spec::py_repr(s),
        Json::Array(items) => {
            let items: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", items.join(", "))
        }
        Json::Object(map) => {
            let items: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", crate::spec::py_repr(k), py_repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// Header of `playback`: board size, players, times, moves and result.
///
/// # Errors
///
/// Writing to `out` failed.
pub fn render_playback_info(
    out: &mut dyn Write,
    record: &GameRecord,
    style: Style,
) -> io::Result<()> {
    let size = record.game_config.board_size();
    writeln!(
        out,
        "\n{} — Playback",
        style.paint(&format!("Gomoku {size}x{size}"), sgr::BOLD)
    )?;
    for player in &record.players {
        let settings: Vec<String> = player
            .settings
            .iter()
            .map(|(k, v)| format!("{k}={}", py_str(v)))
            .collect();
        let label = if settings.is_empty() {
            player.provider.clone()
        } else {
            format!("{} ({})", player.provider, settings.join(", "))
        };
        writeln!(out, "  {}: {label}", player.stone)?;
    }
    let format = "%Y-%m-%d %H:%M:%S";
    let started = record.started_at.strftime(format).to_string();
    let ended = record.ended_at.map_or_else(
        || "unfinished".to_owned(),
        |t| t.strftime(format).to_string(),
    );
    writeln!(out, "  Played: {started} → {ended}")?;
    let outcome = match &record.result {
        None => "unfinished".to_owned(),
        Some(GameResult { winner: None, .. }) => "Draw".to_owned(),
        Some(GameResult {
            winner: Some(winner),
            ..
        }) => format!("{winner} wins"),
    };
    writeln!(
        out,
        "  Moves: {}  |  Result: {outcome}\n",
        record.moves.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(f: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> String {
        let mut buffer = Vec::new();
        f(&mut buffer).unwrap();
        String::from_utf8(buffer).unwrap()
    }

    #[test]
    fn plain_board_matches_python_layout() {
        let board = Board::new(5)
            .unwrap()
            .place_stone(Move::new(0, 0), Stone::Black)
            .unwrap()
            .place_stone(Move::new(4, 1), Stone::White)
            .unwrap();
        let out = text(|o| render_board(o, &board, Some(Move::new(4, 1)), None, Style::new(false)));
        let expected = "    A B C D E\n \
                        1  ● · · · ·  1\n \
                        2  · · · · ·  2\n \
                        3  · · · · ·  3\n \
                        4  · · · · ·  4\n \
                        5  · ○ · · ·  5\n    \
                        A B C D E\n";
        assert_eq!(out, expected);
    }

    #[test]
    fn two_digit_rows_are_right_aligned() {
        let board = Board::new(10).unwrap();
        let out = text(|o| render_board(o, &board, None, None, Style::new(false)));
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[1].starts_with(" 1  · "));
        assert!(lines[10].starts_with("10  · "));
        assert!(lines[10].ends_with("·  10"));
    }

    #[test]
    fn colours_highlight_last_move_and_winning_line() {
        let board = Board::new(5)
            .unwrap()
            .place_stone(Move::new(0, 0), Stone::Black)
            .unwrap()
            .place_stone(Move::new(1, 1), Stone::White)
            .unwrap();
        let style = Style::new(true);
        let last = text(|o| render_board(o, &board, Some(Move::new(1, 1)), None, style));
        assert!(last.contains("\x1b[1;32m ○\x1b[0m"));
        assert!(last.contains("\x1b[37m ●\x1b[0m"));
        let won = text(|o| render_board(o, &board, None, Some(&[Move::new(0, 0)]), style));
        assert!(won.contains("\x1b[1;93m ●\x1b[0m"));
        let plain = text(|o| render_board(o, &board, None, None, Style::new(false)));
        assert!(!plain.contains('\x1b'));
    }

    #[test]
    fn results() {
        let win = GameResult {
            winner: Some(Stone::Black),
            winning_moves: Some((0..5).map(|c| Move::new(4, c)).collect()),
        };
        assert_eq!(
            text(|o| render_result(o, &win, 17, Style::new(false))),
            "\nBlack wins after 17 moves!\nWinning line: A5, B5, C5, D5, E5\n"
        );
        assert_eq!(
            text(|o| render_result(o, &GameResult::default(), 25, Style::new(false))),
            "\nDraw! Board filled after 25 moves.\n"
        );
    }

    #[test]
    fn python_str_of_settings() {
        assert_eq!(py_str(&Json::from("pattern")), "pattern");
        assert_eq!(py_str(&Json::from(2)), "2");
        assert_eq!(py_str(&Json::Bool(true)), "True");
        assert_eq!(py_str(&Json::Null), "None");
        assert_eq!(
            py_str(&serde_json::json!(["a", 1, {"k": false}])),
            "['a', 1, {'k': False}]"
        );
    }
}

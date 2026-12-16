//! The human player: moves typed as `H8`.
//!
//! Port of `gomoku_cli/keyboard.py`. Input comes from any [`BufRead`]
//! shared by both players (both may be human), prompts go to any
//! [`Write`].

use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::rc::Rc;

use gomoku_core::{Board, Move, Player, Stone};

use crate::display::{Style, sgr};

/// Returned by [`KeyboardPlayer::get_move`] once the input is closed or the
/// terminal fails: a cell off every board, so the game stops with an invalid
/// move and the caller reads [`KeyboardPlayer::stop_reason`].
pub const INPUT_CLOSED: Move = Move {
    row: u8::MAX,
    col: u8::MAX,
};

/// Why a typed move was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    /// Not a letter followed by one or two digits.
    Format,
    /// Outside the board.
    OutOfBounds,
    /// The cell is taken.
    Occupied,
}

/// Parse `raw` (`h8`, ` H8 `) as a free cell of `board`.
///
/// # Errors
///
/// The reason the input is not a playable move.
pub fn parse_move(raw: &str, board: &Board) -> Result<Move, InputError> {
    let raw = raw.trim();
    let mut chars = raw.chars();
    let letter = chars
        .next()
        .filter(char::is_ascii_alphabetic)
        .ok_or(InputError::Format)?;
    let digits = chars.as_str();
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(InputError::Format);
    }
    let number: u8 = digits.parse().map_err(|_| InputError::Format)?;
    let col = u8::try_from(letter.to_ascii_uppercase()).map_err(|_| InputError::Format)? - b'A';
    // Row 0 (`A0`) is off the board, like Python's row -1.
    let row = number.checked_sub(1).ok_or(InputError::OutOfBounds)?;
    let mv = Move::new(row, col);
    let size = board.size();
    if usize::from(row) >= size || usize::from(col) >= size {
        return Err(InputError::OutOfBounds);
    }
    if !board.is_valid_move(mv) {
        return Err(InputError::Occupied);
    }
    Ok(mv)
}

/// Reads moves from the terminal (or a script) and asks again until one
/// is playable.
pub struct KeyboardPlayer<W: Write> {
    input: Rc<RefCell<dyn BufRead>>,
    output: W,
    style: Style,
    stopped: Rc<RefCell<Option<String>>>,
}

impl<W: Write> KeyboardPlayer<W> {
    /// A player reading `input` and prompting on `output`.
    pub fn new(input: Rc<RefCell<dyn BufRead>>, output: W, style: Style) -> Self {
        Self {
            input,
            output,
            style,
            stopped: Rc::new(RefCell::new(None)),
        }
    }

    /// Why the player stopped without a move: the input ended, or reading
    /// the input or writing the prompt failed. `None` while it plays.
    pub fn stop_reason(&self) -> Rc<RefCell<Option<String>>> {
        Rc::clone(&self.stopped)
    }

    fn read_move(&mut self, board: &Board, stone: Stone) -> std::io::Result<Option<Move>> {
        let style = self.style;
        loop {
            write!(
                self.output,
                "{} — enter move (e.g. H8): ",
                style.paint(&stone.to_string(), sgr::BOLD)
            )?;
            self.output.flush()?;
            let mut line = String::new();
            if self.input.borrow_mut().read_line(&mut line)? == 0 {
                writeln!(self.output)?;
                return Ok(None);
            }
            match parse_move(&line, board) {
                Ok(mv) => return Ok(Some(mv)),
                Err(InputError::Format) => writeln!(
                    self.output,
                    "{} Use letter + number, e.g. H8",
                    style.paint("Invalid format.", sgr::RED)
                )?,
                Err(InputError::OutOfBounds) => writeln!(
                    self.output,
                    "{} Board is {size}x{size}",
                    style.paint("Out of bounds.", sgr::RED),
                    size = board.size()
                )?,
                Err(InputError::Occupied) => writeln!(
                    self.output,
                    "{} Choose another.",
                    style.paint("Cell already occupied.", sgr::RED)
                )?,
            }
        }
    }
}

impl<W: Write> Player for KeyboardPlayer<W> {
    fn name(&self) -> &'static str {
        "keyboard"
    }

    fn get_move(&mut self, board: &Board, stone: Stone) -> Move {
        let reason = match self.read_move(board, stone) {
            Ok(Some(mv)) => return mv,
            Ok(None) => "keyboard input closed before the game ended".to_owned(),
            Err(error) => format!("keyboard input or prompt failed: {error}"),
        };
        *self.stopped.borrow_mut() = Some(reason);
        INPUT_CLOSED
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn board() -> Board {
        Board::new(9)
            .unwrap()
            .place_stone(Move::new(4, 4), Stone::Black)
            .unwrap()
    }

    #[test]
    fn keyboard_parses_letters_in_either_case() {
        assert_eq!(parse_move("h8", &board()), Ok(Move::new(7, 7)));
        assert_eq!(parse_move(" A1 \n", &board()), Ok(Move::new(0, 0)));
        assert_eq!(parse_move("I09", &board()), Ok(Move::new(8, 8)));
    }

    #[test]
    fn keyboard_rejects_bad_input() {
        let b = board();
        for raw in ["", "8H", "H", "H123", "HH8", "H-1", "é5", "H 8"] {
            assert_eq!(parse_move(raw, &b), Err(InputError::Format), "{raw:?}");
        }
        for raw in ["J1", "A10", "A0", "Z99"] {
            assert_eq!(parse_move(raw, &b), Err(InputError::OutOfBounds), "{raw:?}");
        }
        assert_eq!(parse_move("E5", &b), Err(InputError::Occupied));
    }

    #[test]
    fn keyboard_asks_again_until_a_move_is_playable() {
        let input: Rc<RefCell<dyn BufRead>> = Rc::new(RefCell::new(Cursor::new("x\nJ1\ne5\nd4\n")));
        let mut output = Vec::new();
        let mut player = KeyboardPlayer::new(input, &mut output, Style::new(false));
        assert_eq!(player.get_move(&board(), Stone::White), Move::new(3, 3));
        assert_eq!(*player.stop_reason().borrow(), None);
        drop(player);
        let text = String::from_utf8(output).unwrap();
        assert_eq!(
            text,
            "White — enter move (e.g. H8): Invalid format. Use letter + number, e.g. H8\n\
             White — enter move (e.g. H8): Out of bounds. Board is 9x9\n\
             White — enter move (e.g. H8): Cell already occupied. Choose another.\n\
             White — enter move (e.g. H8): "
        );
    }

    /// A writer that always fails, like stdout on a closed pipe.
    struct BrokenPipe;

    impl Write for BrokenPipe {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn keyboard_reports_a_failed_prompt_as_such() {
        let input: Rc<RefCell<dyn BufRead>> = Rc::new(RefCell::new(Cursor::new("e5\n")));
        let mut player = KeyboardPlayer::new(input, BrokenPipe, Style::new(false));
        assert_eq!(player.get_move(&board(), Stone::Black), INPUT_CLOSED);
        let reason = player.stop_reason().borrow().clone().unwrap();
        assert!(
            reason.starts_with("keyboard input or prompt failed: "),
            "{reason}"
        );
    }

    #[test]
    fn keyboard_reports_closed_input() {
        let input: Rc<RefCell<dyn BufRead>> = Rc::new(RefCell::new(Cursor::new("zz\n")));
        let mut player = KeyboardPlayer::new(input, Vec::new(), Style::new(false));
        assert_eq!(player.get_move(&board(), Stone::Black), INPUT_CLOSED);
        assert_eq!(
            player.stop_reason().borrow().as_deref(),
            Some("keyboard input closed before the game ended")
        );
    }
}

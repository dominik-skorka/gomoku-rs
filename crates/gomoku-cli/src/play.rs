//! `gomoku play`: one game in the terminal.
//!
//! Port of the `play` command of `gomoku_cli/main.py` without the
//! later-phase options (diagnostics, opening book).

use std::cell::RefCell;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gomoku_core::recorder::{GameRecorder, PlayerInfo};
use gomoku_core::settings::Settings;
use gomoku_core::{Game, GameConfig, GameError, GameObserver, Player, Stone};

use crate::CliError;
use crate::display::{Style, render_board, render_result, sgr};
use crate::keyboard::KeyboardPlayer;
use crate::spec::{self, PlayerSpec, Resolved, py_repr};

/// Options of `gomoku play` after parsing.
#[derive(Debug, Clone)]
pub struct PlayOptions {
    pub black: String,
    pub white: String,
    pub board_size: Option<usize>,
    pub config: Option<PathBuf>,
    pub record: Option<bool>,
    pub record_dir: Option<PathBuf>,
    pub seed: Option<u64>,
}

fn io_failure(error: io::Error) -> CliError {
    CliError::from(error)
}

fn parse_player(
    text: &str,
    option: &'static str,
    settings: &Settings,
) -> Result<PlayerSpec, CliError> {
    let spec = spec::parse(text).map_err(|e| CliError::Usage {
        option,
        message: e.to_string(),
    })?;
    let available = spec::available_names(&settings.brains);
    if !available.contains(&spec.name) {
        return Err(CliError::Usage {
            option,
            message: format!(
                "Unknown provider {}. Available: {}",
                py_repr(&spec.name),
                available.join(", ")
            ),
        });
    }
    Ok(spec)
}

/// A brain that is not made for this game would play on without seeing a win.
fn check_game(
    resolved: Resolved,
    spec: &PlayerSpec,
    option: &'static str,
    config: GameConfig,
) -> Result<(), CliError> {
    match resolved {
        Resolved::Brain(brain) if !brain.plays(config) => {
            let (size, length) = (config.board_size(), config.win_length());
            let name = &spec.name;
            Err(CliError::Usage {
                option,
                message: format!(
                    "{option} {name}: does not play {length} in a row on a {size}x{size} board"
                ),
            })
        }
        _ => Ok(()),
    }
}

fn build_player(
    resolved: Resolved,
    seed: Option<u64>,
    input: &Rc<RefCell<dyn BufRead>>,
    style: Style,
    stops: &mut Vec<Rc<RefCell<Option<String>>>>,
) -> Box<dyn Player> {
    match resolved {
        Resolved::Keyboard => {
            let player = KeyboardPlayer::new(Rc::clone(input), io::stdout(), style);
            stops.push(player.stop_reason());
            Box::new(player)
        }
        Resolved::Brain(brain) => brain.build(seed),
    }
}

fn make_recorder(
    options: &PlayOptions,
    settings: &Settings,
    config: GameConfig,
    black: Resolved,
    white: Resolved,
) -> Result<Option<GameRecorder>, CliError> {
    if !options.record.unwrap_or(settings.recording.enabled) {
        return Ok(None);
    }
    let directory = options
        .record_dir
        .clone()
        .unwrap_or_else(|| settings.recording.directory.clone());
    let players = vec![
        PlayerInfo {
            stone: Stone::Black,
            provider: options.black.clone(),
            settings: black.settings_json(),
        },
        PlayerInfo {
            stone: Stone::White,
            provider: options.white.clone(),
            settings: white.settings_json(),
        },
    ];
    GameRecorder::new(config, players, Some(&directory))
        .map(Some)
        .map_err(CliError::from)
}

fn print_header(
    out: &mut dyn Write,
    options: &PlayOptions,
    size: usize,
    record_path: Option<&Path>,
    style: Style,
) -> io::Result<()> {
    let header = style.paint(&format!("Gomoku {size}x{size}"), sgr::BOLD);
    write!(
        out,
        "\n{header}\n  Black: {}\n  White: {}\n",
        options.black, options.white
    )?;
    if let Some(path) = record_path {
        writeln!(out, "  Recording to: {}", path.display())?;
    }
    writeln!(out)
}

/// Run one game; output goes to stdout, keyboard input comes from stdin.
///
/// # Errors
///
/// [`CliError::Usage`] for invalid options, [`CliError::Failure`] for a
/// config, recording or terminal error, or closed keyboard input.
pub fn run(options: &PlayOptions) -> Result<(), CliError> {
    let mut settings = match &options.config {
        Some(path) => Settings::from_file(path),
        None => Settings::load(),
    }
    .map_err(CliError::from)?;

    let black_spec = parse_player(&options.black, "--black", &settings)?;
    let white_spec = parse_player(&options.white, "--white", &settings)?;

    if let Some(size) = options.board_size {
        settings.game.board_size = size;
    }
    let config = settings
        .game
        .config()
        .map_err(|e| match options.board_size {
            Some(_) => CliError::Usage {
                option: "--board-size",
                message: e.to_string(),
            },
            None => CliError::from(e),
        })?;

    let resolve = |spec: &PlayerSpec, option: &'static str| {
        spec::resolve(spec, &settings.brains, settings.diagnostics.top_candidates).map_err(
            |reason| CliError::Usage {
                option,
                message: format!("{option} {}: {reason}", spec.name),
            },
        )
    };
    let black_resolved = resolve(&black_spec, "--black")?;
    let white_resolved = resolve(&white_spec, "--white")?;

    check_game(black_resolved, &black_spec, "--black", config)?;
    check_game(white_resolved, &white_spec, "--white", config)?;

    let style = Style::new(io::stdout().is_terminal());
    let input: Rc<RefCell<dyn BufRead>> = Rc::new(RefCell::new(io::stdin().lock()));
    let mut stops = Vec::new();
    let mut black = build_player(black_resolved, options.seed, &input, style, &mut stops);
    let white_seed = options.seed.map(|s| s.wrapping_add(1));
    let mut white = build_player(white_resolved, white_seed, &input, style, &mut stops);

    let mut recorder = make_recorder(options, &settings, config, black_resolved, white_resolved)?;
    let record_path = recorder.as_ref().and_then(|r| r.path().map(PathBuf::from));

    let mut out = io::stdout();
    print_header(
        &mut out,
        options,
        config.board_size(),
        record_path.as_deref(),
        style,
    )
    .map_err(io_failure)?;

    let observers: Vec<&mut dyn GameObserver> = match recorder.as_mut() {
        Some(r) => vec![r],
        None => Vec::new(),
    };
    let mut game = Game::new(config, black.as_mut(), white.as_mut(), observers);
    loop {
        let number = game.history().len() + 1;
        let title = format!("Move #{number} — {} to play", game.current_stone());
        writeln!(out, "\n{}", style.paint(&title, sgr::BOLD)).map_err(io_failure)?;
        let result = match game.play_turn() {
            Ok(result) => result,
            Err(GameError::InvalidMove { .. })
                if let Some(reason) = stops.iter().find_map(|s| s.borrow().clone()) =>
            {
                return Err(CliError::from(reason));
            }
            Err(error @ GameError::InvalidMove { .. }) => {
                // Python prints the error and ends the game normally.
                writeln!(out, "{} {error}", style.paint("Error:", sgr::RED)).map_err(io_failure)?;
                return Ok(());
            }
            Err(error) => return Err(CliError::from(error)),
        };
        let last_move = game.history().last().map(|&(_, mv)| mv);
        let winning = result.as_ref().and_then(|r| r.winning_moves.as_deref());
        render_board(&mut out, game.board(), last_move, winning, style).map_err(io_failure)?;
        if let Some(result) = result {
            render_result(&mut out, &result, game.history().len(), style).map_err(io_failure)?;
            if let Some(path) = &record_path {
                writeln!(
                    out,
                    "\n{} {}",
                    style.paint("Game recorded:", sgr::BOLD_CYAN),
                    path.display()
                )
                .map_err(io_failure)?;
            }
            return Ok(());
        }
    }
}

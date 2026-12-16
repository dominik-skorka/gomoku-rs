"""Export golden parity fixtures from the Python reference implementation.

Run from the root of gomoku-rs against a checkout of dominik-skorka/gomoku:

    uv run --project ../gomoku python tools/parity/export_fixtures.py

The script imports the Python ``gomoku`` package and writes JSON fixtures to
``tests/fixtures/parity/``.  Expected values always come from the Python
implementation; ``random.Random(seed)`` only chooses the moves of playouts.
Output is deterministic: rerunning at the reference commit reproduces the
committed files byte for byte.  See docs/PARITY.md.
"""

import argparse
import json
import random
import shutil
import subprocess
import sys
from collections.abc import Iterator
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

import gomoku
import gomoku.recorder
from gomoku.board import Board
from gomoku.game import Game
from gomoku.models import GameConfig, GameResult, Move, Stone
from gomoku.recorder import GameRecorder, PlayerInfo
from gomoku.rules import get_game_status

GENERATOR_VERSION = 1
DIRECTIONS = [(0, 1), (1, 0), (1, 1), (1, -1)]
DEFAULT_OUT = Path(__file__).resolve().parents[2] / "tests" / "fixtures" / "parity"


# ── helpers ─────────────────────────────────────────────────────────────────


def python_checkout() -> Path:
    """Root of the Python repository that provides the imported package."""
    # .../packages/gomoku/src/gomoku/__init__.py -> repository root
    return Path(gomoku.__file__).resolve().parents[4]


def head_commit(repo: Path) -> str:
    return subprocess.run(
        ["git", "-C", str(repo), "rev-parse", "HEAD"], check=True, capture_output=True, text=True
    ).stdout.strip()


def write_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def write_json_rows(path: Path, key: str, rows: list[Any]) -> None:
    """``{key: rows}`` with one compact row per line: small, diffable, byte-stable."""
    path.parent.mkdir(parents=True, exist_ok=True)
    body = ",\n".join("  " + json.dumps(row, sort_keys=True, separators=(",", ":")) for row in rows)
    path.write_text(f'{{"{key}": [\n{body}\n]}}\n', encoding="utf-8")


def status_json(result: GameResult | None) -> dict[str, Any] | None:
    if result is None:
        return None
    winning = None if result.winning_moves is None else [[m.row, m.col] for m in result.winning_moves]
    return {"winner": None if result.winner is None else int(result.winner), "winning_moves": winning}


def replay(size: int, win_length: int, moves: list[tuple[Stone, int, int]]) -> list[dict[str, Any] | None]:
    """Python's get_game_status after every move of *moves*."""
    board = Board(size=size)
    statuses = []
    for stone, row, col in moves:
        move = Move(row=row, col=col)
        if not board.is_valid_move(move):
            msg = f"generator bug: invalid move {move} on size {size}"
            raise ValueError(msg)
        board = board.place_stone(move, stone)
        statuses.append(status_json(get_game_status(board, move, win_length)))
    return statuses


def rules_case(name: str, size: int, win_length: int, moves: list[tuple[Stone, int, int]]) -> dict[str, Any]:
    return {
        "name": name,
        "board_size": size,
        "win_length": win_length,
        "moves": [[int(s), r, c] for s, r, c in moves],
        "status": replay(size, win_length, moves),
    }


def filler_cells(size: int, avoid: set[tuple[int, int]], count: int) -> list[tuple[int, int]]:
    """Cells far from *avoid*, in a fixed order, for the other side's stones."""
    cells = []
    for r in range(size):
        for c in range(size):
            if (r, c) in avoid:
                continue
            if all(max(abs(r - ar), abs(c - ac)) >= 2 for ar, ac in avoid):
                cells.append((r, c))
            if len(cells) == count:
                return cells
    msg = f"no room for {count} filler stones"
    raise ValueError(msg)


def line_case(name: str, size: int, win_length: int, line: list[tuple[int, int]], last_index: int) -> dict[str, Any]:
    """Black builds *line*, placing ``line[last_index]`` last; White fills far away."""
    order = [cell for i, cell in enumerate(line) if i != last_index] + [line[last_index]]
    fill = filler_cells(size, set(line), len(order) - 1)
    moves: list[tuple[Stone, int, int]] = []
    for i, (r, c) in enumerate(order):
        moves.append((Stone.BLACK, r, c))
        if i < len(fill):
            moves.append((Stone.WHITE, *fill[i]))
    return rules_case(name, size, win_length, moves)


# ── fixtures ────────────────────────────────────────────────────────────────


def edge_cases() -> Iterator[dict[str, Any]]:
    for size, win_length in [(15, 5), (5, 5), (25, 5), (9, 3), (19, 6)]:
        for d, (dr, dc) in enumerate(DIRECTIONS):
            starts = {
                "corner": (0, 0) if dc >= 0 else (0, size - 1),
                "centre": (size // 2 - (win_length // 2) * dr, size // 2 - (win_length // 2) * dc),
                "far": (
                    size - win_length if dr else size - 1,
                    size - win_length if dc > 0 else (win_length - 1 if dc < 0 else size - 1),
                ),
            }
            for where, (r0, c0) in starts.items():
                line = [(r0 + i * dr, c0 + i * dc) for i in range(win_length)]
                if not all(0 <= r < size and 0 <= c < size for r, c in line):
                    continue
                for last in sorted({0, win_length // 2, win_length - 1}):
                    yield line_case(
                        f"line s{size} w{win_length} dir{d} {where} last{last}", size, win_length, line, last
                    )
            # Overline: win_length + 1 in a row, the middle stone placed last.
            r0, c0 = (1, 1) if dc >= 0 else (1, size - 2)
            over = [(r0 + i * dr, c0 + i * dc) for i in range(win_length + 1)]
            if all(0 <= r < size and 0 <= c < size for r, c in over):
                yield line_case(f"overline s{size} w{win_length} dir{d}", size, win_length, over, win_length // 2)
            # One short of a win: no result.
            short = [(r0 + i * dr, c0 + i * dc) for i in range(win_length - 1)]
            yield line_case(f"short s{size} w{win_length} dir{d}", size, win_length, short, len(short) - 1)
    # Two directions completed by the same move: the first direction in order wins.
    centre = 7
    across = [(centre, centre + i) for i in range(-2, 3)]
    down = [(centre + i, centre) for i in range(-2, 3)]
    stones = [cell for cell in across + down if cell != (centre, centre)]
    fill = filler_cells(15, set(across + down), len(stones))
    moves: list[tuple[Stone, int, int]] = []
    for cell, f in zip(stones, fill, strict=True):
        moves += [(Stone.BLACK, *cell), (Stone.WHITE, *f)]
    moves.append((Stone.BLACK, centre, centre))
    yield rules_case("double line horizontal and vertical", 15, 5, moves)
    # White wins.
    line = [(3, 3 + i) for i in range(5)]
    fill = filler_cells(15, set(line), 6)
    moves = []
    for i in range(5):
        moves += [(Stone.BLACK, *fill[i]), (Stone.WHITE, *line[i])]
    yield rules_case("white wins", 15, 5, moves)


def random_playouts(seed: int, size: int, win_length: int, count: int) -> Iterator[dict[str, Any]]:
    rng = random.Random(seed)
    for game in range(count):
        cells = [(r, c) for r in range(size) for c in range(size)]
        rng.shuffle(cells)
        moves: list[tuple[Stone, int, int]] = []
        board = Board(size=size)
        stone = Stone.BLACK
        for r, c in cells:
            move = Move(row=r, col=c)
            board = board.place_stone(move, stone)
            moves.append((stone, r, c))
            if get_game_status(board, move, win_length) is not None:
                break
            stone = stone.opponent()
        yield rules_case(f"random seed{seed} s{size} w{win_length} #{game}", size, win_length, moves)


def draw_case() -> dict[str, Any]:
    """First seeded random full 5x5 game that ends in a draw."""
    for seed in range(10_000):
        case = next(random_playouts(seed, 5, 5, 1))
        if len(case["moves"]) == 25 and case["status"][-1] == {"winner": None, "winning_moves": None}:
            case["name"] = f"draw 5x5 seed{seed}"
            return case
    msg = "no draw found"
    raise RuntimeError(msg)


PLAYOUTS = [(1, 15, 5), (2, 5, 4), (3, 9, 3), (4, 19, 5), (5, 25, 6), (6, 7, 7)]
"""Random playouts: (seed, board_size, win_length), 20 games each."""


def rules_fixture() -> dict[str, Any]:
    cases = list(edge_cases())
    cases.append(draw_case())
    for seed, size, win_length in PLAYOUTS:
        cases.extend(random_playouts(seed, size, win_length, 20))
    return {"cases": cases}


def notation_fixture() -> dict[str, Any]:
    return {"cells": [[r, c, Move(row=r, col=c).position] for r in range(25) for c in range(25)]}


def config_fixture() -> dict[str, Any]:
    cases = []
    for size in range(28):
        for win_length in range(29):
            try:
                GameConfig(board_size=size, win_length=win_length)
                valid = True
            except ValueError:
                valid = False
            cases.append({"board_size": size, "win_length": win_length, "valid": valid})
    return {"cases": cases}


SETTINGS_CASES = [
    ("empty file", ""),
    ("game only", "[game]\nboard_size = 9\nwin_length = 4\n"),
    ("recording only", '[recording]\nenabled = true\ndirectory = "out/games"\n'),
    ("unknown key in game is ignored", "[game]\nboard_size = 9\ncolour = 1\n"),
    ("unknown key in recording is ignored", "[recording]\nkeep = 3\n"),
    ("unknown top-level section", "[foo]\nx = 1\n"),
    ("unknown top-level key", "top = 1\n"),
    (
        "other python sections",
        "[evaluation]\nuse_jit = false\n[bitboard]\nenabled = true\n[diagnostics]\nenabled = true\n",
    ),
    ("board_size below range", "[game]\nboard_size = 4\n"),
    ("board_size lower bound", "[game]\nboard_size = 5\n"),
    ("board_size upper bound", "[game]\nboard_size = 25\n"),
    ("board_size above range", "[game]\nboard_size = 26\n"),
    ("win_length below range", "[game]\nwin_length = 2\n"),
    ("win_length above board_size is accepted here", "[game]\nboard_size = 9\nwin_length = 12\n"),
    ("board_size as integer string", '[game]\nboard_size = "9"\n'),
    ("board_size as integral float", "[game]\nboard_size = 9.0\n"),
    ("board_size as fractional float", "[game]\nboard_size = 9.5\n"),
    ("board_size as text", '[game]\nboard_size = "nine"\n'),
    ("board_size as float string", '[game]\nboard_size = "9.0"\n'),
    ("board_size with underscore", '[game]\nboard_size = "1_0"\n'),
    ("board_size with padded string", '[game]\nboard_size = " 9 "\n'),
    ("board_size with exponent string", '[game]\nboard_size = "9e0"\n'),
    ("board_size with trailing dot", '[game]\nboard_size = "9."\n'),
    ("board_size with leading dot", '[game]\nboard_size = ".9e1"\n'),
    ("board_size with long fraction", '[game]\nboard_size = "9.0000000000000001"\n'),
    ("board_size with underscore and fraction", '[game]\nboard_size = "1_0.0"\n'),
    ("board_size with plus sign", '[game]\nboard_size = "+9"\n'),
    ("board_size with leading zero", '[game]\nboard_size = "0_9"\n'),
    ("enabled as float", "[recording]\nenabled = 1.0\n"),
    ("enabled as zero float", "[recording]\nenabled = 0.0\n"),
    ("enabled as word", '[recording]\nenabled = "yes"\n'),
    ("enabled as two", "[recording]\nenabled = 2\n"),
    ("board_size as boolean", "[game]\nboard_size = true\n"),
    ("enabled as integer", "[recording]\nenabled = 1\n"),
    ("directory as integer", "[recording]\ndirectory = 5\n"),
    ("game is not a table", "game = 5\n"),
]


def settings_fixture(tmp: Path) -> dict[str, Any]:
    """Python GomokuSettings on each TOML snippet: values, or the first failing field."""
    import os

    from gomoku.settings import GomokuSettings
    from pydantic import ValidationError

    for key in [k for k in os.environ if k.startswith("GOMOKU_")]:
        del os.environ[key]
    path = tmp / "gomoku.toml"
    os.environ["GOMOKU_CONFIG"] = str(path)
    cases = []
    try:
        for name, text in SETTINGS_CASES:
            path.write_text(text, encoding="utf-8")
            case: dict[str, Any] = {"name": name, "toml": text}
            try:
                s = GomokuSettings()
                case["result"] = {
                    "board_size": s.game.board_size,
                    "win_length": s.game.win_length,
                    "recording_enabled": s.recording.enabled,
                    "recording_directory": str(s.recording.directory),
                }
            except ValidationError as error:
                case["error_field"] = ".".join(str(part) for part in error.errors()[0]["loc"])
            cases.append(case)
    finally:
        del os.environ["GOMOKU_CONFIG"]
        path.unlink(missing_ok=True)
    return {"cases": cases}


# ── recordings ──────────────────────────────────────────────────────────────


class FixedClock:
    """Stand-in for ``datetime`` in gomoku.recorder: a clock that ticks per call."""

    def __init__(self, start: datetime, steps_ms: list[int]) -> None:
        self._now = start
        self._steps = iter(steps_ms)

    def now(self, tz: Any = None) -> datetime:
        current = self._now
        self._now += timedelta(milliseconds=next(self._steps, 250))
        return current


class ScriptedPlayer:
    def __init__(self, moves: list[tuple[int, int]]) -> None:
        self._moves = iter(moves)

    @property
    def name(self) -> str:
        return "scripted"

    def get_move(self, board: Board, stone: Stone) -> Move:
        r, c = next(self._moves)
        return Move(row=r, col=c)


def record_game(
    out: Path,
    start: datetime,
    steps_ms: list[int],
    config: GameConfig,
    moves: list[tuple[int, int]],
    *,
    finish: bool,
) -> None:
    real_datetime = gomoku.recorder.datetime
    gomoku.recorder.datetime = FixedClock(start, steps_ms)  # type: ignore[misc,assignment]
    try:
        players = [
            PlayerInfo(
                stone=Stone.BLACK,
                provider="alphabeta",
                settings={"depth": 4, "time_limit_s": 0.4, "evaluator": "pattern_open3", "move_generator": "radius"},
            ),
            PlayerInfo(stone=Stone.WHITE, provider="random", settings={}),
        ]
        recorder = GameRecorder(config, players, directory=out)
        if finish:
            black = ScriptedPlayer(moves[0::2])
            white = ScriptedPlayer(moves[1::2])
            Game(config, black, white, observers=[recorder]).play()
        else:
            stone = Stone.BLACK
            for r, c in moves:
                recorder.record_move(stone, Move(row=r, col=c))
                stone = stone.opponent()
    finally:
        gomoku.recorder.datetime = real_datetime  # type: ignore[misc]


def recordings_fixture(out: Path) -> None:
    rec = out / "recordings"
    if rec.exists():
        shutil.rmtree(rec)
    win = [(7, 7), (7, 8), (8, 7), (8, 8), (6, 7), (6, 8), (9, 7), (5, 5), (10, 7)]
    record_game(
        rec, datetime(2026, 4, 5, 14, 30, 12, 123456, tzinfo=UTC), [0, 1500, 20, 333], GameConfig(), win, finish=True
    )
    draw = [(r, c) for _, r, c in [tuple(m) for m in draw_case()["moves"]]]
    record_game(
        rec,
        datetime(2026, 4, 5, 15, 0, 0, tzinfo=UTC),
        [0, 1000, 7],
        GameConfig(board_size=5, win_length=5),
        draw,
        finish=True,
    )
    record_game(
        rec,
        datetime(2026, 4, 5, 16, 45, 1, 500000, tzinfo=UTC),
        [0, 42],
        GameConfig(board_size=9, win_length=4),
        [(4, 4), (0, 0), (4, 5)],
        finish=False,
    )


# ── main ────────────────────────────────────────────────────────────────────


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help="fixture directory (default: %(default)s)")
    parser.add_argument(
        "--update-reference",
        action="store_true",
        help="accept a Python checkout at a different commit than manifest.json (regeneration issues only)",
    )
    args = parser.parse_args()
    out: Path = args.out

    checkout = python_checkout()
    commit = head_commit(checkout)
    manifest_path = out / "manifest.json"
    if not args.update_reference:
        # The pin comes from the target directory, else from the committed fixtures.
        pin_source = manifest_path if manifest_path.exists() else DEFAULT_OUT / "manifest.json"
        pinned = json.loads(pin_source.read_text(encoding="utf-8"))["reference_commit"]
        if pinned != commit:
            print(f"Python checkout is at {commit}, fixtures are pinned to {pinned}.", file=sys.stderr)
            print("Check out the pinned commit, or pass --update-reference in a regeneration issue.", file=sys.stderr)
            return 1
        dirty = subprocess.run(
            ["git", "-C", str(checkout), "status", "--porcelain"], check=True, capture_output=True, text=True
        ).stdout
        if dirty.strip():
            print(f"Python checkout {checkout} has uncommitted changes:\n{dirty}", file=sys.stderr)
            return 1

    write_json_rows(out / "rules.json", "cases", rules_fixture()["cases"])
    write_json_rows(out / "notation.json", "cells", notation_fixture()["cells"])
    write_json_rows(out / "config.json", "cases", config_fixture()["cases"])
    recordings_fixture(out)
    settings_dir = out / "settings"
    settings_dir.mkdir(parents=True, exist_ok=True)
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        write_json_rows(out / "settings.json", "cases", settings_fixture(Path(tmp))["cases"])
    shutil.copyfile(python_checkout() / "gomoku.toml", settings_dir / "gomoku.toml")
    write_json(
        manifest_path,
        {
            "generator_version": GENERATOR_VERSION,
            "playouts": [
                {"seed": seed, "board_size": size, "win_length": w, "games": 20} for seed, size, w in PLAYOUTS
            ],
            "reference_commit": commit,
            "reference_repository": "https://github.com/dominik-skorka/gomoku",
        },
    )
    print(f"Fixtures written to {out} from {commit}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

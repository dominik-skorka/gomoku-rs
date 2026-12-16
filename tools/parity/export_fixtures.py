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
from gomoku.rules import check_winner, get_game_status

GENERATOR_VERSION = 2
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


# ── brains (#4) ─────────────────────────────────────────────────────────────

BRAIN_WALKS = [(11, 5, 2), (12, 7, 3), (13, 9, 4), (14, 15, 6), (15, 19, 3), (16, 25, 2)]
"""Seeded local walks: (seed, board_size, walks).  Each walk places stones on
radius-2 candidates (like the random brain) and is sampled at several move counts."""

WALK_SAMPLES = [1, 2, 3, 5, 8, 12, 17, 23, 30]
DENSE_PLAYOUTS = [(1, 15, 5), (3, 9, 3), (6, 7, 7), (5, 25, 6)]
"""Rules playouts reused as dense, unstructured positions (first 3 games, 60 % of the moves)."""


def board_of(size: int, moves: list[list[int]]) -> Board:
    board = Board(size=size)
    for stone, row, col in moves:
        board = board.place_stone(Move(row=row, col=col), Stone(stone))
    return board


def to_move(moves: list[list[int]]) -> Stone:
    return Stone.BLACK if len(moves) % 2 == 0 else Stone.WHITE


def brain_positions() -> list[dict[str, Any]]:
    """Positions for the candidate, evaluation and brain fixtures, in a fixed order."""
    from gomoku_brain.candidates import get_candidate_moves

    positions: list[dict[str, Any]] = []
    for size in (5, 9, 15, 19, 25):
        positions.append({"id": f"empty s{size}", "board_size": size, "moves": []})
    for seed, size, walks in BRAIN_WALKS:
        rng = random.Random(seed)
        for walk in range(walks):
            board = Board(size=size)
            stone = Stone.BLACK
            moves: list[list[int]] = []
            while len(moves) < max(WALK_SAMPLES) and not board.is_full():
                move = rng.choice(get_candidate_moves(board))
                board = board.place_stone(move, stone)
                if check_winner(board, move) is not None:
                    break
                moves.append([int(stone), move.row, move.col])
                if len(moves) in WALK_SAMPLES:
                    positions.append(
                        {
                            "id": f"walk seed{seed} s{size} #{walk} n{len(moves)}",
                            "board_size": size,
                            "moves": list(moves),
                        }
                    )
                stone = stone.opponent()
    for seed, size, win_length in DENSE_PLAYOUTS:
        for case in list(random_playouts(seed, size, win_length, 3)):
            moves = case["moves"][: len(case["moves"]) * 3 // 5]
            positions.append({"id": f"dense {case['name']}", "board_size": size, "moves": moves})
    # Nearly full 5x5 boards: with 1 empty cell at depth 2 and 2 at depth 3
    # the searches run out of candidates below the root.
    full = draw_case()["moves"]
    for left in (1, 2, 3, 4):
        positions.append({"id": f"nearly full 5x5 left{left}", "board_size": 5, "moves": full[: 25 - left]})
    positions.extend(overline_positions())
    positions.extend(endgame_positions())
    return positions


OVERLINES = [
    # (name, board_size, black run cells, white cells blocking the run)
    ("open 6", 15, [(7, c) for c in range(4, 10)], []),
    ("blocked 7", 15, [(7, c) for c in range(3, 10)], [(7, 10)]),
    ("edge 8", 15, [(r, 0) for r in range(8)], []),
    ("diagonal 6", 15, [(i, i) for i in range(4, 10)], [(10, 10)]),
    ("anti-diagonal 9", 19, [(i, 17 - i) for i in range(9)], [(9, 8)]),
    ("12 of 25", 25, [(12, c) for c in range(6, 18)], [(12, 5)]),
]
"""Runs longer than five: the evaluation scores more than 5 neighbours as 0."""


def overline_positions() -> list[dict[str, Any]]:
    """Black overlines built with White stones on the bottom two rows (which form long runs too)."""
    positions = []
    for name, size, run, blockers in OVERLINES:
        far = [(size - 1, c) for c in range(size)] + [(size - 2, c) for c in range(size)]
        white = blockers + [cell for cell in far if cell not in run and cell not in blockers]
        moves: list[list[int]] = []
        for i, (r, c) in enumerate(run):
            moves.append([int(Stone.BLACK), r, c])
            if i < len(run) - 1:
                moves.append([int(Stone.WHITE), *white[i]])
        # One more White stone gives Black the move again, or the blocker if not placed yet.
        moves.append([int(Stone.WHITE), *white[len(run) - 1]])
        for blocker in blockers:
            if [int(Stone.WHITE), *blocker] not in moves:
                msg = f"generator bug: blocker {blocker} of {name} not placed"
                raise AssertionError(msg)
        positions.append({"id": f"overline {name}", "board_size": size, "moves": moves})
    return positions


ENDGAME_DEPTH = 4
ENDGAME_PROBE = 10**9
"""Full-board value of the probe search; far beyond every real score."""


def _probe_minimax(board: Board, depth: int, current: Stone, root: Stone, full: float) -> tuple[float, Move | None]:
    """Python's minimax with the full-board value *full* instead of 0.

    Used only to select positions: expected moves come from the real brains.
    """
    from gomoku.strategies import get_evaluator
    from gomoku_brain.candidates import get_candidate_moves

    candidates = get_candidate_moves(board) if not board.is_full() else []
    if not candidates:
        return full, None
    maximizing = current is root
    best = float("-inf") if maximizing else float("inf")
    best_move = None
    for move in candidates:
        child = board.place_stone(move, current)
        result = check_winner(child, move)
        if result is not None:
            return (100_000.0 + depth if result.winner is root else -(100_000.0 + depth)), move
        if depth <= 1:
            score = get_evaluator("pattern")(child, root)
        else:
            score, _ = _probe_minimax(child, depth - 1, current.opponent(), root, full)
        if (maximizing and score > best) or (not maximizing and score < best):
            best, best_move = score, move
    return best, best_move


def endgame_positions(per_direction: int = 3) -> list[dict[str, Any]]:
    """Seeded 5x5 boards with 3 empty cells, searched at depth 4, whose move
    depends on the value of a full board below the root (0 in Python).

    For each direction, a probe search that scores a full board as a huge
    loss (or win) for the root side must choose another move than Python's
    minimax, so a Rust search scoring full boards too low or too high fails.
    """
    from gomoku_brain import get_brain

    brain = get_brain("minimax", depth=ENDGAME_DEPTH)
    found: dict[float, list[dict[str, Any]]] = {-ENDGAME_PROBE: [], ENDGAME_PROBE: []}
    for seed in range(1_000, 11_000):
        rng = random.Random(seed)
        cells = [(r, c) for r in range(5) for c in range(5)]
        rng.shuffle(cells)
        board = Board(size=5)
        stone = Stone.BLACK
        moves: list[list[int]] = []
        for r, c in cells[:22]:
            move = Move(row=r, col=c)
            board = board.place_stone(move, stone)
            moves.append([int(stone), r, c])
            if check_winner(board, move) is not None:
                break
            stone = stone.opponent()
        else:
            chosen = brain.get_move(board, stone)
            for full, bucket in found.items():
                _, probe = _probe_minimax(board, ENDGAME_DEPTH, stone, stone, full)
                if len(bucket) < per_direction and probe != chosen:
                    direction = "low" if full < 0 else "high"
                    bucket.append({"id": f"endgame 5x5 seed{seed} {direction}", "board_size": 5, "moves": moves})
                    break
            if all(len(bucket) == per_direction for bucket in found.values()):
                return found[-ENDGAME_PROBE] + found[ENDGAME_PROBE]
    msg = "generator bug: not enough endgame positions"
    raise RuntimeError(msg)


def candidates_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    from gomoku_brain.candidates import _get_candidates_python, get_candidate_moves

    rows = []
    for pos in positions:
        board = board_of(pos["board_size"], pos["moves"])
        cands = [[m.row, m.col] for m in get_candidate_moves(board)]
        if pos["moves"] and cands != [[m.row, m.col] for m in _get_candidates_python(board, 2)]:
            msg = f"generator check: JIT and Python candidates differ on {pos['id']}"
            raise AssertionError(msg)
        rows.append({"id": pos["id"], "candidates": cands})
    return rows


def evaluate_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    import gomoku_brain.evaluate as ev
    from gomoku.strategies import get_evaluator

    rows = []
    for pos in positions:
        board = board_of(pos["board_size"], pos["moves"])
        scores: dict[str, list[int]] = {}
        for name, open_three in (("pattern", 1_500), ("pattern_open3", 3_000)):
            evaluate = get_evaluator(name)
            pair = []
            for stone in (Stone.BLACK, Stone.WHITE):
                value = evaluate(board, stone)
                saved = ev._OPEN_THREE_BONUS
                ev._OPEN_THREE_BONUS = open_three
                try:
                    python = max(-ev._EVAL_CLAMP, min(ev._EVAL_CLAMP, ev._evaluate_board_python(board, stone)))
                finally:
                    ev._OPEN_THREE_BONUS = saved
                if value != python or value != int(value):
                    msg = f"generator check: {name} JIT {value} != Python {python} on {pos['id']}"
                    raise AssertionError(msg)
                pair.append(int(value))
            scores[name] = pair
        rows.append({"id": pos["id"], "scores": scores})
    return rows


def choose(brain_name: str, depth: int, evaluator: str, board: Board, stone: Stone) -> list[int]:
    from gomoku_brain import get_brain

    move = get_brain(brain_name, depth=depth, evaluator=evaluator).get_move(board, stone)
    return [move.row, move.col]


DEPTH3_IDS = [
    "walk seed12 s7 #0 n5",
    "walk seed13 s9 #0 n8",
    "walk seed14 s15 #0 n3",
    "walk seed14 s15 #1 n5",
    "nearly full 5x5 left4",
    "nearly full 5x5 left3",
    "nearly full 5x5 left2",
]
"""Depth 3 costs about 20 s a position in Python, so only these few."""


def brains_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    rows = []
    for pos in positions:
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        stone = to_move(pos["moves"])
        plans = [(d, "pattern") for d in (1, 2)]
        if len(pos["moves"]) % 3 == 0 or pos["id"].startswith("overline"):
            plans += [(d, "pattern_open3") for d in (1, 2)]
        if pos["id"] in DEPTH3_IDS:
            plans.append((3, "pattern"))
        if pos["id"].startswith("endgame"):
            plans.append((ENDGAME_DEPTH, "pattern"))
        for depth, evaluator in plans:
            for brain_name in ("minimax", "negamax"):
                rows.append(
                    {
                        "id": pos["id"],
                        "brain": brain_name,
                        "depth": depth,
                        "evaluator": evaluator,
                        "move": choose(brain_name, depth, evaluator, board, stone),
                    }
                )
    missing = set(DEPTH3_IDS) - {r["id"] for r in rows if r["depth"] == 3}
    if missing:
        msg = f"generator bug: depth-3 positions not found: {sorted(missing)}"
        raise AssertionError(msg)
    return rows


BRAIN_SETTINGS_CASES: list[dict[str, Any]] = [
    *({"depth": v} for v in [1, 10, 0, 11, -1, True, False, "2", " 3 ", "+4", "1_0", "5.0", 5.0, 5.5, "x", "", [3]]),
    *({"evaluator": v} for v in ["pattern", "pattern_open3", "patern", "", 1, True]),
    *({"move_generator": v} for v in ["radius", "all", 2]),
    {"depth": 2, "evaluator": "pattern_open3", "move_generator": "radius"},
    {"deph": 3},
]
"""Brain settings as a ``[brains.<alias>]`` table would hold them (without ``type``)."""


def brain_settings_fixture() -> list[dict[str, Any]]:
    """Python's verdict on each settings case, for every phase 1 brain type."""
    from gomoku_brain import BRAINS
    from pydantic import ValidationError

    rows = []
    for brain_name in ("minimax", "negamax", "random"):
        model = BRAINS[brain_name].settings_cls
        for settings in [*BRAIN_SETTINGS_CASES, {}]:
            try:
                result: Any = model(**settings).model_dump()
            except ValidationError:
                result = None
            rows.append({"brain": brain_name, "settings": settings, "valid": result})
    return rows


BRAIN_GAMES = [
    (9, "minimax", "negamax"),
    (9, "negamax", "minimax"),
    (15, "minimax", "negamax"),
    (15, "negamax", "minimax"),
]


def brain_games_fixture() -> list[dict[str, Any]]:
    """Whole games at depth 2 through the Python Game loop (win length 5)."""
    from gomoku_brain import get_brain

    rows = []
    for size, black_name, white_name in BRAIN_GAMES:
        black = get_brain(black_name, depth=2)
        white = get_brain(white_name, depth=2)
        game = Game(GameConfig(board_size=size, win_length=5), black, white)
        result = game.play()
        rows.append(
            {
                "board_size": size,
                "black": black_name,
                "white": white_name,
                "depth": 2,
                "moves": [[m.row, m.col] for _, m in game.move_history],
                "result": status_json(result),
            }
        )
    return rows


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
    positions = brain_positions()
    write_json_rows(out / "positions.json", "positions", positions)
    write_json_rows(out / "candidates.json", "positions", candidates_fixture(positions))
    write_json_rows(out / "evaluate.json", "positions", evaluate_fixture(positions))
    write_json_rows(out / "brain_settings.json", "cases", brain_settings_fixture())
    write_json_rows(out / "brains.json", "cases", brains_fixture(positions))
    write_json_rows(out / "brain_games.json", "games", brain_games_fixture())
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

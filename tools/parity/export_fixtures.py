"""Export golden parity fixtures from the Python reference implementation.

Run from the root of gomoku-rs against a checkout of dominik-skorka/gomoku:

    uv run --project ../gomoku python tools/parity/export_fixtures.py

The script imports the Python ``gomoku`` package and writes JSON fixtures to
``tests/fixtures/parity/``.  Expected values always come from the Python
implementation; ``random.Random(seed)`` only chooses the moves of playouts.
Output is deterministic: rerunning at the reference commit reproduces the
committed files byte for byte.  ``review.json`` and ``search_timeout.json`` come
from commits of their own and are written only with ``--only-review`` and
``--only-search-timeout``.  See docs/PARITY.md.
"""

import argparse
import contextlib
import json
import os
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

GENERATOR_VERSION = 22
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


def write_json_rows(path: Path, key: str, rows: list[Any], extra: dict[str, Any] | None = None) -> None:
    """``{key: rows}`` with one compact row per line: small, diffable, byte-stable.

    ``extra`` adds more top-level keys after the rows, one compact value per line.
    """
    path.parent.mkdir(parents=True, exist_ok=True)
    body = ",\n".join("  " + json.dumps(row, sort_keys=True, separators=(",", ":")) for row in rows)
    tail = "".join(
        f',\n"{name}": ' + json.dumps(value, sort_keys=True, separators=(",", ":"))
        for name, value in (extra or {}).items()
    )
    path.write_text(f'{{"{key}": [\n{body}\n]{tail}}}\n', encoding="utf-8")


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


# ── alpha-beta ordering helpers (#16) ──────────────────────────────────────


def f64_bits(value: float) -> int:
    """IEEE 754 bits of *value*, so priors compare bit for bit after JSON."""
    import struct

    return struct.unpack("<Q", struct.pack("<d", value))[0]


def ordering_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Alpha-beta ordering helpers on every position that is not full, JIT on.

    The candidates are the radius-2 candidates followed by up to two occupied
    cells (the last two moves), which the kernels treat differently.  Each
    helper runs for the side to move and for the opponent.
    """
    from gomoku_brain.alphabeta import AlphaBetaBrain
    from gomoku_brain.alphabeta_ordering import (
        _check_win,
        _count_open_threes_at,
        _is_four_threat_move,
        _is_three_threat_move,
        _makes_four_threat_move,
        _own_four_moves,
        _split_threats,
    )
    from gomoku_brain.candidates import get_candidate_moves
    from gomoku_brain.evaluate import _should_use_jit
    from gomoku_brain.priors import compute_priors
    from gomoku_brain.search_state import SearchState

    if not _should_use_jit():
        msg = "generator check: the ordering fixture needs Python's JIT kernels"
        raise AssertionError(msg)

    def cells(moves: list[Move]) -> list[list[int]]:
        return [[m.row, m.col] for m in moves]

    rows = []
    for pos in positions:
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        side = to_move(pos["moves"])
        state = SearchState.from_board(board, side)
        empty = get_candidate_moves(board)
        occupied = [Move(row=r, col=c) for _, r, c in pos["moves"][-2:]]
        cands = empty + occupied
        sides = {}
        for stone in (side, side.opponent()):
            wins = []
            for m in empty:
                state.make(m.row, m.col, stone)
                if _check_win(state, m):
                    wins.append([m.row, m.col])
                state.unmake()
            threats, rest = _split_threats(state, cands, stone)
            fork_threats, fork_rest = _split_threats(state, cands, stone, include_forks=True)
            for found, others in ((threats, rest), (fork_threats, fork_rest)):
                if others != [m for m in cands if m not in found] or found != [m for m in cands if m in found]:
                    msg = f"generator check: _split_threats reordered moves on {pos['id']}"
                    raise AssertionError(msg)
            urgent = AlphaBetaBrain._find_urgent_move(state, cands, stone)
            priors = compute_priors(state, [(m.row, m.col) for m in cands], int(stone), int(stone.opponent()))
            sides[str(int(stone))] = {
                "wins": wins,
                "open_threes": [_count_open_threes_at(state, m.row, m.col, stone) for m in cands],
                "threats": cells(threats),
                "threats_forks": cells(fork_threats),
                "four_threat": cells([m for m in cands if _is_four_threat_move(state, m, stone)]),
                "makes_four": cells([m for m in cands if _makes_four_threat_move(state, m, stone)]),
                "three_threat": cells([m for m in cands if _is_three_threat_move(state, m, stone)]),
                "own_fours": sorted([r, c] for r, c in _own_four_moves(state, cands, stone)),
                "urgent": None if urgent is None else [urgent.row, urgent.col],
                "priors_bits": [f64_bits(p) for p in priors],
            }
            if state.ply != 0:
                msg = f"generator bug: state not restored on {pos['id']}"
                raise AssertionError(msg)
        rows.append({"id": pos["id"], "candidates": cells(cands), "sides": sides})
    return rows


SYMMETRIC_POSITIONS: list[tuple[str, int, list[list[int]]]] = [
    # (id, board_size, moves as [stone, row, col])
    ("empty s5", 5, []),
    ("empty s6", 6, []),
    ("centre s9", 9, [[1, 4, 4]]),
    ("centre s15", 15, [[1, 7, 7]]),
    ("corner s15", 15, [[1, 0, 0]]),
    ("edge s15", 15, [[1, 0, 7]]),
    ("diagonal pair s15", 15, [[1, 7, 7], [2, 6, 6]]),
    ("orthogonal pair s15", 15, [[1, 7, 7], [2, 6, 7]]),
    ("mirrored blacks s15", 15, [[1, 7, 6], [1, 7, 8]]),
    ("mixed mirror s15", 15, [[1, 7, 6], [2, 7, 8]]),
    ("cross s15", 15, [[1, 7, 7], [2, 6, 7], [2, 8, 7], [2, 7, 6], [2, 7, 8]]),
    ("diagonal cross s15", 15, [[1, 7, 7], [2, 6, 6], [2, 8, 8], [2, 6, 8], [2, 8, 6]]),
    ("checker centre s6", 6, [[1, 2, 2], [2, 2, 3], [1, 3, 3], [2, 3, 2]]),
    ("square centre s6", 6, [[1, 2, 2], [1, 2, 3], [1, 3, 3], [1, 3, 2]]),
    ("transpose only s9", 9, [[1, 1, 1], [2, 2, 5], [2, 5, 2]]),
    ("anti-diagonal s9", 9, [[1, 0, 8], [2, 8, 0]]),
    (
        "rotation only s9",
        9,
        [[1, 4, 4], [2, 3, 5], [2, 5, 5], [2, 5, 3], [2, 3, 3], [1, 2, 4], [1, 4, 6], [1, 6, 4], [1, 4, 2]],
    ),
    ("pinwheel s9", 9, [[1, 3, 4], [1, 4, 5], [1, 5, 4], [1, 4, 3], [2, 2, 5], [2, 5, 6], [2, 6, 3], [2, 3, 2]]),
    ("centre s25", 25, [[1, 12, 12]]),
    ("asymmetric s15", 15, [[1, 7, 7], [2, 6, 8], [1, 5, 5]]),
]
"""Positions with symmetries, for ``deduplicate_by_symmetry``."""


def symmetry_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Symmetry group and ``deduplicate_by_symmetry`` of the radius-2 and the
    row-major empty-cell candidates, on crafted positions and every
    position with at most 8 stones."""
    from gomoku_brain.candidates import get_candidate_moves
    from gomoku_brain.opening import _board_symmetry_group, deduplicate_by_symmetry

    cases = [{"id": i, "board_size": s, "moves": m} for i, s, m in SYMMETRIC_POSITIONS]
    cases += [
        {"id": p["id"], "board_size": p["board_size"], "moves": p["moves"]} for p in positions if len(p["moves"]) <= 8
    ]
    rows = []
    for case in cases:
        board = board_of(case["board_size"], case["moves"])
        radius = get_candidate_moves(board)
        every = board.get_valid_moves()
        rows.append(
            {
                "id": case["id"],
                "board_size": case["board_size"],
                "moves": case["moves"],
                "group": _board_symmetry_group(board),
                "radius": [[m.row, m.col] for m in deduplicate_by_symmetry(board, radius)],
                "all": [[m.row, m.col] for m in deduplicate_by_symmetry(board, every)],
            }
        )
    return rows


def opening_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``lookup_opening_book`` on the book positions under all 8 symmetries,
    near misses, and every position with at most 4 stones."""
    from gomoku_brain.opening import _transform, lookup_opening_book

    book = [[[1, 7, 7]], [[1, 7, 7], [2, 6, 6]], [[1, 7, 7], [2, 6, 7]]]
    cases: list[dict[str, Any]] = []
    for index, stones in enumerate(book):
        for t in range(8):
            moves = [[s, *_transform(r, c, 15, t)] for s, r, c in stones]
            cases.append({"id": f"book {index} t{t}", "board_size": 15, "moves": moves})
    near = [
        ("white centre", 15, [[2, 7, 7]]),
        ("centre s13", 13, [[1, 6, 6]]),
        ("centre s19", 19, [[1, 9, 9]]),
        ("off centre", 15, [[1, 6, 6]]),
        ("book 1 plus stone", 15, [[1, 7, 7], [2, 6, 6], [1, 0, 0]]),
        ("book 1 colours swapped", 15, [[2, 7, 7], [1, 6, 6]]),
        ("book 2 far", 15, [[1, 7, 7], [2, 5, 7]]),
        ("book answer occupied", 15, [[1, 7, 7], [2, 6, 6], [2, 8, 8]]),
        ("five stones", 15, [[1, 7, 7], [2, 6, 6], [1, 0, 0], [2, 0, 14], [1, 14, 0]]),
        ("empty s15", 15, []),
    ]
    cases += [{"id": i, "board_size": s, "moves": m} for i, s, m in near]
    cases += [
        {"id": p["id"], "board_size": p["board_size"], "moves": p["moves"]} for p in positions if len(p["moves"]) <= 4
    ]
    rows = []
    for case in cases:
        board = board_of(case["board_size"], case["moves"])
        answers = {}
        for stone in (Stone.BLACK, Stone.WHITE):
            move = lookup_opening_book(board, stone)
            answers[str(int(stone))] = None if move is None else [move.row, move.col]
        if answers["1"] != answers["2"]:
            msg = f"generator check: the book answer depends on the side to move on {case['id']}"
            raise AssertionError(msg)
        rows.append({"id": case["id"], "board_size": case["board_size"], "moves": case["moves"], "move": answers["1"]})
    return rows


# ── alpha-beta quiescence (#17) ────────────────────────────────────────────


def quiescence_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``quiesce`` (JIT on, ``qs_vcf_depth = 0``) on every position that is not full.

    For both sides to move: ``_find_winning_move``, the stand-pat score, and
    one call per ``qs_depth`` 0-4 and window, each with a fresh context.
    Windows are open, around the stand-pat score, null windows and windows
    near the win score; positions where the side to move must block also get
    ``forced_left`` 0-2.  ``None`` stands for an infinite bound.  Scores are
    the parity values; node counts are kept for diagnosing a mismatch.
    """
    from gomoku.strategies import get_evaluator
    from gomoku_brain.alphabeta_quiescence import _MAX_QS_FORCED_PLIES, _WIN, QuiesceCtx, quiesce
    from gomoku_brain.evaluate import _should_use_jit
    from gomoku_brain.search_state import SearchState
    from gomoku_brain.threat_detect import _find_winning_move

    if not _should_use_jit():
        msg = "generator check: the quiescence fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    inf = float("inf")

    def bound(value: float) -> int | None:
        return None if value in (inf, -inf) else int(value)

    def integral(value: float, where: str) -> int:
        if value != int(value):
            msg = f"generator check: non-integral quiescence score {value} on {where}"
            raise AssertionError(msg)
        return int(value)

    rows = []
    for index, pos in enumerate(positions):
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        name = "pattern_open3" if index % 3 == 2 else "pattern"
        evaluate = get_evaluator(name)
        side = to_move(pos["moves"])
        sides = {}
        for stone in (side, side.opponent()):
            state = SearchState.from_board(board, stone)
            snapshot = (state.grid.copy(), state.zobrist, state.ply)
            stand = integral(evaluate(state, stone), pos["id"])
            win = _find_winning_move(state, stone)
            must_block = _find_winning_move(state, stone.opponent()) is not None
            windows = [
                (-inf, inf),
                (stand - 1, stand + 1),
                (stand - 1, stand),
                (stand, stand + 1),
                (-_WIN, _WIN),
                (_WIN - 1, inf),
                (-inf, -_WIN + 1),
            ]
            runs = [(depth, _MAX_QS_FORCED_PLIES, a, b) for depth in range(5) for a, b in windows]
            if must_block:
                runs += [(4, forced, -inf, inf) for forced in (0, 1, 2)]
            cases = []
            for depth, forced, alpha, beta in runs:
                ctx = QuiesceCtx(qs_vcf_depth=0, eval_cache={}, evaluate=evaluate)
                score = quiesce(state, alpha, beta, stone, ctx, depth, forced)
                if (state.grid != snapshot[0]).any() or (state.zobrist, state.ply) != snapshot[1:]:
                    msg = f"generator bug: state not restored on {pos['id']}"
                    raise AssertionError(msg)
                where = f"{pos['id']} side {int(stone)} depth {depth}"
                cases.append([depth, forced, bound(alpha), bound(beta), integral(score, where), ctx.nodes])
            sides[str(int(stone))] = {
                "stand_pat": stand,
                "winning_move": None if win is None else [win.row, win.col],
                "cases": cases,
            }
        rows.append({"id": pos["id"], "evaluator": name, "sides": sides})
    return rows


ALPHABETA_OPTIONS: list[dict[str, Any]] = [
    {"threat_ordering": False},
    {"threat_extensions": 2},
    {"null_move_pruning": True},
    {"null_move_pruning": True, "null_move_reduction": 1},
    {"null_move_pruning": True, "null_move_reduction": 4},
    {"lmr": True},
    {"lmr": True, "lmr_threshold": 2, "lmr_min_depth": 2, "early_game_lmr_threshold": 1},
    {"eval_ordering_depth": 1},
    {"eval_ordering_depth": 5},
    {"max_candidates": 5, "early_game_max_candidates": 5},
    {"futility_margin": 200, "early_game_futility_margin": 200},
    {"early_game_radius": 2},
    {"early_game_threshold": 2},
    {"early_game_threshold": 15},
    {"evaluator": "pattern_open3"},
]
"""One option at a time (with what it needs) at depth 4; the other settings are Python's defaults."""

ALPHABETA_ALL_ON: dict[str, Any] = {
    "threat_extensions": 2,
    "null_move_pruning": True,
    "null_move_reduction": 1,
    "lmr": True,
    "lmr_threshold": 2,
    "lmr_min_depth": 2,
    "early_game_lmr_threshold": 1,
    "max_candidates": 8,
    "early_game_max_candidates": 6,
    "futility_margin": 300,
    "early_game_futility_margin": 300,
    "eval_ordering_depth": 2,
}
"""Every search option on together, at depth 5 on the deep subset."""


def alphabeta_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``alphabeta`` moves (JIT on, time limit and VCF off) for a settings matrix.

    Every position that is not full gets the defaults at depths 1-4 and each
    of ``ALPHABETA_OPTIONS`` at depth 4; the depth-3 subset and the endgames
    also get depths 5 and 6 and ``ALPHABETA_ALL_ON`` at depth 5.  Each row
    holds the settings that differ from the defaults and the chosen move.
    """
    from gomoku_brain import get_brain
    from gomoku_brain.evaluate import _should_use_jit

    if not _should_use_jit():
        msg = "generator check: the alphabeta fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    rows = []
    for pos in positions:
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        stone = to_move(pos["moves"])
        plans: list[dict[str, Any]] = [{"depth": d} for d in (1, 2, 3, 4)]
        plans += [{"depth": 4, **option} for option in ALPHABETA_OPTIONS]
        if pos["id"] in DEPTH3_IDS or pos["id"].startswith("endgame"):
            plans += [{"depth": 5}, {"depth": 6}, {"depth": 5, **ALPHABETA_ALL_ON}]
        for settings in plans:
            move = get_brain("alphabeta", **settings).get_move(board, stone)
            rows.append({"id": pos["id"], "settings": settings, "move": [move.row, move.col]})
    return rows


# ── alphabeta registry and games (#19) ─────────────────────────────────────

ALPHABETA_SETTINGS_CASES: list[dict[str, Any]] = [
    {},
    # Integer fields at their bounds and just outside.
    *(
        {field: value}
        for field, low, high in [
            ("depth", 1, 10),
            ("top_candidates", 1, 50),
            ("vcf_depth", 0, 40),
            ("qs_vcf_depth", 0, 40),
            ("threat_extensions", 0, 8),
            ("null_move_reduction", 1, 4),
            ("lmr_threshold", 2, 10),
            ("lmr_min_depth", 2, 10),
            ("early_game_radius", 1, 2),
            ("early_game_threshold", 2, 15),
            ("early_game_max_candidates", 5, 20),
            ("early_game_lmr_threshold", 1, 10),
            ("early_game_futility_margin", 200, 1500),
            ("max_candidates", 5, 60),
            ("futility_margin", 200, 5000),
            ("eval_ordering_depth", 1, 11),
            ("selective_pns_nodes", 0, 1_000_000),
            ("vcf_breaker_pns_nodes", 0, 1_000_000),
            ("probe_threads", 1, 64),
        ]
        for value in (low - 1, low, high, high + 1)
    ),
    # Float fields.
    *({"time_limit_s": v} for v in [0, 0.0, -0.1, 0.5, 600, 600.5, "0", " 0.0 ", "nan", "inf", True, False]),
    *({"vcf_breaker_time_s": v} for v in [0.1, 0.09, 60, 60.5, "2.5", "1_0.5", 1, True, "x", ""]),
    # Lax integers and booleans.
    *({"depth": v} for v in ["3", " 3 ", "+3", "3.0", 3.0, 3.5, True, "1_0", "x", [3]]),
    *({"lmr": v} for v in [True, 1, 0, "yes", "off", "TRUE", 1.0, 0.5, 2, " yes ", "x"]),
    *({"threat_ordering": v} for v in [False, "f", "n"]),
    *({"null_move_pruning": v} for v in [True, "on"]),
    # Strings.
    *({"defence_policy": v} for v in ["baseline", "adaptive", "constrained", "fixed", "Baseline", "", 1]),
    *({"opening_book": v} for v in ["", "book.json", 1]),
    *({"evaluator": v} for v in ["pattern", "pattern_open3", "patern", 1]),
    *({"move_generator": v} for v in ["radius", "all"]),
    # Unknown keys and combinations.
    {"deph": 3},
    {"depth": 2, "lmr": True, "null_move_pruning": True, "threat_extensions": 2, "evaluator": "pattern_open3"},
    {"vcf_depth": 20, "time_limit_s": 120.0},
    {"vcf_breaker_pns_nodes": 10_000, "vcf_breaker_time_s": 2.0, "probe_threads": 4, "defence_policy": "fixed"},
]
"""Settings tables of type ``alphabeta``; the two shipped aliases are added from ``gomoku.toml``."""


def alphabeta_settings_fixture() -> list[dict[str, Any]]:
    """Python's verdict on each ``alphabeta`` settings table: ``model_dump()`` or the error fields."""
    import tomllib

    import gomoku_brain  # noqa: F401  (registers the evaluator and generator names)
    from gomoku.settings import AlphaBetaBrainSettings
    from pydantic import ValidationError

    aliases = tomllib.loads((python_checkout() / "gomoku.toml").read_text(encoding="utf-8"))["brains"]
    cases = list(ALPHABETA_SETTINGS_CASES)
    for name in ("alphabeta", "alphabeta_depth_6"):
        cases.append({k: v for k, v in aliases[name].items() if k != "type"})
    rows = []
    for settings in cases:
        try:
            row: dict[str, Any] = {"valid": AlphaBetaBrainSettings(**settings).model_dump(), "errors": None}
        except ValidationError as exc:
            fields = sorted({str(err["loc"][0]) for err in exc.errors()})
            row = {"valid": None, "errors": fields}
        rows.append({"settings": settings, **row})
    return rows


ALPHABETA_GAMES = [
    (size, black, white)
    for size in (9, 15)
    for black, white in [
        (("alphabeta", 2), ("negamax", 2)),
        (("negamax", 2), ("alphabeta", 2)),
        (("alphabeta", 3), ("negamax", 2)),
        (("negamax", 2), ("alphabeta", 3)),
        (("alphabeta", 3), ("alphabeta", 3)),
    ]
]
"""(board size, (black brain, depth), (white brain, depth)); other settings default."""


def alphabeta_games_fixture() -> list[dict[str, Any]]:
    """Whole games with ``alphabeta`` through the Python Game loop (win length 5), with each player's settings."""
    from gomoku_brain import get_brain

    rows = []
    for size, (black_name, black_depth), (white_name, white_depth) in ALPHABETA_GAMES:
        black = get_brain(black_name, depth=black_depth)
        white = get_brain(white_name, depth=white_depth)
        game = Game(GameConfig(board_size=size, win_length=5), black, white)
        result = game.play()
        rows.append(
            {
                "board_size": size,
                "black": {"brain": black_name, "depth": black_depth, "settings": black.settings.model_dump()},
                "white": {"brain": white_name, "depth": white_depth, "settings": white.settings.model_dump()},
                "moves": [[m.row, m.col] for _, m in game.move_history],
                "result": status_json(result),
            }
        )
    return rows


# ── alphabeta time limit (#20) ──────────────────────────────────────────────

TICK_S = 2.0**-12
"""Seconds per read of the counting clock; multiples of it are exact floats."""

ALPHABETA_TIMEOUT_TICKS = [1, 2, 3, 4, 5, 6, 8, 12, 20, 40, 80, 150, 300, 600, 1200, 2500, 5000, 10000, 20000]
"""Budgets in clock reads: from a timeout before the search to searches that complete."""


class CountingClock:
    """A clock whose n-th read returns ``n * TICK_S``: a timeout falls on a fixed read."""

    def __init__(self) -> None:
        self.reads = 0

    def __call__(self) -> float:
        self.reads += 1
        return self.reads * TICK_S


def alphabeta_timeout_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``alphabeta`` with ``time_limit_s`` on a counting clock: move, ``node_count`` and clock reads.

    ``gomoku_brain.alphabeta`` reads ``time.monotonic``; for each case its
    ``time`` is replaced by a namespace whose ``monotonic`` is a fresh
    ``CountingClock`` (Python's code is unchanged). The depth-3 subset and
    the endgames that are not full get depth 4 with the defaults and depth 5
    with ``ALPHABETA_ALL_ON``, each with every budget of
    ``ALPHABETA_TIMEOUT_TICKS`` (``time_limit_s = ticks * TICK_S``).
    """
    import types

    import gomoku_brain.alphabeta as alphabeta_module
    from gomoku_brain import get_brain
    from gomoku_brain.evaluate import _should_use_jit

    if not _should_use_jit():
        msg = "generator check: the alphabeta timeout fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    plans: list[dict[str, Any]] = [{"depth": 4}, {"depth": 5, **ALPHABETA_ALL_ON}]
    rows = []
    real_time = alphabeta_module.time
    try:
        for pos in positions:
            if not (pos["id"] in DEPTH3_IDS or pos["id"].startswith("endgame")):
                continue
            board = board_of(pos["board_size"], pos["moves"])
            if board.is_full():
                continue
            stone = to_move(pos["moves"])
            for plan in plans:
                for ticks in ALPHABETA_TIMEOUT_TICKS:
                    settings = {**plan, "time_limit_s": ticks * TICK_S}
                    brain = get_brain("alphabeta", **settings)
                    clock = CountingClock()
                    alphabeta_module.time = types.SimpleNamespace(monotonic=clock)  # type: ignore[assignment]
                    move = brain.get_move(board, stone)
                    alphabeta_module.time = real_time
                    rows.append(
                        {
                            "id": pos["id"],
                            "settings": settings,
                            "ticks": ticks,
                            "move": [move.row, move.col],
                            "nodes": brain.node_count,
                            "clock_reads": clock.reads,
                        }
                    )
    finally:
        alphabeta_module.time = real_time
    return rows


SEARCH_TIMEOUT_TICKS = [1, 2, 3, 10, 40, 60, 80, 150, 600, 1500]
"""Budgets in clock reads: one read at the start and one per searched position that is not a leaf."""


def search_timeout_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``minimax`` and ``negamax`` at depth 3 with ``time_limit_s`` on a counting clock: move and clock reads.

    The clock is replaced as in :func:`alphabeta_timeout_fixture`, on the
    depth-3 subset and the endgames that are not full.
    """
    import importlib
    import types

    from gomoku_brain import get_brain

    rows = []
    for name in ("minimax", "negamax"):
        module = importlib.import_module(f"gomoku_brain.{name}")
        real_time = module.time
        try:
            for pos in positions:
                if not (pos["id"] in DEPTH3_IDS or pos["id"].startswith("endgame")):
                    continue
                board = board_of(pos["board_size"], pos["moves"])
                if board.is_full():
                    continue
                for ticks in SEARCH_TIMEOUT_TICKS:
                    clock = CountingClock()
                    module.time = types.SimpleNamespace(monotonic=clock)  # type: ignore[attr-defined]
                    brain = get_brain(name, depth=3, time_limit_s=ticks * TICK_S)
                    move = brain.get_move(board, to_move(pos["moves"]))
                    rows.append(
                        {
                            "id": pos["id"],
                            "brain": name,
                            "ticks": ticks,
                            "move": [move.row, move.col],
                            "clock_reads": clock.reads,
                        }
                    )
        finally:
            module.time = real_time  # type: ignore[attr-defined]
    return rows


def search_schemas() -> dict[str, str]:
    """The settings schemas of both brains as ``GET /v1/brains`` sends them: text, for the order of the keys."""
    from fastapi.testclient import TestClient
    from gomoku_fastapi.main import create_app

    with built_in_settings():
        brains = TestClient(create_app()).get("/v1/brains").json()["brains"]
    schemas = {brain["name"]: brain["settings_schema"] for brain in brains}
    return {name: json.dumps(schemas[name], ensure_ascii=False) for name in ("minimax", "negamax")}


# ── threat detection (#28) ──────────────────────────────────────────────────

THREAT_CAPS = [0, 1, 2, 3, 99]
"""Caps for ``_count_distinct_three_cells`` (0 still reports the first cell)."""


def threat_spaces() -> dict[str, Any]:
    """``ThreatSpace`` field names in order, its defaults and the two constants."""
    from dataclasses import asdict, fields

    from gomoku_brain.threat_space import DEFAULT_THREAT_SPACE, RUNS_ONLY_THREAT_SPACE, ThreatSpace

    return {
        "fields": [f.name for f in fields(ThreatSpace)],
        "default": asdict(ThreatSpace()),
        "DEFAULT_THREAT_SPACE": asdict(DEFAULT_THREAT_SPACE),
        "RUNS_ONLY_THREAT_SPACE": asdict(RUNS_ONLY_THREAT_SPACE),
    }


def game_prefixes(games: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Every proper prefix of the ``alphabeta`` games: positions with real tactics."""
    positions = []
    for index, game in enumerate(games):
        stone = Stone.BLACK
        moves: list[list[int]] = []
        for row, col in game["moves"]:
            positions.append({"id": f"game {index} n{len(moves)}", "board_size": game["board_size"], "moves": list(moves)})
            moves.append([int(stone), row, col])
            stone = stone.opponent()
    return positions


def threats_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Threat-detection scans (JIT on) on a ``SearchState`` of every position that is not full.

    For both stones and ``split`` off and on: ``_find_four_threats``,
    ``_find_three_threats`` (lists in order), ``_has_any_four_threat``,
    ``_has_unblockable_four``, ``_count_distinct_three_cells`` for
    ``THREAT_CAPS`` and ``find_fork_cells`` (in walk order); plus
    ``probe_immediate``.  Every third position also gets fork cells after 1-3
    extra moves made on the state (the first empty candidates, alternating
    sides from the side to move), and every seventh ``_line_cells`` for each
    candidate and direction.
    """
    from gomoku_brain.candidates import get_candidate_moves
    from gomoku_brain.evaluate import _should_use_jit, find_fork_cells
    from gomoku_brain.search_state import SearchState
    from gomoku_brain.threat_detect import (
        _count_distinct_three_cells,
        _find_four_threats,
        _find_three_threats,
        _has_any_four_threat,
        _has_unblockable_four,
        _line_cells,
        probe_immediate,
    )

    if not _should_use_jit():
        msg = "generator check: the threats fixture needs Python's JIT kernels"
        raise AssertionError(msg)

    def cells(moves: list[Move]) -> list[list[int]]:
        return [[m.row, m.col] for m in moves]

    rows = []
    for index, pos in enumerate(positions):
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        side = to_move(pos["moves"])
        state = SearchState.from_board(board, side)
        before = state.zobrist
        sides = {}
        for stone in (Stone.BLACK, Stone.WHITE):
            per_split = {}
            for split in (False, True):
                fours = _find_four_threats(state, stone, split=split)
                threes = _find_three_threats(state, stone, split=split)
                per_split["split" if split else "straight"] = {
                    "fours": [[a.row, a.col, None if d is None else [d.row, d.col]] for a, d in fours],
                    "threes": [[a.row, a.col, cells(d)] for a, d in threes],
                    "has_four": _has_any_four_threat(state, stone, split=split),
                    "has_unblockable": _has_unblockable_four(state, stone, split=split),
                    "distinct_threes": [_count_distinct_three_cells(state, stone, cap, split=split) for cap in THREAT_CAPS],
                    "forks": cells(find_fork_cells(state, stone, split=split)),
                }
            move, tag = probe_immediate(state, stone)
            per_split["immediate"] = None if move is None else [tag, move.row, move.col]
            sides[str(int(stone))] = per_split
        row: dict[str, Any] = {"id": pos["id"], "board_size": pos["board_size"], "moves": pos["moves"], "sides": sides}
        empty = get_candidate_moves(board)
        if index % 3 == 0 and board.occupied and len(empty) > 3:
            forks_after = []
            extra: list[list[int]] = []
            stone = side
            for m in empty[:3]:
                state.make(m.row, m.col, stone)
                extra.append([int(stone), m.row, m.col])
                stone = stone.opponent()
                for target in (Stone.BLACK, Stone.WHITE):
                    for split in (False, True):
                        forks_after.append(
                            {
                                "extra": list(extra),
                                "stone": int(target),
                                "split": split,
                                "cells": cells(find_fork_cells(state, target, split=split)),
                            }
                        )
            for _ in extra:
                state.unmake()
            row["forks_after"] = forks_after
        if index % 7 == 0 and board.occupied:
            lines = []
            for m in empty:
                for d, (dr, dc) in enumerate(DIRECTIONS):
                    for stone in (Stone.BLACK, Stone.WHITE):
                        count, open_ends, ends = _line_cells(state, m.row, m.col, dr, dc, stone)
                        lines.append([m.row, m.col, d, int(stone), count, open_ends, [list(e) for e in ends]])
            row["line_cells"] = lines
        if state.zobrist != before:
            msg = f"generator check: the threat scans changed the state on {pos['id']}"
            raise AssertionError(msg)
        rows.append(row)
    return rows



# ── VCF and VCT (#29) ───────────────────────────────────────────────────────

THREAT_SEARCH_SPACES: dict[str, dict[str, bool]] = {
    "default": {},
    "runs_only": {"split_fours": False, "split_counter_fours": False},
    "no_block_fours": {"block_fours": False},
    "split_threes": {"split_threes": True},
    "no_counter_fours": {"counter_fours": False},
    "no_block_threes": {"block_threes": False},
    "no_threes": {"threes": False},
    "split_counter_threes": {"split_counter_threes": True, "split_threes": True},
}
"""Named ``ThreatSpace`` variants of ``threat_search.json``: the fields that differ from the default."""

THREAT_SEARCH_FAR_TICKS = 10**9
"""A deadline no search reaches: the run reports its total clock reads."""


def threat_search_spaces() -> dict[str, Any]:
    """Every named space as ``asdict`` (the fixture's ``spaces`` key)."""
    from dataclasses import asdict

    from gomoku_brain.threat_space import ThreatSpace

    return {name: asdict(ThreatSpace(**fields)) for name, fields in THREAT_SEARCH_SPACES.items()}


def threat_search_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """VCF, VCT, VCT defences and VCF breakers (JIT on) on every position that is not full.

    Each search starts on a ``SearchState`` of the position (side to move as
    in the game) with fresh caches unless a sequence shares them:

    * ``vcf``: ``_vcf`` for both attackers at depths 2, 4, 8, 20 in the
      default, runs-only and no-block-fours spaces;
    * ``vct``: ``_vct`` for both attackers at depths 4 and 6, 8 on every third
      position, 12 on every eighth (default space); depth 4 in the other
      spaces on every second position;
    * ``shared`` (every fourth position): one VCF and one VCT cache for the
      opponent's VCF at 20, ours at 20 and 8, then our VCT at 6 and 4;
    * ``breakers``: where the opponent has a VCF at depth 20,
      ``classify_vcf_breakers`` on the radius-2 candidates (default and
      no-counter-fours spaces);
    * ``defences`` (every fifth position): ``_vct_defence_moves_state`` for
      each three of both sides in the default, no-counter-fours and
      no-block-threes spaces;
    * ``clock`` (every sixth position): our VCF at 20, VCT at 6 and, where the
      opponent has a VCF, the breakers, on a budget over a ``CountingClock``:
      first with a far deadline (the total reads), then with budgets of 1, 2,
      3 and 5 reads, half the total and the total minus 1.  Each row holds the
      result or ``"timeout"`` (with ``BreakerTimeout.defence``) and the reads.
    """
    from gomoku_brain.candidates import get_candidate_moves
    from gomoku_brain.evaluate import _should_use_jit
    from gomoku_brain.search_budget import SearchBudget, SearchTimeout
    from gomoku_brain.search_state import SearchState
    from gomoku_brain.threat_search import (
        BreakerTimeout,
        _vcf,
        _vct,
        _vct_defence_moves_state,
        _vct_three_replies,
        classify_vcf_breakers,
    )
    from gomoku_brain.threat_space import ThreatSpace

    if not _should_use_jit():
        msg = "generator check: the threat search fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    spaces = {name: ThreatSpace(**fields) for name, fields in THREAT_SEARCH_SPACES.items()}

    def cell(move: Move | None) -> list[int] | None:
        return None if move is None else [move.row, move.col]

    def cells(moves: list[Move]) -> list[list[int]]:
        return [[m.row, m.col] for m in moves]

    rows = []
    for index, pos in enumerate(positions):
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        side = to_move(pos["moves"])
        opp = side.opponent()
        state = SearchState.from_board(board, side)
        before = (state.zobrist, state.occ_count)

        def check(what: str) -> None:
            if (state.zobrist, state.occ_count) != before:
                msg = f"generator check: {what} changed the state on {pos['id']}"
                raise AssertionError(msg)

        vcf_rows = []
        for stone in (Stone.BLACK, Stone.WHITE):
            for name in ("default", "runs_only", "no_block_fours"):
                for depth in (2, 4, 8, 20):
                    found = _vcf(state, stone, depth, cache={}, space=spaces[name])
                    vcf_rows.append([int(stone), name, depth, cell(found)])
        check("_vcf")
        vct_plans = [("default", 4), ("default", 6)]
        if index % 3 == 0:
            vct_plans.append(("default", 8))
        if index % 8 == 0:
            vct_plans.append(("default", 12))
        if index % 2 == 0:
            vct_plans += [(name, 4) for name in THREAT_SEARCH_SPACES if name != "default"]
        vct_rows = []
        for stone in (Stone.BLACK, Stone.WHITE):
            for name, depth in vct_plans:
                found = _vct(state, stone, depth, vct_cache={}, vcf_cache={}, space=spaces[name])
                vct_rows.append([int(stone), name, depth, cell(found)])
        check("_vct")
        row: dict[str, Any] = {
            "id": pos["id"],
            "board_size": pos["board_size"],
            "moves": pos["moves"],
            "vcf": vcf_rows,
            "vct": vct_rows,
        }
        default = spaces["default"]
        if index % 4 == 0:
            vcf_cache: dict = {}
            vct_cache: dict = {}
            shared = [
                ["vcf", int(opp), 20, cell(_vcf(state, opp, 20, cache=vcf_cache, space=default))],
                ["vcf", int(side), 20, cell(_vcf(state, side, 20, cache=vcf_cache, space=default))],
                ["vcf", int(side), 8, cell(_vcf(state, side, 8, cache=vcf_cache, space=default))],
                ["vct", int(side), 6, cell(_vct(state, side, 6, vct_cache, vcf_cache, default))],
                ["vct", int(side), 4, cell(_vct(state, side, 4, vct_cache, vcf_cache, default))],
            ]
            row["shared"] = shared
            check("the shared sequence")
        opp_has_vcf = _vcf(state, opp, 20, cache={}, space=default) is not None
        candidates = get_candidate_moves(board)
        if opp_has_vcf:
            breakers = []
            for name in ("default", "no_counter_fours"):
                durable, everything = classify_vcf_breakers(state, candidates, side, 20, space=spaces[name])
                breakers.append([name, cells(durable), cells(everything)])
            row["breakers"] = breakers
            check("classify_vcf_breakers")
        if index % 5 == 0:
            defences = []
            for stone in (Stone.BLACK, Stone.WHITE):
                for attack in _vct_three_replies(state, stone, None, default):
                    for name in ("default", "no_counter_fours", "no_block_threes"):
                        found = _vct_defence_moves_state(state, attack, stone, None, spaces[name])
                        defences.append([int(stone), attack.row, attack.col, name, cells(found)])
            row["defences"] = defences
            check("_vct_defence_moves_state")
        if index % 6 == 0:
            ops = [("vcf", 20), ("vct", 6)] + ([("breakers", 20)] if opp_has_vcf else [])

            def run(op: str, depth: int, ticks: int) -> list[Any]:
                clock = CountingClock()
                budget = SearchBudget.start(ticks * TICK_S, clock)
                try:
                    if op == "vcf":
                        result: Any = cell(_vcf(state, side, depth, cache={}, budget=budget))
                    elif op == "vct":
                        result = cell(_vct(state, side, depth, budget=budget))
                    else:
                        durable, everything = classify_vcf_breakers(state, candidates, side, depth, budget=budget)
                        result = [cells(durable), cells(everything)]
                except BreakerTimeout as exc:
                    result = ["timeout", cell(exc.defence)]
                except SearchTimeout:
                    result = ["timeout"]
                check(f"{op} on a counting clock")
                return [op, depth, ticks, result, clock.reads]

            clock_rows = []
            for op, depth in ops:
                far = run(op, depth, THREAT_SEARCH_FAR_TICKS)
                clock_rows.append(far)
                total = far[4]
                for ticks in sorted({1, 2, 3, 5, total // 2, total - 1}):
                    if 0 < ticks < total:
                        clock_rows.append(run(op, depth, ticks))
            row["clock"] = clock_rows
        rows.append(row)
    return rows


PNS_SPACES: dict[str, dict[str, bool]] = {
    "default": {},
    "runs_only": {"split_fours": False, "split_counter_fours": False},
    "no_block_threes": {"block_threes": False},
    "no_counter_fours": {"counter_fours": False},
    "no_unblockable_four_defences": {"unblockable_four_defences": False},
    "no_threes": {"threes": False},
    "split_threes": {"split_threes": True},
}
"""``ThreatSpace`` variants of ``pns.json`` (field overrides of the default)."""

PNS_NODE_LIMITS = (1, 2, 10, 100, 1_000)


def pns_spaces() -> dict[str, Any]:
    """The fields of each ``PNS_SPACES`` space, in Python's field order."""
    from dataclasses import asdict

    from gomoku_brain.threat_space import ThreatSpace

    return {name: asdict(ThreatSpace(**fields)) for name, fields in PNS_SPACES.items()}


def pns_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Proof-number search (JIT on) on every position that is not full.

    Each search starts on a ``SearchState`` of the position (side to move as
    in the game); a result is ``["proved", [row, col]]``, ``["disproved"]``
    or ``["unknown"]``:

    * ``status``: ``pns_threat_status`` for both attackers in the default
      space with ``max_nodes`` 1, 2, 10, 100 and 1,000, 10,000 on every second
      position, and 1,000 in the other spaces on every second position;
    * ``counter``: where the opponent has a VCF at depth 20, the side to move
      with ``check_root_counterattacks`` and ``vcf_depth`` 20 and 6 (1,000
      nodes);
    * ``cells`` (every third position): ``_attack_cells`` and
      ``_pns_defence_cells`` for both attackers in four spaces, and
      ``_unblockable_four_defences`` with split fours on and off;
    * ``clock`` (every sixth position): 1,000 nodes for the side to move (and
      the counter-attack search where the opponent has a VCF) on a
      ``CountingClock``: a far deadline (the total reads), parent budgets of
      1, 2, 3 and 5 reads, half the total and the total minus 1, and
      ``max_time_s`` of 1, 3 and half the total reads under the far budget.
    """
    from gomoku_brain.evaluate import _should_use_jit
    from gomoku_brain.pns import (
        _attack_cells,
        _pns_defence_cells,
        _unblockable_four_defences,
        pns_threat_status,
    )
    from gomoku_brain.search_budget import SearchBudget
    from gomoku_brain.search_state import SearchState
    from gomoku_brain.threat_detect import _scan_context
    from gomoku_brain.threat_search import _vcf
    from gomoku_brain.threat_space import ThreatSpace

    if not _should_use_jit():
        msg = "generator check: the PNS fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    spaces = {name: ThreatSpace(**fields) for name, fields in PNS_SPACES.items()}
    far_s = THREAT_SEARCH_FAR_TICKS * TICK_S

    def result(found: Any) -> list[Any]:
        status, move = found
        if status.name == "PROVED":
            return ["proved", [move.row, move.col]]
        return [status.name.lower()]

    def cells(found: Any) -> list[list[int]]:
        return [[r, c] for r, c in sorted(found)] if isinstance(found, set) else [[r, c] for r, c in found]

    rows = []
    for index, pos in enumerate(positions):
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        side = to_move(pos["moves"])
        opp = side.opponent()
        state = SearchState.from_board(board, side)
        before = (state.zobrist, state.occ_count)

        def check(what: str) -> None:
            if (state.zobrist, state.occ_count) != before:
                msg = f"generator check: {what} changed the state on {pos['id']}"
                raise AssertionError(msg)

        def pns(stone: Stone, nodes: int, name: str = "default", **kwargs: Any) -> list[Any]:
            found = pns_threat_status(state, stone, max_nodes=nodes, max_time_s=far_s, space=spaces[name], **kwargs)
            check("pns_threat_status")
            return result(found)

        plans = [("default", n) for n in PNS_NODE_LIMITS]
        if index % 2 == 0:
            plans.append(("default", 10_000))
            plans += [(name, 1_000) for name in PNS_SPACES if name != "default"]
        status_rows = [
            [int(stone), name, nodes, pns(stone, nodes, name)] for stone in (Stone.BLACK, Stone.WHITE) for name, nodes in plans
        ]
        row: dict[str, Any] = {
            "id": pos["id"],
            "board_size": pos["board_size"],
            "moves": pos["moves"],
            "status": status_rows,
        }
        opp_has_vcf = _vcf(state, opp, 20, cache={}) is not None
        check("_vcf")
        if opp_has_vcf:
            row["counter"] = [
                [depth, pns(side, 1_000, vcf_depth=depth, check_root_counterattacks=True)] for depth in (20, 6)
            ]
        if index % 3 == 0:
            cell_rows = []
            for stone in (Stone.BLACK, Stone.WHITE):
                for name in ("default", "runs_only", "no_counter_fours", "split_threes"):
                    space = spaces[name]
                    attacks = _attack_cells(state, stone, _scan_context(state), space)
                    defences = _pns_defence_cells(state, stone, _scan_context(state), space)
                    cell_rows.append([int(stone), name, cells(attacks), cells(defences)])
                for split in (True, False):
                    found = _unblockable_four_defences(state, stone, _scan_context(state), split)
                    cell_rows.append([int(stone), f"unblockable split={split}", cells(found), []])
            row["cells"] = cell_rows
            check("the cell scans")
        if index % 6 == 0:
            runs = [False] + ([True] if opp_has_vcf else [])

            def run(counter: bool, ticks: int, time_ticks: int) -> list[Any]:
                clock = CountingClock()
                budget = SearchBudget.start(ticks * TICK_S, clock)
                found = pns_threat_status(
                    state,
                    side,
                    max_nodes=1_000,
                    max_time_s=time_ticks * TICK_S,
                    check_root_counterattacks=counter,
                    budget=budget,
                )
                check("pns_threat_status on a counting clock")
                return [counter, ticks, time_ticks, result(found), clock.reads]

            far = THREAT_SEARCH_FAR_TICKS
            clock_rows = []
            for counter in runs:
                first = run(counter, far, far)
                clock_rows.append(first)
                total = first[4]
                for ticks in sorted({1, 2, 3, 5, total // 2, total - 1}):
                    if 0 < ticks < total:
                        clock_rows.append(run(counter, ticks, far))
                for time_ticks in sorted({1, 3, total // 2}):
                    if 0 < time_ticks < total:
                        clock_rows.append(run(counter, far, time_ticks))
            row["clock"] = clock_rows
        rows.append(row)
    return rows


# ── defence probes (#31) ────────────────────────────────────────────────────

DEFENCE_POLICIES = ("fixed", "adaptive", "constrained", "baseline")
DEFENCE_PLANS = ((1_000, False), (10_000, False), (1_000, True))
"""``compare_breakers`` runs with a far deadline: ``(nodes, counterattacks)``."""


def defence_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Defence probes (JIT on) where the opponent of the side to move has a VCF at depth 20.

    Each case starts on a ``SearchState`` of the position (side to move as in
    the game, the defender). ``candidates`` are the radius-2 candidates,
    ``durable`` and ``breakers`` the result of ``classify_vcf_breakers`` on
    them (default space). Budgets run on a ``CountingClock``; each clock row
    holds the budget in reads (``THREAT_SEARCH_FAR_TICKS`` for a far
    deadline), the result and the reads:

    * ``scored``: ``_scored_moves`` of the candidates (score, move);
      ``scored_clock`` at the far deadline and at 1, a quarter, half and
      three quarters of the scoring's reads (one per candidate plus the
      start), and one read per candidate (the best move scored before the
      timeout, or ``None``);
    * ``probe``: ``probe_in_order`` over the scored candidates with the
      ``threat`` brain's probe shape (the opponent's VCF at depth 20 with a
      fresh cache, a checkpoint, then the opponent's PNS with 1,000 nodes and
      ``max_time_s = stage.remaining()``), at the far deadline and at 1, a
      quarter, half and three quarters of its reads;
    * ``compare`` (more than one breaker): ``compare_breakers`` at the far
      deadline with ``DEFENCE_PLANS`` for ``adaptive`` and ``constrained``,
      only 1,000 nodes for ``fixed`` (it ignores ``nodes``) and only 1,000
      nodes without counter-attacks for ``baseline`` (no caller uses it);
      then with 1,000 nodes at 1, 2, a quarter and half of each policy's far
      reads. ``rank`` returns the last move it is given, and its calls (the
      moves) are recorded.
    """
    from gomoku_brain.alphabeta_ordering import ScoringTimeout, _scored_moves
    from gomoku_brain.candidates import get_candidate_moves
    from gomoku_brain.defence import compare_breakers
    from gomoku_brain.evaluate import _should_use_jit
    from gomoku_brain.pns import pns_threat_status
    from gomoku_brain.probe import Verdict, probe_in_order
    from gomoku_brain.search_budget import SearchBudget
    from gomoku_brain.search_state import SearchState
    from gomoku_brain.threat_search import _vcf, classify_vcf_breakers

    if not _should_use_jit():
        msg = "generator check: the defence fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    far = THREAT_SEARCH_FAR_TICKS

    def cell(move: Move | None) -> list[int] | None:
        return None if move is None else [move.row, move.col]

    def fractions(total: int, extra: tuple[int, ...] = ()) -> list[int]:
        return [t for t in sorted({*extra, 1, total // 4, total // 2, 3 * total // 4}) if 0 < t < total]

    rows = []
    for pos in positions:
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        side = to_move(pos["moves"])
        opp = side.opponent()
        state = SearchState.from_board(board, side)
        if _vcf(state, opp, 20, cache={}) is None:
            continue
        before = (state.zobrist, state.occ_count)

        def check(what: str) -> None:
            if (state.zobrist, state.occ_count) != before:
                msg = f"generator check: {what} changed the state on {pos['id']}"
                raise AssertionError(msg)

        candidates = get_candidate_moves(board)
        durable, breakers = classify_vcf_breakers(state, candidates, side, 20)
        check("classify_vcf_breakers")

        scored = _scored_moves(state, candidates, side)
        check("_scored_moves")
        for score, _ in scored:
            if score != int(score):
                msg = f"generator check: a non-integer score {score} on {pos['id']}"
                raise AssertionError(msg)

        def scored_run(ticks: int) -> list[Any]:
            clock = CountingClock()
            budget = SearchBudget.start(ticks * TICK_S, clock)
            try:
                _scored_moves(state, candidates, side, budget)
                best: Any = "complete"
            except ScoringTimeout as exc:
                best = cell(exc.best)
            check("_scored_moves on a counting clock")
            return [ticks, best, clock.reads]

        n = len(candidates)
        scored_clock = [scored_run(far)] + [scored_run(t) for t in fractions(n + 1, (n,))]

        def probe(after: SearchState, stop: Any, *, budget: SearchBudget) -> Verdict:
            if _vcf(after, opp, 20, cache={}, budget=budget) is not None:
                return Verdict.LOST
            budget.checkpoint()
            status, _ = pns_threat_status(after, opp, max_nodes=1_000, max_time_s=budget.remaining(), budget=budget)
            return Verdict.from_pns(status)

        def probe_run(ticks: int) -> list[Any]:
            clock = CountingClock()
            budget = SearchBudget.start(ticks * TICK_S, clock)
            result = probe_in_order(
                state, side, scored, lambda after, stop: probe(after, stop, budget=budget), budget
            )
            check("probe_in_order")
            found = {
                "lost": [[r, c] for r, c in sorted(result.lost)],
                "no_win_in_scope": cell(result.no_win_in_scope),
                "unproven": cell(result.unproven),
                "probed": result.probed,
                "timed_out": result.timed_out,
            }
            return [ticks, found, clock.reads]

        first = probe_run(far)
        probes = [first] + [probe_run(t) for t in fractions(first[2])]

        row: dict[str, Any] = {
            "id": pos["id"],
            "board_size": pos["board_size"],
            "moves": pos["moves"],
            "candidates": [[m.row, m.col] for m in candidates],
            "durable": [[m.row, m.col] for m in durable],
            "breakers": [[m.row, m.col] for m in breakers],
            "scored": [[int(score), [m.row, m.col]] for score, m in scored],
            "scored_clock": scored_clock,
            "probe": probes,
        }
        if len(breakers) > 1:

            def compare_run(policy: str, nodes: int, counter: bool, ticks: int) -> list[Any]:
                calls: list[list[list[int]]] = []

                def rank(moves: list[Move], _budget: SearchBudget) -> Move:
                    calls.append([[m.row, m.col] for m in moves])
                    return moves[-1]

                clock = CountingClock()
                budget = SearchBudget.start(ticks * TICK_S, clock)
                choice = compare_breakers(
                    state, side, durable, breakers, budget, policy, rank, nodes=nodes, counterattacks=counter
                )
                check("compare_breakers")
                return [policy, nodes, counter, ticks, cell(choice), calls, clock.reads]

            compare = []
            for policy in DEFENCE_POLICIES:
                for nodes, counter in DEFENCE_PLANS:
                    if (policy == "fixed" and nodes != 1_000) or (policy == "baseline" and (nodes, counter) != (1_000, False)):
                        continue
                    base = compare_run(policy, nodes, counter, far)
                    compare.append(base)
                    if (nodes, counter) == (1_000, False):
                        total = base[6]
                        budgets = sorted({1, 2, total // 4, total // 2})
                        compare += [compare_run(policy, nodes, counter, t) for t in budgets if 0 < t < total]
            row["compare"] = compare
        rows.append(row)
    return rows


# ── alphabeta constrained root and parent budget (#39) ─────────────────────

ALPHABETA_DEFENCE_PLANS: tuple[dict[str, Any], ...] = (
    {"depth": 2},
    {"depth": 3},
    {"depth": 4},
    {"depth": 4, **ALPHABETA_ALL_ON},
    {"depth": 3, "max_candidates": 5, "early_game_max_candidates": 5},
)
"""``search_defence`` settings with an unlimited budget; the last caps below the 8-move lists."""


def alphabeta_defence_fixture(defence_rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``search_defence`` and ``choose_move(parent_budget=...)`` (JIT on) on the ``defence.json`` positions.

    Each position (side to move as in the game) gets a root list: its VCF
    breakers where there are several, else its first 8 radius-2
    candidates, and the same list reversed. Each row holds:

    * ``defence``: ``search_defence`` with ``ALPHABETA_DEFENCE_PLANS`` on both
      lists with an unlimited budget (the move); the last plan caps the
      candidates at 5, below the lists, so the uncapped root is tested;
    * ``clock``: at depth 3 on a ``CountingClock``, ``search_defence`` on the
      list and ``choose_move`` with ``parent_budget``, each with
      ``time_limit_s`` 0 and a positive one (half the far run's reads): a
      far deadline, then budgets of 1, 2, a quarter, half and three
      quarters of the far run's reads. A row holds the kind, the
      ``time_limit_s`` in reads, the budget in reads, the move or
      ``"timeout"``, ``node_count`` (``choose_move`` only) and the reads.
    """
    from gomoku_brain import get_brain
    from gomoku_brain.brain_base import brain_session
    from gomoku_brain.evaluate import _should_use_jit
    from gomoku_brain.search_budget import UNLIMITED, SearchBudget, SearchTimeout

    if not _should_use_jit():
        msg = "generator check: the alphabeta defence fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    far = THREAT_SEARCH_FAR_TICKS

    def cell(move: Move) -> list[int]:
        return [move.row, move.col]

    rows = []
    for src in defence_rows:
        board = board_of(src["board_size"], src["moves"])
        side = to_move(src["moves"])
        cells = src["breakers"] if len(src["breakers"]) > 1 else src["candidates"][:8]
        forward = [Move(row=r, col=c) for r, c in cells]
        lists = [forward, forward[::-1]]
        defence = []
        for plan in ALPHABETA_DEFENCE_PLANS:
            brain = get_brain("alphabeta", **plan)
            defence.append([plan, [cell(brain.search_defence(board, side, moves, UNLIMITED)) for moves in lists]])

        def run(kind: str, limit_ticks: int, ticks: int) -> list[Any]:
            brain = get_brain("alphabeta", depth=3, time_limit_s=limit_ticks * TICK_S)
            clock = CountingClock()
            budget = SearchBudget.start(ticks * TICK_S, clock)
            nodes: int | None = None
            if kind == "defence":
                found: Any = cell(brain.search_defence(board, side, forward, budget))
            else:
                try:
                    with brain_session("alphabeta") as session:
                        found = cell(brain.choose_move(board, side, session, parent_budget=budget))
                except SearchTimeout:
                    found = "timeout"
                nodes = brain.node_count
            return [kind, limit_ticks, ticks, found, nodes, clock.reads]

        clock_rows = []
        for kind in ("defence", "parent"):
            base = run(kind, 0, far)
            total = base[5]
            for limit_ticks in (0, max(total // 2, 1)):
                first = base if limit_ticks == 0 else run(kind, limit_ticks, far)
                clock_rows.append(first)
                reads = first[5]
                budgets = sorted({1, 2, reads // 4, reads // 2, 3 * reads // 4})
                clock_rows += [run(kind, limit_ticks, t) for t in budgets if 0 < t < reads]
        rows.append(
            {
                "id": src["id"],
                "board_size": src["board_size"],
                "moves": src["moves"],
                "lists": [[cell(m) for m in moves] for moves in lists],
                "defence": defence,
                "clock": clock_rows,
            }
        )
    return rows


# ── threat brain (#32) ──────────────────────────────────────────────────────

THREAT_SETTINGS_CASES: list[dict[str, Any]] = [
    {},
    {"depth": 1},
    {"depth": 10},
    {"depth": 0},
    {"depth": 11},
    {"depth": "6"},
    {"depth": True},
    {"depth": 4.0},
    {"depth": 4.5},
    {"vcf_depth": 1},
    {"vcf_depth": 40},
    {"vcf_depth": 0},
    {"vcf_depth": 41},
    {"vct_depth": 30},
    {"vct_depth": 31},
    {"vct_depth": 0},
    {"threat_search": "vct"},
    {"threat_search": "pns"},
    {"threat_search": "VCT"},
    {"threat_search": 1},
    {"pns_nodes": 1_000},
    {"pns_nodes": 999},
    {"pns_nodes": 10_000_000},
    {"pns_nodes": 10_000_001},
    {"pns_nodes": "120_000"},
    {"time_limit_s": 0.5},
    {"time_limit_s": 600},
    {"time_limit_s": 600.5},
    {"time_limit_s": -1},
    {"time_limit_s": "2.5"},
    {"pns_time_s": 0.1},
    {"pns_time_s": 0.05},
    {"pns_time_s": 60},
    {"pns_time_s": 61},
    {"probe_threads": 1},
    {"probe_threads": 4},
    {"probe_threads": 0},
    {"probe_threads": 65},
    {"defence_policy": "constrained"},
    {"defence_policy": "adaptive"},
    {"defence_policy": "fixed"},
    {"defence_policy": "baseline"},
    {"defence_policy": "best"},
    {"threats": {}},
    {"threats": {"own": {"fours": False}}},
    {"threats": {"own": {"split_threes": True}, "opponent": {"threes": False}}},
    {"threats": {"defence": {"block_threes": False, "unblockable_four_defences": False}}},
    {"threats": {"forks": {"split": True}}},
    {"threats": {"forks": {"split": "yes"}}},
    {"threats": {"own": {"fours": "maybe"}}},
    {"threats": {"own": {"five": True}}},
    {"threats": {"attack": {}}},
    {"threats": 3},
    {"threats": {"own": 1}},
    {"fallback": {}},
    {"fallback": {"depth": 6}},
    {"depth": 6, "fallback": {"max_candidates": 12}},
    {"depth": 6, "fallback": {"depth": 2, "max_candidates": 12}},
    {"fallback": {"depth": 0}},
    {"fallback": {"vcf_depth": 8}},
    {"fallback": {"qs_vcf_depth": 2}},
    {"fallback": {"selective_pns_nodes": 1_000}},
    {"fallback": {"opening_book": "book.json"}},
    {"fallback": {"time_limit_s": 1.5, "evaluator": "pattern_open3"}},
    {"fallback": {"lmr": "on"}},
    {"fallback": {"unknown": 1}},
    {"fallback": 4},
    {"probe_threads": 2, "fallback": {"vcf_depth": 8}},
    {"fallback": {"vcf_depth": 8}, "depth": 0},
    {"evaluator": "pattern"},
    {"window": 3},
]
"""``threat`` settings tables: bounds, lax forms, nested tables and the fallback (the shipped alias is added)."""


def threat_settings_fixture() -> list[dict[str, Any]]:
    """Python's verdict on each ``threat`` settings table: ``model_dump()`` or the error fields (dotted paths)."""
    import tomllib

    import gomoku_brain  # noqa: F401  (registers the evaluator and generator names)
    from gomoku.settings import ThreatBrainSettings
    from pydantic import ValidationError

    aliases = tomllib.loads((python_checkout() / "gomoku.toml").read_text(encoding="utf-8"))["brains"]
    cases = [*THREAT_SETTINGS_CASES, {k: v for k, v in aliases["threat"].items() if k != "type"}]
    rows = []
    for settings in cases:
        try:
            row: dict[str, Any] = {"valid": ThreatBrainSettings(**settings).model_dump(), "errors": None}
        except ValidationError as exc:
            fields = sorted({".".join(str(part) for part in err["loc"]) for err in exc.errors()})
            row = {"valid": None, "errors": fields}
        rows.append({"settings": settings, **row})
    return rows


def threat_plans() -> dict[str, dict[str, Any]]:
    """Named ``threat`` settings tables of the move fixtures (``alias`` is the shipped ``[brains.threat]``)."""
    import tomllib

    aliases = tomllib.loads((python_checkout() / "gomoku.toml").read_text(encoding="utf-8"))["brains"]
    return {
        "defaults": {},
        "vct": {"threat_search": "vct"},
        "alias": {k: v for k, v in aliases["threat"].items() if k != "type"},
        "split_threes": {"threats": {"own": {"split_threes": True}, "opponent": {"split_threes": True}}},
        "forks_split": {"threats": {"forks": {"split": True}, "defence": {"counter_threes": False}}},
        # Without the opponent's VCF and PNS the fork step (and its constrained ranking) is reached.
        "forks_constrained": {
            "defence_policy": "constrained",
            "threats": {"forks": {"split": True}, "opponent": {"fours": False, "threes": False}},
        },
        "fixed": {"defence_policy": "fixed"},
        "adaptive": {"defence_policy": "adaptive"},
        "constrained": {"defence_policy": "constrained"},
    }


def threat_brain(params: dict[str, Any]) -> Any:
    """A ``threat`` brain built like ``resolve_brain`` builds an alias: from the table's full ``model_dump()``."""
    from gomoku.settings import ThreatBrainSettings
    from gomoku_brain import ThreatBrain

    return ThreatBrain(**ThreatBrainSettings(**params).model_dump())


def threat_counting_clock(clock: CountingClock | None = None) -> CountingClock:
    """*clock* (default: a fresh ``CountingClock``), read by ``gomoku_brain.threat`` and ``gomoku_brain.alphabeta``."""
    import types

    import gomoku_brain.alphabeta as alphabeta_module
    import gomoku_brain.threat as threat_module

    clock = clock or CountingClock()
    namespace = types.SimpleNamespace(monotonic=clock)
    threat_module.time = namespace  # type: ignore[assignment]
    alphabeta_module.time = namespace  # type: ignore[assignment]
    return clock


def threat_choose(params: dict[str, Any], board: Board, side: Stone, clock: CountingClock | None = None) -> list[Any]:
    """``[move, clock reads]`` of a ``threat`` brain with *params* on *clock* (default: a fresh counting clock)."""
    from gomoku_brain.brain_base import brain_session

    brain = threat_brain(params)
    clock = threat_counting_clock(clock)
    with brain_session("threat") as session:
        move = brain.choose_move(board, side, session)
    return [[move.row, move.col], clock.reads]


def threat_fixture(positions: list[dict[str, Any]], defence_rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``threat`` moves (JIT on, counting clock) for the side to move.

    The ``threats.json`` positions (not full) with ``defaults`` and
    ``forks_constrained``; every 4th also with ``vct`` and ``alias``, every
    8th with ``split_threes`` and ``forks_split``. The ``defence.json`` positions (the opponent has a VCF)
    with ``defaults`` and the three other defence policies. Each result is
    ``[plan, move, reads]``; the PNS stages read the clock also without a
    time limit, so every case runs on a fresh ``CountingClock``.
    """
    from gomoku_brain.evaluate import _should_use_jit

    if not _should_use_jit():
        msg = "generator check: the threat fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    plans = threat_plans()

    def row(pos: dict[str, Any], names: list[str]) -> dict[str, Any]:
        board = board_of(pos["board_size"], pos["moves"])
        side = to_move(pos["moves"])
        results = [[name, *threat_choose(plans[name], board, side)] for name in names]
        return {"id": pos["id"], "board_size": pos["board_size"], "moves": pos["moves"], "results": results}

    rows = []
    playable = [pos for pos in positions if not board_of(pos["board_size"], pos["moves"]).is_full()]
    for index, pos in enumerate(playable):
        names = ["defaults", "forks_constrained"]
        if index % 4 == 0:
            names += ["vct", "alias"]
        if index % 8 == 0:
            names += ["split_threes", "forks_split"]
        rows.append(row(pos, names))
    rows += [row(pos, ["defaults", "fixed", "adaptive", "constrained"]) for pos in defence_rows]
    return rows


def threat_timeout_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``threat`` with ``time_limit_s`` on a counting clock: move and clock reads.

    Every 8th ``threats.json`` position (not full) with ``defaults`` and
    ``forks_constrained``, every 16th also with ``alias``. For each, the run without a limit takes *R*
    reads; the limits (in reads) are 1, 2, *R*/4, *R*/2, 3*R*/4, *R* and 2*R*,
    so a timeout falls in every stage and the fallback. Each case is
    ``[plan, limit in reads, move, reads]``.
    """
    plans = threat_plans()
    playable = [pos for pos in positions if not board_of(pos["board_size"], pos["moves"]).is_full()]
    rows = []
    for index, pos in enumerate(playable):
        if index % 8:
            continue
        board = board_of(pos["board_size"], pos["moves"])
        side = to_move(pos["moves"])
        cases = []
        for name in ["defaults", "forks_constrained", *(["alias"] if index % 16 == 0 else [])]:
            untimed = threat_choose(plans[name], board, side)[1]
            limits = sorted({1, 2, untimed // 4, untimed // 2, 3 * untimed // 4, untimed, 2 * untimed} - {0})
            for ticks in limits:
                cases.append([name, ticks, *threat_choose({**plans[name], "time_limit_s": ticks * TICK_S}, board, side)])
        rows.append({"id": pos["id"], "board_size": pos["board_size"], "moves": pos["moves"], "cases": cases})
    return rows


THREAT_GAMES = [
    (size, black, white)
    for size in (9, 15)
    for black, white in [
        (("threat", {}), ("alphabeta", {"depth": 2})),
        (("alphabeta", {"depth": 2}), ("threat", {})),
        (("threat", {}), ("negamax", {"depth": 2})),
        (("negamax", {"depth": 2}), ("threat", {})),
    ]
]
"""(board size, (black brain, settings), (white brain, settings)) of the ``threat`` games."""


def threat_games_fixture() -> list[dict[str, Any]]:
    """Whole games with ``threat`` through the Python Game loop (win length 5), one counting clock per game."""
    from gomoku_brain import get_brain

    def make(name: str, params: dict[str, Any]) -> Any:
        return threat_brain(params) if name == "threat" else get_brain(name, **params)

    rows = []
    for size, (black_name, black_params), (white_name, white_params) in THREAT_GAMES:
        black = make(black_name, black_params)
        white = make(white_name, white_params)
        clock = threat_counting_clock()
        game = Game(GameConfig(board_size=size, win_length=5), black, white)
        result = game.play()
        rows.append(
            {
                "board_size": size,
                "black": {"brain": black_name, "params": black_params, "settings": black.settings.model_dump()},
                "white": {"brain": white_name, "params": white_params, "settings": white.settings.model_dump()},
                "moves": [[m.row, m.col] for _, m in game.move_history],
                "result": status_json(result),
                "reads": clock.reads,
            }
        )
    return rows


# ── alphabeta root VCF, selective PNS and quiescence VCF (#33) ─────────────


def alphabeta_vcf_plans() -> dict[str, dict[str, Any]]:
    """Named ``alphabeta`` settings tables of the #33 fixtures (``alias``, ``alias6``: the shipped aliases)."""
    import tomllib

    aliases = tomllib.loads((python_checkout() / "gomoku.toml").read_text(encoding="utf-8"))["brains"]
    breakers = {"depth": 2, "vcf_depth": 20, "vcf_breaker_pns_nodes": 10_000}
    return {
        "vcf_d2": {"depth": 2, "vcf_depth": 20},
        "vcf_d4": {"depth": 4, "vcf_depth": 20},
        "breakers_d3": {"depth": 3, "vcf_depth": 20, "vcf_breaker_pns_nodes": 10_000},
        "qs6_d3": {"depth": 3, "qs_vcf_depth": 6},
        "qs12_d4": {"depth": 4, "qs_vcf_depth": 12},
        "selective_d3": {"depth": 3, "vcf_depth": 20, "selective_pns_nodes": 200_000},
        "alias": {k: v for k, v in aliases["alphabeta"].items() if k != "type"},
        "alias6": {k: v for k, v in aliases["alphabeta_depth_6"].items() if k != "type"},
        "baseline": breakers,
        "fixed": {**breakers, "defence_policy": "fixed"},
        "adaptive": {**breakers, "defence_policy": "adaptive"},
        "constrained": {**breakers, "defence_policy": "constrained"},
    }


def alphabeta_brain(params: dict[str, Any]) -> Any:
    """An ``alphabeta`` brain built like ``resolve_brain`` builds an alias: from the table's full ``model_dump()``."""
    from gomoku.settings import AlphaBetaBrainSettings
    from gomoku_brain import AlphaBetaBrain

    return AlphaBetaBrain(**AlphaBetaBrainSettings(**params).model_dump())


class RootWatch:
    """Wraps ``root_vcf`` and ``selective_pns`` as ``gomoku_brain.alphabeta`` calls them (Python's code unchanged).

    ``decided`` tells whether one of them returned a move: Python's
    ``node_count`` then counts only the last ``search_defence`` (it resets
    the counter), so the fixtures leave it out for those moves.
    """

    def __init__(self) -> None:
        import gomoku_brain.alphabeta as alphabeta_module

        self.module = alphabeta_module
        self.real = (alphabeta_module.root_vcf, alphabeta_module.selective_pns)
        self.decided = False

        def watch(real: Any) -> Any:
            def wrapper(*args: Any, **kwargs: Any) -> Any:
                move = real(*args, **kwargs)
                if move is not None:
                    self.decided = True
                return move

            return wrapper

        alphabeta_module.root_vcf = watch(self.real[0])  # type: ignore[assignment]
        alphabeta_module.selective_pns = watch(self.real[1])  # type: ignore[assignment]

    def restore(self) -> None:
        self.module.root_vcf, self.module.selective_pns = self.real  # type: ignore[assignment]


def alphabeta_choose(
    params: dict[str, Any], board: Board, side: Stone, clock: CountingClock | None = None
) -> tuple[list[int], int, int, bool]:
    """``(move, node_count, clock reads, decided at the root)`` of ``alphabeta`` with *params* on *clock*.

    *clock* defaults to a fresh counting clock.
    """
    import types

    import gomoku_brain.alphabeta as alphabeta_module
    from gomoku_brain.brain_base import brain_session

    brain = alphabeta_brain(params)
    clock = clock or CountingClock()
    real_time = alphabeta_module.time
    alphabeta_module.time = types.SimpleNamespace(monotonic=clock)  # type: ignore[assignment]
    watch = RootWatch()
    try:
        with brain_session("alphabeta") as session:
            move = brain.choose_move(board, side, session)
    finally:
        watch.restore()
        alphabeta_module.time = real_time
    return [move.row, move.col], brain.node_count, clock.reads, watch.decided


def alphabeta_vcf_fixture(positions: list[dict[str, Any]], defence_rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``alphabeta`` moves with the VCF and PNS features (JIT on, counting clock) for the side to move.

    The ``threats.json`` positions (not full) with ``vcf_d2``, ``breakers_d3``
    and ``selective_d3``; every 2nd also with ``vcf_d4`` and ``qs6_d3``, every
    4th with ``qs12_d4`` and ``alias``, every 8th with ``alias6``. The
    ``defence.json`` positions (the opponent has a VCF) with ``baseline`` and
    the three other defence policies. Then every ``threats.json`` position
    again with ``selective_d3`` for the side *not* to move (the row's
    ``side``), where the selective PNS proves attacks. The root stages read the clock also
    without a time limit, so every case runs on a fresh ``CountingClock``.
    Each result is ``[plan, move, reads]``.
    """
    from gomoku_brain.evaluate import _should_use_jit

    if not _should_use_jit():
        msg = "generator check: the alphabeta VCF fixture needs Python's JIT kernels"
        raise AssertionError(msg)
    plans = alphabeta_vcf_plans()

    def row(pos: dict[str, Any], names: list[str], other_side: bool = False) -> dict[str, Any]:
        board = board_of(pos["board_size"], pos["moves"])
        side = to_move(pos["moves"])
        if other_side:
            side = side.opponent()
        results = []
        for name in names:
            move, _, reads, _ = alphabeta_choose(plans[name], board, side)
            results.append([name, move, reads])
        extra = {"side": side.value} if other_side else {}
        return {"id": pos["id"], "board_size": pos["board_size"], "moves": pos["moves"], **extra, "results": results}

    rows = []
    playable = [pos for pos in positions if not board_of(pos["board_size"], pos["moves"]).is_full()]
    for index, pos in enumerate(playable):
        names = ["vcf_d2", "breakers_d3", "selective_d3"]
        if index % 2 == 0:
            names += ["vcf_d4", "qs6_d3"]
        if index % 4 == 0:
            names += ["qs12_d4", "alias"]
        if index % 8 == 0:
            names += ["alias6"]
        rows.append(row(pos, names))
    rows += [row(pos, ["baseline", "fixed", "adaptive", "constrained"]) for pos in defence_rows]
    # In these positions the selective PNS proves its attacks (within the
    # counting clock's 5 s stage) only for the side that is not to move.
    rows += [row(pos, ["selective_d3"], other_side=True) for pos in playable]
    return rows


def alphabeta_vcf_timeout_plans() -> dict[str, dict[str, Any]]:
    """Named ``alphabeta`` settings tables of the #33 timeout fixture (``alias_d3``: the shipped alias at depth 3)."""
    plans = alphabeta_vcf_plans()
    return {
        "breakers_d3": plans["breakers_d3"],
        "selective_d3": plans["selective_d3"],
        "alias_d3": {**plans["alias"], "depth": 3},
        "scoring_d1": {"depth": 1, "vcf_depth": 20},
    }


def alphabeta_vcf_timeout_fixture(
    positions: list[dict[str, Any]], defence_rows: list[dict[str, Any]]
) -> list[dict[str, Any]]:
    """``alphabeta`` with the VCF and PNS features and ``time_limit_s`` on a counting clock.

    Every 8th ``threats.json`` position (not full) with ``breakers_d3`` and
    ``selective_d3``, every 16th also with ``alias`` at depth 3. For each, the
    run with a time limit of 600 s takes *R* reads; the limits (in reads) are
    1, 2, *R*/4, *R*/2, 3*R*/4, *R* and 2*R*, so a timeout falls in the root
    stages and in the search. Each case is ``[plan, limit in reads, move,
    nodes, reads]``; ``nodes`` is ``null`` when a root stage decided the move.
    Then the ``defence.json`` positions with ``scoring_d1`` and limits inside
    the root's breaker scoring (``scoring_timeout_cases``).
    """
    named = alphabeta_vcf_timeout_plans()
    playable = [pos for pos in positions if not board_of(pos["board_size"], pos["moves"]).is_full()]
    rows = []
    for index, pos in enumerate(playable):
        if index % 8:
            continue
        board = board_of(pos["board_size"], pos["moves"])
        side = to_move(pos["moves"])
        cases = []
        for name in ["breakers_d3", "selective_d3", *(["alias_d3"] if index % 16 == 0 else [])]:
            untimed = alphabeta_choose({**named[name], "time_limit_s": 600.0}, board, side)[2]
            limits = sorted({1, 2, untimed // 4, untimed // 2, 3 * untimed // 4, untimed, 2 * untimed} - {0})
            for ticks in limits:
                move, nodes, reads, decided = alphabeta_choose(
                    {**named[name], "time_limit_s": ticks * TICK_S}, board, side
                )
                cases.append([name, ticks, move, None if decided else nodes, reads])
        rows.append({"id": pos["id"], "board_size": pos["board_size"], "moves": pos["moves"], "cases": cases})
    for pos in defence_rows:
        cases = scoring_timeout_cases(named, pos)
        if cases:
            rows.append({"id": pos["id"], "board_size": pos["board_size"], "moves": pos["moves"], "cases": cases})
    return rows


def scoring_timeout_cases(named: dict[str, dict[str, Any]], pos: dict[str, Any]) -> list[list[Any]]:
    """Cases of ``scoring_d1`` whose limits fall inside the root's ``_scored_moves`` (none if it is not called).

    The generator wraps ``gomoku_brain.alphabeta_root._scored_moves`` (Python's
    code unchanged) to learn the clock reads at its start and end in the run
    with 600 s; the limits are the start, the middle and the end less 2, so
    the deadline passes while the breakers are scored.
    """
    import gomoku_brain.alphabeta as alphabeta_module
    import gomoku_brain.alphabeta_root as root_module

    board = board_of(pos["board_size"], pos["moves"])
    side = to_move(pos["moves"])
    spans: list[tuple[int, int]] = []
    real = root_module._scored_moves

    def watch(*args: Any, **kwargs: Any) -> Any:
        clock = alphabeta_module.time.monotonic
        start = clock.reads
        try:
            return real(*args, **kwargs)
        finally:
            spans.append((start, clock.reads))

    root_module._scored_moves = watch  # type: ignore[assignment]
    try:
        alphabeta_choose({**named["scoring_d1"], "time_limit_s": 600.0}, board, side)
    finally:
        root_module._scored_moves = real  # type: ignore[assignment]
    if not spans or spans[0][1] - spans[0][0] < 3:
        return []
    start, end = spans[0]
    cases = []
    for ticks in sorted({start, (start + end) // 2, end - 2}):
        move, nodes, reads, decided = alphabeta_choose(
            {**named["scoring_d1"], "time_limit_s": ticks * TICK_S}, board, side
        )
        cases.append(["scoring_d1", ticks, move, None if decided else nodes, reads])
    return cases


ALPHABETA_VCF_GAMES = [
    (size, black, white)
    for size in (9, 15)
    for black, white in [
        (("alphabeta", "alias"), ("negamax", {"depth": 2})),
        (("negamax", {"depth": 2}), ("alphabeta", "alias")),
        (("alphabeta", "alias6"), ("threat", {})),
        (("threat", {}), ("alphabeta", "alias")),
    ]
]
"""(board size, (black brain, settings or plan), (white brain, settings or plan)) of the #33 games."""


def alphabeta_vcf_games_fixture() -> list[dict[str, Any]]:
    """Whole games with the shipped ``alphabeta`` aliases through the Python Game loop, one counting clock per game."""
    from gomoku_brain import get_brain

    plans = alphabeta_vcf_plans()

    def make(name: str, params: Any) -> tuple[Any, dict[str, Any]]:
        if name == "alphabeta":
            return alphabeta_brain(plans[params]), plans[params]
        if name == "threat":
            return threat_brain(params), params
        return get_brain(name, **params), params

    rows = []
    for size, (black_name, black_params), (white_name, white_params) in ALPHABETA_VCF_GAMES:
        black, black_table = make(black_name, black_params)
        white, white_table = make(white_name, white_params)
        clock = threat_counting_clock()
        game = Game(GameConfig(board_size=size, win_length=5), black, white)
        result = game.play()
        rows.append(
            {
                "board_size": size,
                "black": {"brain": black_name, "params": black_table, "settings": black.settings.model_dump()},
                "white": {"brain": white_name, "params": white_table, "settings": white.settings.model_dump()},
                "moves": [[m.row, m.col] for _, m in game.move_history],
                "result": status_json(result),
                "reads": clock.reads,
            }
        )
    return rows


# ── main ────────────────────────────────────────────────────────────────────


# ── match statistics (gomoku_cli.match, #45) ─────────────────────────────────


# ── decision paths (#46) ───────────────────────────────────────────────────

DIAGNOSTICS_READS = {
    ("alphabeta.py", 358): "if budget.expired():",
    ("alphabeta.py", 364): "if budget.expired():",
    ("threat.py", 152): "if diag is not None and tactics.expired():",
}
"""Clock reads that Python makes only for its diagnostics (candidate ranking, a note): (file, line) -> source."""


class DiagnosticsClock(CountingClock):
    """A ``CountingClock`` that does not count the reads of ``DIAGNOSTICS_READS``.

    Python's diagnostics read the search clock at those places only to
    rank candidates and write notes. Returning the current time there
    without counting a read keeps every other read where the run without
    diagnostics has it, so the run takes the same branches and its
    ``decision_path`` is the path of the plain run (the generator asserts
    equal moves and reads). The reads go through ``SearchBudget.expired``;
    the caller's caller is the place.
    """

    def __call__(self) -> float:
        caller = sys._getframe(2)
        if (Path(caller.f_code.co_filename).name, caller.f_lineno) in DIAGNOSTICS_READS:
            return self.reads * TICK_S
        return super().__call__()


def check_diagnostics_reads() -> None:
    """Fail unless the lines of ``DIAGNOSTICS_READS`` hold the expected source (the pinned checkout)."""
    import gomoku_brain

    package = Path(gomoku_brain.__file__).parent
    for (name, line), source in DIAGNOSTICS_READS.items():
        found = (package / name).read_text(encoding="utf-8").splitlines()[line - 1].strip()
        if found != source:
            msg = f"generator check: {name}:{line} is {found!r}, expected {source!r}"
            raise AssertionError(msg)


def with_decision_path(side: Stone, choose: Any) -> tuple[Any, str | None]:
    """``(choose(), decision_path)`` with a per-move ``MoveDiagnostics`` record active (as ``match_worker``)."""
    from gomoku.diagnostics import MoveDiagnostics, set_move_diagnostics

    diag = MoveDiagnostics(move_number=1, stone=side)
    set_move_diagnostics(diag)
    try:
        result = choose()
    finally:
        set_move_diagnostics(None)
    return result, diag.decision_path or None


PATH_COVERAGE = {
    "alphabeta": [
        "opening_book",
        "instant_win",
        "vcf_win",
        "vcf_breaker",
        "vcf_block_no_breaker",
        "vcf_precheck",
        "pns_win",
        "alphabeta",
    ],
    "threat": [
        "immediate_win",
        "block_immediate_win",
        "vcf_win",
        "pns_win",
        "vct_win",
        "vcf_aware_search",
        "vct_aware_search",
        "block_fork",
        "threat_timeout",
        "threat_fallback_timeout",
        "threat_reserved_fallback",
        "alphabeta",
        "opening_book",
    ],
}
"""The paths each brain must show in ``decision_paths.json`` (the file opening book's are not ported)."""


def decision_path_plans() -> dict[str, dict[str, dict[str, Any]]]:
    """The settings tables of ``decision_paths.json`` by brain and plan name."""
    return {
        "threat": threat_plans(),
        "alphabeta": {**alphabeta_vcf_plans(), **alphabeta_vcf_timeout_plans()},
        "minimax": {"d2": {"depth": 2}},
        "negamax": {"d2": {"depth": 2}},
    }


def decision_paths_fixture(
    positions: list[dict[str, Any]],
    threat_rows: list[dict[str, Any]],
    threat_timeout_rows: list[dict[str, Any]],
    vcf_rows: list[dict[str, Any]],
    vcf_timeout_rows: list[dict[str, Any]],
) -> list[dict[str, Any]]:
    """Moves and ``decision_path`` of ``alphabeta`` and ``threat`` with Python's diagnostics on.

    The cases are those of ``threat.json`` (every 2nd, and every ``vct``
    case), ``threat_timeout.json`` (all), ``alphabeta_vcf.json`` (every 2nd)
    and ``alphabeta_vcf_timeout.json`` (all), run again on a
    ``DiagnosticsClock`` with a ``MoveDiagnostics`` record active; the
    generator asserts the fixture's move and clock reads for each, so the
    path is the one of the run without diagnostics. Then ``minimax`` and
    ``negamax`` at depth 2 on every 16th ``positions.json`` position
    (their path is ``null``). Each result is ``[brain, plan, limit in
    reads or null, move, path or null]``; rows are positions (with
    ``side`` when the side is not the one to move).
    """
    from gomoku_brain import get_brain

    check_diagnostics_reads()
    plans = decision_path_plans()
    rows: dict[tuple[str, int | None], dict[str, Any]] = {}
    seen: dict[str, set[str]] = {brain: set() for brain in PATH_COVERAGE}

    def add(pos: dict[str, Any], side: Stone, other_side: bool, result: list[Any]) -> None:
        key = (pos["id"], side.value if other_side else None)
        if key not in rows:
            extra = {"side": side.value} if other_side else {}
            rows[key] = {
                "id": pos["id"],
                "board_size": pos["board_size"],
                "moves": pos["moves"],
                **extra,
                "results": [],
            }
        rows[key]["results"].append(result)
        if result[0] in seen and result[4] is not None:
            seen[result[0]].add(result[4])

    def check(what: str, expected: tuple[Any, int], got: tuple[Any, int]) -> None:
        if expected != got:
            msg = f"generator check: {what} gave (move, reads) {got} with diagnostics, {expected} without"
            raise AssertionError(msg)

    def threat_case(pos: dict[str, Any], name: str, ticks: int | None, move: Any, reads: int) -> None:
        board = board_of(pos["board_size"], pos["moves"])
        side = to_move(pos["moves"])
        params = plans["threat"][name] if ticks is None else {**plans["threat"][name], "time_limit_s": ticks * TICK_S}
        got, path = with_decision_path(side, lambda: threat_choose(params, board, side, DiagnosticsClock()))
        check(f"threat {name} {ticks} at {pos['id']}", (move, reads), (got[0], got[1]))
        add(pos, side, False, ["threat", name, ticks, move, path])

    def alphabeta_case(pos: dict[str, Any], name: str, ticks: int | None, move: Any, reads: int) -> None:
        board = board_of(pos["board_size"], pos["moves"])
        side = to_move(pos["moves"])
        other_side = "side" in pos
        if other_side:
            side = Stone(pos["side"])
        params = plans["alphabeta"][name]
        if ticks is not None:
            params = {**params, "time_limit_s": ticks * TICK_S}
        got, path = with_decision_path(side, lambda: alphabeta_choose(params, board, side, DiagnosticsClock()))
        check(f"alphabeta {name} {ticks} at {pos['id']}", (move, reads), (got[0], got[2]))
        add(pos, side, other_side, ["alphabeta", name, ticks, move, path])

    index = 0
    for pos in threat_rows:
        for name, move, reads in pos["results"]:
            if index % 2 == 0 or name == "vct":
                threat_case(pos, name, None, move, reads)
            index += 1
    for pos in threat_timeout_rows:
        for name, ticks, move, reads in pos["cases"]:
            threat_case(pos, name, ticks, move, reads)
    index = 0
    for pos in vcf_rows:
        for name, move, reads in pos["results"]:
            if index % 2 == 0:
                alphabeta_case(pos, name, None, move, reads)
            index += 1
    for pos in vcf_timeout_rows:
        for name, ticks, move, _nodes, reads in pos["cases"]:
            alphabeta_case(pos, name, ticks, move, reads)
    for pos in positions[::16]:
        board = board_of(pos["board_size"], pos["moves"])
        if board.is_full():
            continue
        side = to_move(pos["moves"])
        for brain in ["minimax", "negamax"]:

            def choose(brain: str = brain) -> Move:
                return get_brain(brain, **plans[brain]["d2"]).get_move(board, side)

            move, path = with_decision_path(side, choose)
            add(pos, side, False, [brain, "d2", None, [move.row, move.col], path])
    for brain, paths in PATH_COVERAGE.items():
        missing = sorted(set(paths) - seen[brain])
        if missing:
            msg = f"generator check: no {brain} case has the decision path(s) {missing}"
            raise AssertionError(msg)
    return list(rows.values())


def match_record_sets() -> list[tuple[str, list[tuple[str | None, str | None]]]]:
    """Named outcome lists: one ``(winner with A black, winner with A white)`` per opening pair."""
    sets: list[tuple[str, list[tuple[str | None, str | None]]]] = [
        ("empty", []),
        ("one split pair", [("a", "b")]),
        ("one swept pair", [("a", "a")]),
        ("one drawn pair", [(None, None)]),
        ("even", [("a", "b")] * 10),
        ("whitewash a", [("a", "a")] * 3),
        ("whitewash b", [("b", "b")] * 3),
        ("split both ways", [("a", "b"), ("b", "a")]),
        ("swept 10 of 50", [("a", "b")] * 40 + [("a", "a")] * 10),
        ("all draws", [(None, None)] * 4),
        ("draws and wins", [("a", None), (None, "b"), ("a", "a"), (None, None)]),
        ("b stronger", [("b", "b")] * 20 + [("a", "b")] * 5),
        ("a stronger", [("a", "a")] * 20),
        ("a slightly stronger", [("a", "a")] * 3 + [("a", "b")] * 17),
    ]
    rng = random.Random(45)
    for index in range(16):
        pairs = rng.randint(1, 60)
        weights = [rng.random() for _ in range(3)]
        outcomes = [
            (rng.choices(["a", "b", None], weights)[0], rng.choices(["a", "b", None], weights)[0]) for _ in range(pairs)
        ]
        sets.append((f"random {index}", outcomes))
    return sets


def match_summary_fixture() -> list[dict[str, Any]]:
    """Python's ``summarize``, ``format_summary`` and ``save_records`` on synthetic matches.

    The records are the ``games`` of the saved payload.
    """
    import dataclasses
    import tempfile

    from gomoku_cli.match import EngineSpec, GameRecord, format_summary, save_records, summarize

    reasons = {"a": "five in a row", "b": "five in a row", None: "move limit"}
    specs = [
        (EngineSpec(brain="x"), EngineSpec(brain="y")),
        (EngineSpec(brain="threat", rev="main"), EngineSpec(brain="threat", overrides={"depth": 8, "pns_nodes": 60000})),
        (
            EngineSpec(brain="alphabeta", config=Path("alt.toml"), overrides={"fallback": {"depth": 3}}),
            EngineSpec(brain="alphabeta", rev="v0.1.0", overrides={"use_null_move": False, "vcf_breaker_time_s": 2.0}),
        ),
    ]
    rng = random.Random(4545)
    cases = []
    for index, (name, outcomes) in enumerate(match_record_sets()):
        records = []
        for opening, pair in enumerate(outcomes):
            for a_black, winner in zip((True, False), pair, strict=True):
                n = rng.randint(1, 9)
                moves = [(rng.randrange(15), rng.randrange(15)) for _ in range(n)]
                a_moves = (n + (0 if a_black else 1)) // 2
                a_ms = [round(rng.uniform(0.0, 2000.0), rng.choice([0, 1, 3, 6])) for _ in range(a_moves)]
                b_ms = [round(rng.expovariate(0.01), rng.choice([0, 2, 5])) for _ in range(n - a_moves)]
                reason = reasons[winner] if rng.random() < 0.9 else "illegal move H8"
                records.append(GameRecord(opening, a_black, winner, reason, moves, a_ms, b_ms))
        summary = summarize(records)
        spec_a, spec_b = specs[index % len(specs)]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "match.json"
            save_records(path, spec_a, spec_b, records, summary)
            payload = path.read_text()
        spec_json = [
            {
                "brain": s.brain,
                "rev": s.rev,
                "config": None if s.config is None else str(s.config),
                "overrides": s.overrides,
                "label": s.label,
            }
            for s in (spec_a, spec_b)
        ]
        cases.append(
            {
                "id": name,
                "specs": spec_json,
                "summary": dataclasses.asdict(summary),
                "report": format_summary(spec_a, spec_b, summary),
                "payload": payload,
            }
        )
    return cases



# ---------------------------------------------------------------------------
# review.json (generator 17)
# ---------------------------------------------------------------------------


class ReviewLog:
    """Records every request an engine role gets and its reply (``None`` when it failed)."""

    def __init__(self, engine: Any) -> None:
        self.engine = engine
        self.entries: list[list[Any]] = []

    def query(self, request: dict[str, Any], timeout_s: float | None = None) -> dict[str, Any]:
        from gomoku_cli.match import EngineError

        text = json.dumps(request, separators=(",", ":"))
        try:
            reply = self.engine.query(request, timeout_s)
        except EngineError:
            self.entries.append([text, None])
            raise
        self.entries.append([text, reply])
        return reply

    def close(self) -> None:
        pass


class ReviewSlot:
    """Python's ``_EngineSlot`` around a logged engine: a restart keeps the same engine."""

    def __new__(cls, log: ReviewLog) -> Any:
        from gomoku_cli.review import _EngineSlot

        return _EngineSlot(lambda: log)


class ScriptedOracle:
    """Answers ``status`` from a table keyed by ``(moves, stone)``; anything else is DISPROVED.

    Screening queries (``nodes`` equal to the screening budget) default to *screen_default*.
    """

    def __init__(self, config: Any, table: dict[Any, Any] | None = None, screen_default: str = "DISPROVED") -> None:
        self.config = config
        self.table = table or {}
        self.screen_default = screen_default

    def query(self, request: dict[str, Any], timeout_s: float | None = None) -> dict[str, Any]:
        assert request["op"] == "status"
        screen = request["nodes"] == self.config.screen_nodes and request["time_s"] == self.config.screen_time_s
        key = (tuple(tuple(m) for m in request["moves"]), request.get("stone"))
        status, move = self.table.get(key, (self.screen_default if screen else "DISPROVED", None))
        return {"status": status, "move": None if move is None else list(move)}


REVIEW_THREAT_SETTINGS = {
    "depth": 5,
    "pns_nodes": 10_000,
    "pns_time_s": 5.0,
    "threat_search": "pns",
    "vct_depth": 12,
    "fallback": {"depth": 5, "max_candidates": 12},
}


class ScriptedEngine:
    """Answers ``settings`` and retries by variant name; a variant without a reply times out."""

    def __init__(self, replies: dict[str, Any], brain_type: str = "threat", settings: Any = None, ms: float = 100.0):
        self.replies = replies
        self.brain_type = brain_type
        self.settings = REVIEW_THREAT_SETTINGS if settings is None else settings
        self.ms = ms

    def query(self, request: dict[str, Any], timeout_s: float | None = None) -> dict[str, Any]:
        from gomoku_cli.match import EngineError
        from gomoku_cli.review import escalations

        if request.get("op") == "settings":
            return {"type": self.brain_type, "settings": self.settings}
        assert request["diagnostics"] is True
        variants = [("repeat", {}), *escalations(self.brain_type, self.settings)]
        name = next(n for n, o in variants if o == request["overrides"])
        if name not in self.replies:
            raise EngineError("Engine scripted did not answer within 10s")
        reply = self.replies[name]
        # A cell, or (cell, path) or (cell, path, ms).
        move, path, ms = (*reply, self.ms)[:3] if isinstance(reply[0], tuple) else (reply, None, self.ms)
        return {"move": list(move), "ms": ms, "path": path}


class InProcessEngine:
    """``match_worker`` in process: ``settings``, ``status`` (node-bound) and moves on the counting clock."""

    def __init__(self, brain: str, overrides: dict[str, Any], size: int) -> None:
        from gomoku.settings import GomokuSettings
        from gomoku_cli.brain_spec import resolve_session_brain

        self.size = size
        self.brain_type, self.base = resolve_session_brain(brain, overrides, GomokuSettings())
        self.brains: dict[str, Any] = {}

    def brain_for(self, overrides: dict[str, Any]) -> Any:
        from gomoku_brain import BRAINS
        from gomoku_cli.match_worker import merge

        key = json.dumps(overrides, sort_keys=True)
        if key not in self.brains:
            spec = BRAINS[self.brain_type]
            self.brains[key] = spec.brain_cls(**spec.settings_cls(**merge(self.base, overrides)).model_dump())
        return self.brains[key]

    def position(self, moves: list[Any]) -> tuple[Board, Stone]:
        board = Board(size=self.size)
        stone = Stone.BLACK
        for row, col in moves:
            board = board.place_stone(Move(row=row, col=col), stone)
            stone = stone.opponent()
        return board, stone

    def query(self, request: dict[str, Any], timeout_s: float | None = None) -> dict[str, Any]:
        from gomoku_brain.pns import pns_threat_status

        op = request.get("op", "move")
        if op == "settings":
            return {"type": self.brain_type, "settings": self.base}
        board, stone = self.position(request["moves"])
        if op == "status":
            if request.get("stone") is not None:
                stone = Stone(request["stone"])
            space = getattr(self.brain_for({}), "own_space", None) if request.get("space") == "brain" else None
            kwargs = {"space": space} if space is not None else {}
            state, found = pns_threat_status(
                board, stone, max_nodes=int(request["nodes"]), max_time_s=float(request["time_s"]), **kwargs
            )
            return {"status": state.name, "move": None if found is None else [found.row, found.col]}
        brain = self.brain_for(request.get("overrides") or {})
        clock = threat_counting_clock()
        move, path = with_decision_path(stone, lambda: brain.get_move(board, stone))
        reply: dict[str, Any] = {"move": [move.row, move.col], "ms": float(clock.reads)}
        if request.get("diagnostics"):
            reply["path"] = path
        return reply

    def ask(self, moves: list[Any]) -> tuple[tuple[int, int], float]:
        reply = self.query({"moves": moves})
        return (reply["move"][0], reply["move"][1]), reply["ms"]

    def close(self) -> None:
        pass


def review_game_case(
    index: int,
    record: Any,
    opening_len: int,
    size: int,
    config: Any,
    oracle_engine: Any,
    a_engine: Any,
    b_engine: Any,
    second_engine: Any | None,
    *,
    escalate: bool = True,
    timeout_s: float = 10.0,
) -> tuple[Any, dict[str, Any]]:
    """Python's ``review_game`` on logged engines: ``(GameReview, fixture game)``."""
    import dataclasses

    from gomoku_cli import review as rv

    logs = {
        "oracle": ReviewLog(oracle_engine),
        "a": ReviewLog(a_engine),
        "b": ReviewLog(b_engine),
        "second": ReviewLog(second_engine),
    }
    second = None if second_engine is None else rv._Oracle(logs["second"], config, brain_space=True)  # noqa: SLF001
    review = rv.review_game(
        index,
        record,
        opening_len,
        rv._Oracle(logs["oracle"], config),  # noqa: SLF001
        {"a": ReviewSlot(logs["a"]), "b": ReviewSlot(logs["b"])},
        size,
        escalate=escalate,
        escalate_timeout_s=timeout_s,
        second_oracle=second,
    )
    game = {
        "index": index,
        "opening_len": opening_len,
        "size": size,
        "record": dataclasses.asdict(record),
        "config": dataclasses.asdict(config),
        "escalate": escalate,
        "timeout_s": timeout_s,
        "second": second_engine is not None,
        "logs": {name: log.entries for name, log in logs.items()},
        "statuses": [None if s is None else [s[0], None if s[1] is None else list(s[1])] for s in review.statuses],
        "blunders": [dataclasses.asdict(b) for b in review.blunders],
    }
    return review, game


def review_case(case_id: str, labels: tuple[str, str], reviews: list[Any], games: list[dict[str, Any]]) -> dict[str, Any]:
    """Python's ``format_report`` (with and without boards) and ``save_review`` on *reviews*."""
    import tempfile

    from gomoku_cli import review as rv
    from gomoku_cli.match import EngineSpec

    spec_a, spec_b = (EngineSpec(brain=label) for label in labels)
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "review.json"
        rv.save_review(path, spec_a, spec_b, reviews)
        payload = path.read_text()
    status, _ = rv.verdict(rv.tally(reviews))
    return {
        "id": case_id,
        "labels": list(labels),
        "games": games,
        "lines": [rv.game_line(r, i + 1, len(reviews)) for i, r in enumerate(reviews)],
        "report": rv.format_report(spec_a, spec_b, reviews),
        "report_plain": rv.format_report(spec_a, spec_b, reviews, boards=False),
        "payload": payload,
        "verdict": status,
    }


# Black has four in row 7 (cols 3-6, open at 2 and 7); White's stones are scattered.
REVIEW_FOUR = [(7, 3), (0, 0), (7, 4), (0, 2), (7, 5), (0, 4), (7, 6), (0, 6)]
# The same four with White blocking col 7: only (7, 2) completes it.
REVIEW_HALF_FOUR = [*REVIEW_FOUR[:-1], (7, 7)]
REVIEW_CHAIN = [(7, 7), (0, 0), (7, 8), (14, 14), (3, 3), (4, 4), (5, 5), (6, 6)]


def review_record(moves: list[tuple[int, int]], *, reason: str = "move limit", winner: Any = None, paths: Any = None):
    """A game with a two-stone opening, A black, every think time 100 ms."""
    from gomoku_cli.match import GameRecord

    engine_moves = len(moves) - 2
    return GameRecord(
        opening=0,
        a_is_black=True,
        winner=winner,
        reason=reason,
        moves=moves,
        a_ms=[100.0] * ((engine_moves + 1) // 2),
        b_ms=[100.0] * (engine_moves // 2),
        paths=paths or [None] * engine_moves,
    )


def review_scenarios() -> list[dict[str, Any]]:
    """The scenarios of Python's ``test_review.py``, plus escalation and verdict variants, as review cases."""
    from gomoku_cli import review as rv

    config = rv.OracleConfig(screen_moves=400)
    size = 15
    cells = [(r, c) for r in range(size) for c in range(size)]
    black = int(Stone.BLACK)
    out: list[dict[str, Any]] = []

    def case(case_id, record, oracle, a=None, b=None, second=None, *, escalate=False, labels=("x", "y"), extra=()):
        reviews, games = [], []
        for index, (rec, orc, ea, eb, sec, esc) in enumerate(
            [(record, oracle, a, b, second, escalate), *extra]
        ):
            review, game = review_game_case(
                index, rec, 2, size, config, orc, ea or ScriptedEngine({}), eb or ScriptedEngine({}), sec, escalate=esc
            )
            reviews.append(review)
            games.append(game)
        out.append(review_case(case_id, labels, reviews, games))

    def oracle(table=None, screen_default="DISPROVED"):
        return ScriptedOracle(config, table, screen_default)

    half = [*REVIEW_HALF_FOUR, (10, 10), (10, 11)]
    case("missed win and missed block", review_record(half), oracle())
    case("open four cannot be blocked", review_record([*REVIEW_FOUR, (7, 2)], reason="five in a row", winner="a"), oracle())
    moves = [(7, 7), (0, 0), (7, 8), (14, 14)]
    table = {(tuple(moves[:4]), None): ("PROVED", (7, 9)), (tuple(moves[:3]), black): ("PROVED", (7, 9))}
    for cell in cells:
        if cell != (7, 6) and cell not in moves:
            table[((*moves[:3], cell), None)] = ("PROVED", (7, 9))
    case("losing move names a saving move", review_record(moves), oracle(table))
    case(
        "losing move escalated",
        review_record(moves),
        oracle({**table, ((*moves[:3], (5, 5)), None): ("PROVED", None)}),
        b=ScriptedEngine({"repeat": (5, 5), "more_pns": (6, 6)}),
        escalate=True,
    )
    lost = {((*moves[:3], cell), None): ("PROVED", None) for cell in cells}
    lost[(tuple(moves[:4]), None)] = ("PROVED", None)
    case("already lost position", review_record(moves), oracle(lost))
    case("brain claim disproved", review_record(moves, paths=["pns_win", None]), oracle(), escalate=True)
    six = [(7, 7), (0, 0), (7, 8), (14, 14), (3, 3), (4, 4)]
    case("oracle proof lost after its own move", review_record(six), oracle({(tuple(six[:2]), None): ("PROVED", (7, 8))}))
    kept = {(tuple(six[:p]), None): ("PROVED", (7, 9)) for p in (2, 4, 6)}
    case("win kept after a different move", review_record(six), oracle(kept, "PROVED"))
    missed = {(tuple(six[:2]), None): ("PROVED", (7, 9)), (tuple(six[:4]), None): ("DISPROVED", None)}
    case(
        "missed proven win escalated",
        review_record(six),
        oracle(missed),
        a=ScriptedEngine({"repeat": (1, 1), "more_pns": ((2, 2), "pns_win", 250.0)}),
        escalate=True,
    )
    won_reply = [(7, 7), (0, 0), (7, 8), (0, 1), (5, 5), (0, 2), (5, 6), (0, 3), (5, 7), (0, 4)]
    case(
        "opponent won on the reply",
        review_record(won_reply, reason="five in a row", winner="b"),
        oracle({(tuple(won_reply[:8]), None): ("PROVED", (5, 8))}),
    )

    def chain(status):
        win = (7, 9) if status == "PROVED" else None
        return {(tuple(REVIEW_CHAIN[:p]), None): (status, win) for p in (2, 4, 6, 8)}

    claim = ["pns_win", None, None, None, None, None]
    case(
        "unconverted win found again",
        review_record(REVIEW_CHAIN, paths=claim),
        oracle(chain("PROVED"), "PROVED"),
        a=ScriptedEngine({"repeat": (7, 9)}),
        escalate=True,
    )
    case(
        "unconverted win not found again",
        review_record(REVIEW_CHAIN, paths=claim),
        oracle(chain("PROVED"), "PROVED"),
        a=ScriptedEngine({"repeat": (1, 1)}),
        escalate=True,
    )
    case(
        "unconverted win found by a claim on retry",
        review_record(REVIEW_CHAIN, paths=claim),
        oracle(chain("PROVED"), "PROVED"),
        a=ScriptedEngine({"repeat": (1, 1), "more_pns": ((1, 2), "vct_win")}),
        escalate=True,
    )
    case("unconverted win oracle cannot tell", review_record(REVIEW_CHAIN, paths=claim), oracle(chain("UNKNOWN"), "PROVED"))
    case(
        "unconverted win disproved at the break",
        review_record(REVIEW_CHAIN, paths=["pns_win", None, "vcf_win", None, None, None]),
        oracle({**chain("UNKNOWN"), (tuple(REVIEW_CHAIN[:6]), None): ("DISPROVED", None)}, "PROVED"),
        escalate=True,
    )
    case(
        "claims kept to the end of an unfinished game",
        review_record(REVIEW_CHAIN, paths=["pns_win", None, "vcf_win", None, "pns_win", None]),
        oracle(chain("UNKNOWN"), "PROVED"),
    )
    case(
        "opponent five after a claim",
        review_record(REVIEW_CHAIN, reason="five in a row", winner="b", paths=["pns_win", None, "pns_win", None, "pns_win", None]),
        oracle(chain("UNKNOWN"), "PROVED"),
    )
    own = [(7, 7), (0, 0), (7, 3), (0, 2), (7, 4), (0, 4), (7, 5), (0, 6), (7, 6)]
    case(
        "claim ending in its own five",
        review_record(own, reason="five in a row", winner="a", paths=["pns_win", None, "pns_win", None, "vcf_win", None, None]),
        oracle({(tuple(own[:p]), None): ("UNKNOWN", None) for p in range(2, 9)}),
    )
    block = [(7, 7), (9, 9), (7, 3), (0, 0), (7, 4), (0, 1), (8, 8), (0, 2), (6, 6), (0, 3)]
    block += [(0, 4), (12, 12), (7, 5), (13, 13), (7, 6)]
    block_paths: list[Any] = [None] * (len(block) - 2)
    for ply in (2, 4, 6, 8, 12):
        block_paths[ply - 2] = "pns_win"
    case(
        "forced block inside the chain",
        review_record(block, reason="five in a row", winner="a", paths=block_paths),
        oracle({(tuple(block[:p]), None): ("UNKNOWN", None) for p in range(2, len(block) + 1)}),
    )
    case("no claim no report", review_record(REVIEW_CHAIN), oracle(chain("UNKNOWN"), "PROVED"))
    case("disproved claim reported once", review_record(REVIEW_CHAIN, paths=claim), oracle())
    escalated = [*REVIEW_HALF_FOUR, (10, 10), (10, 11)]
    case(
        "setting that fixes it is named with its cost",
        review_record(escalated),
        oracle(),
        a=ScriptedEngine({"repeat": (7, 2)}),
        b=ScriptedEngine({"repeat": (10, 11), "more_pns": (10, 11), "deeper": (7, 2)}, ms=300.0),
        escalate=True,
    )
    case(
        "nothing helps means a bug",
        review_record(escalated),
        oracle(),
        a=ScriptedEngine(dict.fromkeys(["repeat", "more_pns", "deeper", "wider", "all"], (10, 11))),
        b=ScriptedEngine(dict.fromkeys(["repeat", "more_pns", "deeper", "wider", "all"], (10, 11))),
        escalate=True,
    )
    case(
        "retries time out",
        review_record(escalated),
        oracle(),
        a=ScriptedEngine({"wider": ((7, 2), None, 0.0)}),
        b=ScriptedEngine({}),
        escalate=True,
    )
    alpha = {"depth": 4, "max_candidates": 20}
    case(
        "alphabeta variants",
        review_record(escalated),
        oracle(),
        a=ScriptedEngine({"wider": (7, 7)}, "alphabeta", alpha),
        b=ScriptedEngine({"all": (7, 2)}, "alphabeta", alpha, ms=0.0),
        escalate=True,
        labels=("alphabeta", "alphabeta(depth=4)"),
    )
    no_fallback = {"depth": 4, "pns_nodes": 10_000, "pns_time_s": 30.0, "threat_search": "vct", "vct_depth": 12, "fallback": None}
    case(
        "threat variants without a fallback",
        review_record(escalated),
        oracle(),
        a=ScriptedEngine({"all": (7, 2)}, "threat", no_fallback),
        b=ScriptedEngine({"wider": (7, 2)}, "negamax", {"depth": 3}),
        escalate=True,
        labels=("threat", "negamax"),
    )
    case(
        "random brains have only the repeat",
        review_record(escalated),
        oracle(),
        a=ScriptedEngine({}, "random", {}),
        b=ScriptedEngine({"repeat": (7, 2)}, "random", {}),
        escalate=True,
    )
    disputed = (tuple(six[:2]), None)
    second_table = {disputed: ("PROVED", (7, 8)), (tuple(six[:4]), None): ("PROVED", (7, 9))}
    case(
        "agreeing oracles confirm the blunder",
        review_record(six, paths=["pns_win", None, None, None]),
        oracle(),
        second=oracle(),
    )
    case(
        "disagreeing oracles dispute it",
        review_record(six, paths=["pns_win", None, None, None]),
        oracle(),
        second=oracle(second_table),
    )
    candidate = review_record(six, paths=["vct_win", None, None, None])
    candidate.a_is_black = False
    case("disputed candidate blunder warns", candidate, oracle(), second=oracle(second_table))
    swapped = review_record(half)
    swapped.a_is_black = False
    case(
        "second oracle sees another kind",
        swapped,
        oracle({(tuple(half[:8]), None): ("PROVED", (7, 2))}),
        second=oracle({(tuple(half[:9]), None): ("DISPROVED", None)}),
        escalate=True,
        b=ScriptedEngine({"repeat": (7, 2)}),
        a=ScriptedEngine({"repeat": (1, 1)}),
    )
    case(
        "two games, candidate first",
        review_record(half),
        oracle(),
        a=ScriptedEngine({"repeat": (7, 2)}),
        b=ScriptedEngine({"deeper": (7, 2)}),
        escalate=True,
        extra=[(review_record(moves, paths=["pns_win", None]), oracle(), None, None, None, True)],
    )
    case("no blunders at all", review_record(six), oracle(kept, "PROVED"))
    return out


REVIEW_GAMES = [
    # (id, A brain and overrides, B brain and overrides, size, max moves, second oracle, escalate)
    ("threat vs alphabeta d2 9x9", ("threat", {}), ("alphabeta", {"depth": 2}), 9, 60, True, True),
    ("alphabeta d2 vs threat 9x9", ("alphabeta", {"depth": 2}), ("threat", {}), 9, 60, True, True),
    ("threat vct vs negamax d2 9x9", ("threat", {"threat_search": "vct"}), ("negamax", {"depth": 2}), 9, 60, True, True),
    ("threat small pns vs threat 9x9", ("threat", {}), ("threat", {"pns_nodes": 1000, "pns_time_s": 0.1}), 9, 60, True, True),
    ("alphabeta d1 vs minimax d1 9x9 no escalation", ("alphabeta", {"depth": 1}), ("minimax", {"depth": 1}), 9, 40, False, False),
    ("threat vs alphabeta d2 15x15", ("threat", {}), ("alphabeta", {"depth": 2}), 15, 40, True, True),
]


def review_played_cases() -> list[dict[str, Any]]:
    """Games played in process (counting clock, node-bound oracle), reviewed by Python, one case per opening pair."""
    from gomoku_cli import review as rv
    from gomoku_cli.match import generate_openings, play_game

    config = rv.OracleConfig(nodes=3_000, time_s=600.0, screen_nodes=1_000, screen_time_s=600.0, screen_moves=10)
    out = []
    for number, (case_id, (brain_a, over_a), (brain_b, over_b), size, max_moves, second, escalate) in enumerate(
        REVIEW_GAMES
    ):
        opening = generate_openings(1, number + 1, size, 7, 3, True)[0]
        reviews, games = [], []
        for index, a_black in enumerate((True, False)):
            a = InProcessEngine(brain_a, over_a, size)
            b = InProcessEngine(brain_b, over_b, size)
            record = play_game(a, b, opening, 0, a_black, size, max_moves, diagnostics=True)
            review, game = review_game_case(
                index,
                record,
                len(opening),
                size,
                config,
                InProcessEngine("random", {}, size),
                a,
                b,
                b if second else None,
                escalate=escalate,
                timeout_s=300.0,
            )
            reviews.append(review)
            games.append(game)
        labels = (
            EngineSpecLabel(brain_a, over_a),
            EngineSpecLabel(brain_b, over_b),
        )
        out.append(review_case(case_id, labels, reviews, games))
    return out


def EngineSpecLabel(brain: str, overrides: dict[str, Any]) -> str:  # noqa: N802
    from gomoku_cli.match import EngineSpec

    return EngineSpec(brain=brain, overrides=overrides).label


REVIEW_ESCALATION_TABLES = [
    ("threat", None),
    ("alphabeta", None),
    ("negamax", None),
    ("minimax", None),
    ("random", None),
    ("threat", REVIEW_THREAT_SETTINGS),
    ("threat", {"depth": 4, "pns_nodes": 10_000, "pns_time_s": 30.0, "threat_search": "vct", "vct_depth": 12, "fallback": None}),
    ("threat", {"depth": 9, "pns_nodes": 2_000_000, "pns_time_s": 20, "threat_search": "vct", "vct_depth": 28, "fallback": {"depth": 10, "max_candidates": 40}}),
    ("alphabeta", {"depth": 10, "max_candidates": 30}),
    ("alphabeta_basic", {"depth": 3}),
    ("minimax", {"depth": 2}),
]


@contextlib.contextmanager
def built_in_settings() -> Iterator[None]:
    """Python's built-in settings, whatever ``gomoku.toml`` lies in the current directory or above.

    ``GOMOKU_CONFIG`` names an empty file: a missing one would make ``GomokuSettings`` read ``./gomoku.toml``.
    """
    import tempfile

    saved = {key: os.environ.pop(key) for key in list(os.environ) if key.startswith("GOMOKU_")}
    with tempfile.TemporaryDirectory() as tmp:
        config = Path(tmp) / "gomoku.toml"
        config.touch()
        os.environ["GOMOKU_CONFIG"] = str(config)
        try:
            yield
        finally:
            del os.environ["GOMOKU_CONFIG"]
            os.environ.update(saved)


def review_escalations() -> list[list[Any]]:
    """``[brain type, settings, [[variant, overrides as JSON text], ...]]`` for the settings tables of each brain."""
    from gomoku.settings import GomokuSettings
    from gomoku_brain import resolve_brain
    from gomoku_cli.review import escalations

    out = []
    for brain, settings in REVIEW_ESCALATION_TABLES:
        brain_type, table = (brain, settings) if settings is not None else resolve_brain(brain, GomokuSettings().brains)
        variants = [[name, json.dumps(over, separators=(",", ":"))] for name, over in escalations(brain_type, table)]
        out.append([brain_type, table, variants])
    return out


def review_fixture() -> list[dict[str, Any]]:
    """Every ``review.json`` case; checks coverage and that played games are byte-stable."""
    cases = review_scenarios()
    played = review_played_cases()
    if json.dumps(review_played_cases(), sort_keys=True) != json.dumps(played, sort_keys=True):
        msg = "generator check: in-process review games differ between two runs"
        raise AssertionError(msg)
    cases += played
    kinds = {b["kind"] for c in cases for g in c["games"] for b in g["blunders"]}
    grades = {b["verdict"] for c in cases for g in c["games"] for b in g["blunders"]}
    verdicts = {c["verdict"] for c in cases}
    from gomoku_cli.review import KINDS

    for name, seen, wanted in (
        ("kinds", kinds, set(KINDS)),
        ("verdicts", grades, {"tuning", "bug", "disputed", "unclassified"}),
        ("verdict lines", verdicts, {"PASS", "WARN", "FAIL"}),
    ):
        if seen != wanted:
            msg = f"generator check: review {name} missing {sorted(wanted - seen)}"
            raise AssertionError(msg)
    return cases


# ── REST API ────────────────────────────────────────────────────────────────

API_CONFIG = """\
[api]
rate_limit_default = ""
rate_limit_compute = ""
max_time_limit_s = 600
logfire_console = false

[brains.quick]
type = "alphabeta"
depth = 2
vcf_depth = 4

[brains.negamax]
type = "negamax"
depth = 1

[brains.nested]
type = "threat"
depth = 2
pns_nodes = 1000
vct_depth = 2

[brains.nested.threats.own]
split_threes = true

[brains.nested.fallback]
depth = 1
vcf_depth = 0

[brains.tuned]
type = "alphabeta"
depth = 1
defence_policy = "constrained"
top_candidates = 5

[brains.guarded]
type = "threat"
depth = 1
pns_nodes = 1000
vct_depth = 2
defence_policy = "adaptive"

[brains.guarded.fallback]
depth = 1
defence_policy = "fixed"
top_candidates = 7

[brains.broken]
type = "negamax"
depth = 99

[brains.typeless]
depth = 2

[brains.mystery]
type = "no_such_brain"
"""
"""``gomoku.toml`` of the ``api_move.json`` server: no rate limits, and a time cap no search reaches."""

API_SMALL_THREAT = {"depth": 1, "pns_nodes": 1000, "vcf_depth": 4, "vct_depth": 2}


def api_move_requests(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Requests to ``POST /v1/move``: ``{name, body | raw, content_type?}``."""

    def grid(position: dict[str, Any]) -> list[list[int]]:
        size = position["board_size"]
        rows = [[0] * size for _ in range(size)]
        for stone, row, col in position["moves"]:
            rows[row][col] = stone
        return rows

    requests: list[dict[str, Any]] = []

    # Moves: every 6th position that is not full, one brain each in turn.
    players: list[tuple[str, dict[str, Any] | None]] = [
        ("negamax", None),
        ("minimax", {"depth": 1}),
        ("negamax", {"evaluator": "pattern_open3", "depth": "2"}),
        ("alphabeta", {"depth": 2, "vcf_depth": 0}),
        ("quick", None),
        ("quick", {"depth": 1, "time_limit_s": 500}),
        ("threat", API_SMALL_THREAT),
        ("nested", None),
        ("nested", {"threats": {"opponent": {"threes": False}}}),
        ("nested", {"fallback": {"depth": 2}}),
        ("nested", {"fallback": None}),
    ]
    playable = [p for p in positions if len(p["moves"]) < p["board_size"] ** 2]
    for i, position in enumerate(playable[::6]):
        brain, overrides = players[i % len(players)]
        body: dict[str, Any] = {
            "board": {"size": position["board_size"], "grid": grid(position)},
            "side_to_move": 1 + len(position["moves"]) % 2,
            "brain": brain,
        }
        if overrides is not None:
            body["brain_overrides"] = overrides
        requests.append({"name": f"move {brain} on {position['id']}", "body": body})

    # One field changed at a time in a valid request.
    stones = [[0] * 9 for _ in range(9)]
    stones[4][4] = 1
    base = {
        "board": {"size": 9, "grid": stones},
        "side_to_move": 2,
        "brain": "negamax",
        "brain_overrides": {"depth": 1},
        "diagnostics": False,
    }

    def add(name: str, **changes: Any) -> None:
        requests.append({"name": name, "body": {**base, **changes}})

    def without(key: str) -> dict[str, Any]:
        return {k: v for k, v in base.items() if k != key}

    def board(**changes: Any) -> dict[str, Any]:
        return {**base["board"], **changes}

    def with_cell(value: Any) -> dict[str, Any]:
        rows = [list(row) for row in stones]
        rows[2][3] = value
        return board(grid=rows)

    for key in base:
        requests.append({"name": f"{key} missing", "body": without(key)})
    odd = [None, True, False, 0, 1, 2, 3, -1, 2.0, 2.5, "2", " 2 ", "2.0", "-1", "x", "", [], [1], {}, {"a": 1}]
    for value in odd:
        text = json.dumps(value)
        add(f"side_to_move {text}", side_to_move=value)
        add(f"diagnostics {text}", diagnostics=value) if value not in (True, 1, "x") else None
        add(f"brain {text}", brain=value)
        add(f"brain_overrides {text}", brain_overrides=value)
        add(f"board {text}", board=value)
        add(f"cell {text}", board=with_cell(value))
        add(f"grid {text}", board=board(grid=value))
        add(f"row {text}", board=board(grid=[value, *stones[1:]]))
        add(f"depth {text}", brain_overrides={"depth": value})
    for value in (
        *(None, True, False, 4, 5, 25, 26, -5, 9.0, 9.5, -1.5, "9", " 9 ", "9.0", "+9", "0_9", "9_", "-5", "-0", "9.5"),
        *("9e0", "nine", "", [], {}, 10**30, 1e30),
    ):
        text = json.dumps(value)
        add(f"size {text}, no grid", board={"size": value})
        if value not in (25, 5):  # a grid smaller or larger than the size: below
            add(f"size {text}", board=board(size=value))
    for value in (0.0, "off", "NO", "f", " off", "maybe"):
        add(f"diagnostics {json.dumps(value)}", diagnostics=value)
    add("board without size", board={"grid": [[0] * 15 for _ in range(15)]})
    add("board with position text", board=board(position="A1"))
    add("grid empty", board=board(grid=[]))
    add("grid too short", board=board(grid=stones[:8]))
    add("grid row too short", board=board(grid=[*stones[:8], [0] * 8]))
    add("grid too small for size", board=board(size=15))
    add("full board", board={"size": 5, "grid": [[1, 2, 1, 2, 1] for _ in range(5)]})
    won = [list(row) for row in stones]
    won[0][:5] = [1] * 5
    add("board already won", board=board(grid=won))
    add("many black stones", board=board(grid=[[1, 1, 1, *[0] * 6], *stones[1:]]))
    add("extra key", depth=4)
    add("several errors", side_to_move=7, brain=3, diagnostics="maybe", extra=None, board={"size": 4, "grid": [[5], 1]})
    add("side 0 on a full board", side_to_move=0, board={"size": 5, "grid": [[1] * 5] * 5})
    add("full board, unknown brain", brain="nope", board={"size": 5, "grid": [[1] * 5] * 5})
    add("side 0, unknown brain", side_to_move=0, brain="nope")

    # Brains and overrides.
    for brain in ("nope", "Negamax", "broken", "typeless", "mystery"):
        add(f"{brain} without overrides", brain=brain, brain_overrides=None)
        add(f"{brain} with overrides", brain=brain, brain_overrides={"depth": 1})
    for brain, overrides in (
        ("random", {"depth": 1}),
        ("negamax", {"zzz": 1}),
        ("negamax", {"type": "threat"}),
        ("negamax", {"type": "negamax"}),
        ("negamax", {"evaluator": "nope"}),
        ("negamax", {"evaluator": None}),
        ("negamax", {"depth": 11}),
        ("negamax", {"depth": 10**30}),
        ("negamax", {"depth.x": 1}),
        ("quick", {"opening_book": ""}),
        ("quick", {"opening_book": "/etc/passwd"}),
        ("quick", {"opening_book": None}),
        ("quick", {"opening_book": 3}),
        ("quick", {"opening_book": "book.json", "depth": 99}),
        ("quick", {"depth": 1, "opening_book": "book.json"}),
        ("quick", {"time_limit_s": 601}),
        ("quick", {"time_limit_s": None}),
        ("quick", {"time_limit_s": -1}),
        ("nested", {"fallback": {"opening_book": ""}}),
        ("nested", {"fallback": {"opening_book": "book.json"}}),
        ("nested", {"fallback": {"depth": None}}),
        ("nested", {"fallback": {"depth": 99}}),
        ("nested", {"fallback": {"zzz": 1}}),
        ("nested", {"fallback": 1}),
        ("nested", {"fallback": []}),
        ("nested", {"fallback": {}}),
        ("nested", {"threats": None}),
        ("nested", {"threats": {}}),
        ("nested", {"threats": {"own": None}}),
        ("nested", {"threats": {"own": {"zzz": True}}}),
        ("nested", {"threats": {"own": {"threes": "maybe"}}}),
        ("nested", {"pns_time_s": 0.05}),
        ("nested", {"opening_book": "book.json"}),
        # Settings only the server may choose: changed, repeated, invalid, several at once.
        ("quick", {"defence_policy": "adaptive"}),
        ("quick", {"defence_policy": "baseline"}),
        ("quick", {"defence_policy": "nope"}),
        ("quick", {"top_candidates": 5}),
        ("quick", {"top_candidates": "10"}),
        ("quick", {"top_candidates": 51}),
        ("quick", {"opening_book": "b", "top_candidates": 5, "defence_policy": "fixed", "depth": 1}),
        ("tuned", {"depth": 2}),
        ("tuned", {"defence_policy": "constrained", "top_candidates": 5, "opening_book": ""}),
        ("tuned", {"defence_policy": "baseline"}),
        ("tuned", {"top_candidates": 10}),
        ("nested", {"defence_policy": "adaptive"}),
        ("nested", {"top_candidates": 5}),
        ("nested", {"fallback": {"defence_policy": "fixed", "depth": 1}}),
        ("nested", {"fallback": {"top_candidates": 3}}),
        ("nested", {"fallback": {"top_candidates": 3, "depth": 99}}),
        ("guarded", {"fallback": {"depth": 2}}),
        ("guarded", {"fallback": None}),
        ("guarded", {"fallback": {"defence_policy": "fixed", "top_candidates": 7}}),
        ("guarded", {"fallback": {"defence_policy": "baseline"}}),
        (
            "guarded",
            {
                "fallback": {"opening_book": "b", "top_candidates": 10, "defence_policy": "baseline"},
                "defence_policy": "baseline",
            },
        ),
        ("threat", {**API_SMALL_THREAT, "defence_policy": "constrained"}),
        ("threat", {**API_SMALL_THREAT, "fallback": {"top_candidates": 9}}),
        ("negamax", {"defence_policy": "baseline"}),
    ):
        add(f"{brain} overrides {json.dumps(overrides)}", brain=brain, brain_overrides=overrides)

    # The body itself.
    valid = json.dumps(base, separators=(",", ":"))
    for name, raw, content_type in (
        ("empty body", "", "application/json"),
        ("blank body", " ", "application/json"),
        ("not JSON", "{", "application/json"),
        ("JSON with trailing text", valid + "x", "application/json"),
        ("null", "null", "application/json"),
        ("list", "[1]", "application/json"),
        ("text", '"x"', "application/json"),
        ("empty object", "{}", "application/json"),
        ("charset", valid, "application/json; charset=utf-8"),
        ("JSON suffix", valid, "application/vnd.gomoku+json"),
        ("upper-case type", valid, "Application/JSON"),
        ("plain text type", valid, "text/plain"),
        ("form type", valid, "application/x-www-form-urlencoded"),
        ("no type", valid, None),
        # As text, because the errors follow the request's key order and the fixture file sorts keys.
        ("extra keys around the fields", '{"zeta":1,' + valid[1:-1] + ',"alpha":2}', "application/json"),
        ("duplicate key", '{"side_to_move":0,' + valid[1:], "application/json"),
    ):
        requests.append({"name": f"body: {name}", "raw": raw, "content_type": content_type})
    return requests


def api_reply(status: int, content_type: str, text: str) -> Any:
    """The reply as the fixture keeps it: validation errors reduced to ``type`` and ``loc``, no message texts."""
    if not content_type.startswith("application/json"):
        return None  # FastAPI's plain-text 500
    reply = json.loads(text)
    detail = reply.get("detail")
    if status == 422 and isinstance(detail, list):
        return {"detail": [{"loc": e["loc"], "type": e["type"]} for e in detail]}
    if isinstance(detail, dict):
        detail.pop("message", None)
    return reply


def api_move_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Replies of Python's ``POST /v1/move`` under ``API_CONFIG``."""
    import logging

    from fastapi.testclient import TestClient
    from gomoku_fastapi import deps
    from gomoku_fastapi.main import create_app

    logging.disable(logging.CRITICAL)
    rows = []
    with built_in_settings():
        Path(os.environ["GOMOKU_CONFIG"]).write_text(API_CONFIG, encoding="utf-8")
        deps.reset_settings_cache()
        client = TestClient(create_app(), raise_server_exceptions=False)
        for request in api_move_requests(positions):
            headers = {"content-type": "application/json"}
            if "raw" in request:
                content = request["raw"]
                headers = {} if request["content_type"] is None else {"content-type": request["content_type"]}
            else:
                content = json.dumps(request["body"])
            response = client.post("/v1/move", content=content.encode(), headers=headers)
            reply = api_reply(response.status_code, response.headers.get("content-type", ""), response.text)
            rows.append({**request, "status": response.status_code, "reply": reply})
        deps.reset_settings_cache()
    logging.disable(logging.NOTSET)
    return rows


API_BRAINS_CONFIG = (
    API_CONFIG
    + """
[brains.timed]
type = "alphabeta"
time_limit_s = 2.5
opening_book = ""

[brains.plain_threat]
type = "threat"
depth = 6
time_limit_s = 3

[brains.timed_threat]
type = "threat"
pns_time_s = 30
threat_search = "vct"

[brains.timed_threat.threats.defence]
counter_threes = false

[brains.timed_threat.threats.forks]
split = true

[brains.timed_threat.fallback]
depth = 3
time_limit_s = 60

[brains.anything]
type = "random"
"""
)
"""``gomoku.toml`` of the ``api_brains.json`` server; each case replaces the time cap of 600 s."""


def api_brains_fixture() -> list[dict[str, Any]]:
    """Replies of Python's ``GET /v1/brains`` and ``GET /v1/brains/{name}/settings``.

    ``text`` is the body as sent: its key order is the order of the fields
    in the frontend's settings form, and the fixture file sorts keys.
    """
    import logging
    import tomllib

    from fastapi.testclient import TestClient
    from gomoku_brain import BRAINS
    from gomoku_fastapi import deps
    from gomoku_fastapi.main import create_app

    logging.disable(logging.CRITICAL)
    aliases = tomllib.loads(API_BRAINS_CONFIG)["brains"]
    names = sorted({*BRAINS, *aliases, "no_such_brain", "Threat"})
    rows = []
    with built_in_settings():
        for cap in (0, 0.05, 10):
            config = API_BRAINS_CONFIG.replace("max_time_limit_s = 600", f"max_time_limit_s = {cap}")
            Path(os.environ["GOMOKU_CONFIG"]).write_text(config, encoding="utf-8")
            deps.reset_settings_cache()
            client = TestClient(create_app(), raise_server_exceptions=False)
            for path in ("/v1/brains", *(f"/v1/brains/{name}/settings" for name in names)):
                response = client.get(path)
                rows.append({"cap": cap, "path": path, "status": response.status_code, "text": response.text})
        deps.reset_settings_cache()
    logging.disable(logging.NOTSET)
    return rows


API_LIMIT_TEXTS = (
    *("5/minute", "5 / minute", "10 per minute", "10 PER Minute", "1/second", "7/hour", "7/day", "2/month", "1/year"),
    *("10/2 minutes", "10/2minute", "10 per 2 hours", "5/minutes", "5/minute; 100/hour", "5/minute,100/hour"),
    *("5/minute|100/hour", "5/minute;", ";5/minute", "05/minute", "0/minute", "5/0 minutes", " 5/minute ", "5/minute 7/hour"),
    *("abc", " ", "minute", "/minute", "5", "5/", "5/fortnight", "-5/minute", "1.5/minute", "5/min", "5 minute"),
)
"""Rate limits as ``[api]`` may write them; the empty text turns a limit off."""


def api_service_scenarios(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """``{name, api, requests}``: requests sent in order to a new server with the ``[api]`` table ``api``."""
    off = {"rate_limit_default": "", "rate_limit_compute": ""}
    empty_board = {"board": {"size": 5}, "side_to_move": 1}
    move = {**empty_board, "brain": "negamax", "brain_overrides": {"depth": 1}}

    def get(path: str, **headers: str) -> dict[str, Any]:
        return {"method": "GET", "path": path, "headers": {k.replace("_", "-"): v for k, v in headers.items()}}

    def post(path: str, body: Any, **headers: str) -> dict[str, Any]:
        return {**get(path, **headers), "method": "POST", "body": body}

    scenarios: list[dict[str, Any]] = []

    def add(name: str, api: dict[str, Any], *requests: dict[str, Any]) -> None:
        scenarios.append({"name": name, "api": api, "requests": list(requests)})

    limited = {"rate_limit_default": "3/minute", "rate_limit_compute": "2/minute"}
    paths = ("/healthz", "/versions", "/v1", "/v1/brains", "/v1/openapi.json", "/v1/brains/negamax/settings")
    for path in paths:
        # One path at its limit leaves the others alone.
        other = "/versions" if path == "/healthz" else "/healthz"
        add(f"default limit of {path}", {"rate_limit_default": "1/minute"}, *[get(path)] * 2, get(other))
    add("no limit on unknown paths", limited, *[get("/v1/nope")] * 5, *[get("/nope")] * 5, *[get("/v9")] * 5)
    add("no limit on wrong methods", limited, *[get("/v1/move")] * 5, *[get("/v1/evaluate")] * 5)
    add("default limit of /v1/evaluate", limited, *[post("/v1/evaluate", empty_board)] * 4)
    add("invalid requests count", limited, *[post("/v1/evaluate", {})] * 4, *[post("/v1/move", {})] * 4)
    add("move limit", limited, *[post("/v1/move", move)] * 4, get("/healthz"))
    roomy = {**limited, "rate_limit_default": "9/minute"}
    add("invalid moves skip the move limit", roomy, *[post("/v1/move", {})] * 3, *[post("/v1/move", move)] * 3)
    unknown = {**move, "brain": "no_such_brain"}
    add("unknown brains count as moves", roomy, *[post("/v1/move", unknown)] * 3, post("/v1/move", {}))
    empty_side = {**move, "side_to_move": 0}
    add("side 0 counts as a move", roomy, *[post("/v1/move", empty_side)] * 3)
    add("limits off", off, *[get("/healthz")] * 5, *[post("/v1/move", move)] * 5)
    add("only the move limit", {**limited, "rate_limit_default": ""}, *[post("/v1/move", move)] * 3)
    add("only the default limit", {**limited, "rate_limit_compute": ""}, *[post("/v1/move", move)] * 4)
    add("the second limit is lower", {"rate_limit_default": "4/minute; 2/hour"}, *[get("/healthz")] * 3)
    add("the first limit is lower", {"rate_limit_default": "2/minute; 4/hour"}, *[get("/healthz")] * 6)
    add("a limit of 0", {"rate_limit_default": "0/minute"}, get("/healthz"))

    versions = ("/versions", "/v1", "/v1/", "/v1/nope", "/nope", "/v0", "/v01", "/v10/brains", "/v1x", "/v9", "/v9/", "/V9")
    add("versions", off, *map(get, versions), post("/v9/move", move), post("/v1/move", {}), get("/v1/openapi.json"))

    listed, foreign = "http://localhost:5173", "http://elsewhere.test"
    preflight = {
        "access_control_request_method": "POST",
        "access_control_request_headers": "content-type,x-request-id",
    }

    def options(path: str, **headers: str) -> dict[str, Any]:
        return {**get(path, **headers), "method": "OPTIONS"}

    for name, origins in (("off", []), ("listed", [listed, "https://gomoku.test"]), ("any", ["*"])):
        add(
            f"CORS {name}",
            {"cors_origins": origins, "rate_limit_default": "3/minute"},
            get("/v1/brains/random/settings"),
            get("/v1/brains/random/settings", origin=listed),
            get("/v1/brains/random/settings", origin=foreign),
            get("/v1/brains/random/settings", origin=listed),
            get("/healthz", origin=listed, cookie="a=b"),
            get("/v9", origin=listed),
            post("/v1/move", {}, origin=listed),
            *[options("/v1/evaluate", origin=listed, **preflight)] * 5,
            options("/v1/evaluate", origin=foreign, **preflight),
            post("/v1/evaluate", empty_board, origin=listed),
        )

    evaluations: list[dict[str, Any]] = []
    for position in positions[::4]:
        size = position["board_size"]
        rows = [[0] * size for _ in range(size)]
        for stone, row, col in position["moves"]:
            rows[row][col] = stone
        for side in (1, 2):
            evaluations.append(post("/v1/evaluate", {"board": {"size": size, "grid": rows}, "side_to_move": side}))
    add("evaluations", off, *evaluations)
    board = {"size": 5}
    full = {"size": 5, "grid": [[1, 2, 1, 2, 1]] * 5}
    invalid = (
        *({}, [], None, {"board": board}, {"side_to_move": 1}, {**empty_board, "side_to_move": 0}),
        *({**empty_board, "side_to_move": 3}, {**empty_board, "side_to_move": "2"}, {**empty_board, "side_to_move": True}),
        *({**empty_board, "brain": "negamax"}, {**empty_board, "zeta": 1}, {"board": 1, "side_to_move": None}),
        *({"board": {}, "side_to_move": 1}, {"board": {"size": 4}, "side_to_move": 7}, {"board": full, "side_to_move": 1}),
        *({"board": full, "side_to_move": 0}, {"board": {"size": 5, "grid": [[9]]}, "side_to_move": 1}),
    )
    add("invalid evaluations", off, *(post("/v1/evaluate", body) for body in invalid))
    return scenarios


def api_service_fixture(positions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Replies of Python's REST API to :func:`api_service_scenarios`, with the headers that clients read."""
    import logging

    from fastapi.testclient import TestClient
    from gomoku_fastapi import deps, limits
    from gomoku_fastapi.main import create_app

    logging.disable(logging.CRITICAL)
    kept = ("api-version", "retry-after", "deprecation", "sunset", "link", "vary")
    scenarios = api_service_scenarios(positions)
    with built_in_settings():
        for scenario in scenarios:
            # JSON strings, lists and numbers are TOML too.
            api = "".join(f"{key} = {json.dumps(value)}\n" for key, value in scenario["api"].items())
            Path(os.environ["GOMOKU_CONFIG"]).write_text(f"[api]\nlogfire_console = false\n{api}", encoding="utf-8")
            deps.reset_settings_cache()
            limits.limiter.reset()
            client = TestClient(create_app(), raise_server_exceptions=False)
            rows = []
            for request in scenario["requests"]:
                headers = dict(request["headers"])
                content = None
                if "body" in request:
                    headers["content-type"] = "application/json"
                    content = json.dumps(request["body"]).encode()
                response = client.request(
                    request["method"], request["path"], headers=headers, content=content, follow_redirects=False
                )
                reply_headers = {
                    k: v for k, v in response.headers.items() if k in kept or k.startswith("access-control-")
                }
                reply = api_reply(response.status_code, response.headers.get("content-type", ""), response.text)
                row = {**request, "status": response.status_code, "reply_headers": reply_headers, "reply": reply}
                rows.append(row)
            scenario["requests"] = rows
        deps.reset_settings_cache()
        limits.limiter.reset()
    logging.disable(logging.NOTSET)
    return scenarios


def api_limit_texts() -> list[dict[str, Any]]:
    """Each of ``API_LIMIT_TEXTS`` with the limits Python reads in it, ``None`` where it fails."""
    import limits

    def read(text: str) -> list[str] | None:
        try:
            return [str(limit) for limit in limits.parse_many(text)]
        except ValueError:
            return None

    return [{"text": text, "limits": read(text)} for text in API_LIMIT_TEXTS]


def export_engine_fixtures(out: Path) -> None:
    """Write every fixture except the REST API's and ``review.json``."""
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
    write_json_rows(out / "ordering.json", "positions", ordering_fixture(positions))
    write_json_rows(out / "symmetry.json", "cases", symmetry_fixture(positions))
    write_json_rows(out / "opening.json", "cases", opening_fixture(positions))
    write_json_rows(out / "quiescence.json", "positions", quiescence_fixture(positions))
    write_json_rows(out / "alphabeta.json", "cases", alphabeta_fixture(positions))
    write_json_rows(out / "alphabeta_settings.json", "cases", alphabeta_settings_fixture())
    alphabeta_games = alphabeta_games_fixture()
    write_json_rows(out / "alphabeta_games.json", "games", alphabeta_games)
    write_json_rows(out / "alphabeta_timeout.json", "cases", alphabeta_timeout_fixture(positions))
    threat_positions = positions + game_prefixes(alphabeta_games)
    write_json_rows(
        out / "threats.json", "positions", threats_fixture(threat_positions), {"threat_spaces": threat_spaces()}
    )
    write_json_rows(
        out / "threat_search.json",
        "positions",
        threat_search_fixture(threat_positions),
        {"spaces": threat_search_spaces()},
    )
    write_json_rows(out / "pns.json", "positions", pns_fixture(threat_positions), {"spaces": pns_spaces()})
    defence_rows = defence_fixture(threat_positions)
    write_json_rows(out / "defence.json", "positions", defence_rows)
    write_json_rows(out / "alphabeta_defence.json", "positions", alphabeta_defence_fixture(defence_rows))
    write_json_rows(out / "threat_settings.json", "cases", threat_settings_fixture())
    threat_rows = threat_fixture(threat_positions, defence_rows)
    write_json_rows(out / "threat.json", "positions", threat_rows, {"plans": threat_plans()})
    threat_timeout_rows = threat_timeout_fixture(threat_positions)
    write_json_rows(out / "threat_timeout.json", "positions", threat_timeout_rows, {"plans": threat_plans()})
    write_json_rows(out / "threat_games.json", "games", threat_games_fixture())
    vcf_plans = {"plans": alphabeta_vcf_plans()}
    vcf_rows = alphabeta_vcf_fixture(threat_positions, defence_rows)
    write_json_rows(out / "alphabeta_vcf.json", "positions", vcf_rows, vcf_plans)
    vcf_timeout_rows = alphabeta_vcf_timeout_fixture(threat_positions, defence_rows)
    write_json_rows(
        out / "alphabeta_vcf_timeout.json", "positions", vcf_timeout_rows, {"plans": alphabeta_vcf_timeout_plans()}
    )
    write_json_rows(out / "alphabeta_vcf_games.json", "games", alphabeta_vcf_games_fixture())
    write_json_rows(out / "match_summary.json", "cases", match_summary_fixture())
    write_json_rows(
        out / "decision_paths.json",
        "positions",
        decision_paths_fixture(positions, threat_rows, threat_timeout_rows, vcf_rows, vcf_timeout_rows),
        {"plans": decision_path_plans()},
    )


def write_search_timeout(out: Path) -> None:
    """Write ``search_timeout.json``, from the commit that gave both brains a time limit (#146)."""
    rows = search_timeout_fixture(brain_positions())
    write_json_rows(out / "search_timeout.json", "cases", rows, {"schemas": search_schemas()})


def write_review(out: Path) -> None:
    """Write ``review.json``, which has a reference commit of its own."""
    with built_in_settings():
        write_json_rows(out / "review.json", "cases", review_fixture(), {"escalations": review_escalations()})


def write_manifest(path: Path, pins: dict[str, str]) -> None:
    write_json(
        path,
        {
            "generator_version": GENERATOR_VERSION,
            "playouts": [
                {"seed": seed, "board_size": size, "win_length": w, "games": 20} for seed, size, w in PLAYOUTS
            ],
            **pins,
            "reference_repository": "https://github.com/dominik-skorka/gomoku",
        },
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help="fixture directory (default: %(default)s)")
    parser.add_argument(
        "--update-reference",
        action="store_true",
        help="accept a Python checkout at a different commit than manifest.json (regeneration issues only)",
    )
    only = parser.add_mutually_exclusive_group()
    only.add_argument(
        "--only-api",
        action="store_true",
        help="write only the REST API's fixtures and the manifest (seconds instead of most of an hour)",
    )
    only.add_argument(
        "--only-review",
        action="store_true",
        help="write only review.json and the manifest, from a checkout at the manifest's review_reference_commit",
    )
    only.add_argument(
        "--only-search-timeout",
        action="store_true",
        help="write only search_timeout.json and the manifest, from the manifest's search_timeout_reference_commit",
    )
    args = parser.parse_args()
    out: Path = args.out

    checkout = python_checkout()
    commit = head_commit(checkout)
    manifest_path = out / "manifest.json"
    # The pins come from the target directory, else from the committed fixtures.
    pin_source = manifest_path if manifest_path.exists() else DEFAULT_OUT / "manifest.json"
    # A manifest from before #81 has no pin for review.json; the committed one has.
    committed = json.loads((DEFAULT_OUT / "manifest.json").read_text(encoding="utf-8"))
    manifest = committed | json.loads(pin_source.read_text(encoding="utf-8"))
    pin_names = ("reference_commit", "review_reference_commit", "search_timeout_reference_commit")
    pins = {key: manifest[key] for key in pin_names}
    pin = pin_names[1 if args.only_review else 2 if args.only_search_timeout else 0]
    if not args.update_reference:
        pinned = pins[pin]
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

    pins[pin] = commit

    if args.only_review:
        write_review(out)
        write_manifest(manifest_path, pins)
        print(f"review.json written to {out} from {commit}")
        return 0

    if args.only_search_timeout:
        write_search_timeout(out)
        write_manifest(manifest_path, pins)
        print(f"search_timeout.json written to {out} from {commit}")
        return 0

    if not args.only_api:
        export_engine_fixtures(out)
    positions = brain_positions()
    api_rows = api_move_fixture(positions)
    write_json_rows(out / "api_move.json", "cases", api_rows, {"config": API_CONFIG})
    write_json_rows(out / "api_brains.json", "cases", api_brains_fixture(), {"config": API_BRAINS_CONFIG})
    service_rows = api_service_fixture(positions)
    write_json_rows(out / "api_service.json", "scenarios", service_rows, {"limit_texts": api_limit_texts()})
    write_manifest(manifest_path, pins)
    print(f"Fixtures written to {out} from {commit}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

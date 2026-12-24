#!/usr/bin/env python3
"""Compares how much work the searches of two checkouts do.

    python3 tools/speed/speed.py [--limit 5] BASE HEAD

Builds the benchmarks in both folders and counts their instructions with
callgrind (part of valgrind). Instruction counts hardly vary between runs, times
do; the times in the report are for information. Prints a Markdown report and
fails when the head needs more than `--limit` percent more instructions for the
same results.
"""

import argparse
import json
import math
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

# The examples of gomoku-brain to run, and arguments for a short run.
BENCHMARKS = {
    "threat_bench": ["20", "1"],
    "alphabeta_bench": ["4", "defaults"],
}
SOURCES = "crates/gomoku-brain/examples"
TIMED_RUNS = 3
TIMEOUT_S = 600


@dataclass(frozen=True)
class Measurement:
    instructions: int
    checksum: str
    seconds: float


def only_match(pattern: str, output: str) -> str:
    found = re.findall(pattern, output, re.MULTILINE)
    if len(found) != 1:
        sys.exit(f"expected one match of {pattern!r} in this output:\n{output}")
    return found[0]


def checksum(output: str) -> str:
    return only_match(r"checksum ([0-9a-f]{16})$", output)


def instructions(output: str) -> int:
    return int(only_match(r"^==\d+== Collected : (\d+)$", output))


def seconds(output: str) -> float:
    """The time that the benchmark measured itself, without its set-up."""
    return float(only_match(r"(?:best of \d+: | in )(\d+\.\d+) s\b", output))


def execute(command: list[str], folder: Path) -> str:
    """The output of a command, stdout and stderr. Ends the script if it fails."""
    done = subprocess.run(
        command,
        cwd=folder,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        timeout=TIMEOUT_S,
    )
    if done.returncode != 0:
        sys.exit(f"{' '.join(command)} in {folder} failed:\n{done.stdout}")
    return done.stdout


def code(source: Path) -> list[str]:
    """The lines of a program that are not comments."""
    lines = source.read_text(encoding="utf-8").splitlines()
    return [line for line in lines if not line.lstrip().startswith("//")]


def same_benchmark(name: str, base: Path, head: Path) -> bool:
    """Whether both folders have the same program, so that it does the same
    work in both."""
    old, new = (folder / SOURCES / f"{name}.rs" for folder in (base, head))
    return old.exists() and code(old) == code(new)


def executable(messages: str, name: str) -> str:
    """The program that cargo built, from its `--message-format=json` output:
    settings outside the checkout can move the target folder."""
    for line in messages.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == name:
            return message["executable"]
    sys.exit(f"cargo did not name the program {name}")


def build(name: str, folder: Path) -> list[str]:
    """Builds a benchmark. Returns the command to run it."""
    command = ["cargo", "build", "--quiet", "--release", "--locked", "--message-format=json"]
    messages = execute([*command, "-p", "gomoku-brain", "--example", name], folder)
    return [executable(messages, name), *BENCHMARKS[name]]


def measure(commands: list[list[str]], folder: Path) -> list[Measurement]:
    """One measurement for each command. Other programs do not change
    instruction counts, so those run at the same time. The timed runs take turns."""
    callgrind = ["valgrind", "--tool=callgrind", f"--callgrind-out-file={os.devnull}"]
    with ThreadPoolExecutor(os.cpu_count()) as pool:
        counted = list(pool.map(lambda command: execute([*callgrind, *command], folder), commands))
    best = [float("inf")] * len(commands)
    for _ in range(TIMED_RUNS):
        for index, command in enumerate(commands):
            best[index] = min(best[index], seconds(execute(command, folder)))
    return [
        Measurement(instructions(output), checksum(output), time)
        for output, time in zip(counted, best, strict=True)
    ]


def verdict(base: Measurement | None, head: Measurement, limit: float) -> tuple[str, str]:
    """The change in percent and what it means."""
    if base is None:
        return "", "Not comparable: the benchmark changed"
    change = 100 * (head.instructions - base.instructions) / base.instructions
    text = f"{change:+.2f}%"
    if change > limit and text == f"{limit:+.2f}%":
        text = f"just over {text}"
    if base.checksum != head.checksum:
        return text, "Warning: other results"
    return text, "FAIL" if change > limit else "Pass"


def report(
    results: dict[str, tuple[Measurement | None, Measurement]], limit: float
) -> tuple[str, bool]:
    """The report, and whether no benchmark failed."""
    out = [
        "### Work of the searches",
        "",
        "| Benchmark | Instructions, base | Head | Change | Result | Time, base | Head |",
        "|---|---|---|---|---|---|---|",
    ]
    verdicts = []
    for name, (base, head) in results.items():
        change, result = verdict(base, head, limit)
        verdicts.append(result)
        old = (f"{base.instructions:,}", f"{base.seconds:.3f} s") if base else ("", "")
        out.append(
            f"| `{name}` | {old[0]} | {head.instructions:,} | {change} | {result} "
            f"| {old[1]} | {head.seconds:.3f} s |"
        )
    out += ["", "| Benchmark | Checksum of the results, base | Head |", "|---|---|---|"]
    for name, (base, head) in results.items():
        out.append(f"| `{name}` | {f'`{base.checksum}`' if base else ''} | `{head.checksum}` |")
    out += ["", f"Limit: {limit:g}% more instructions for the same results. The times are not checked."]
    failed = "FAIL" in verdicts
    if failed:
        out.append(
            "The searches do more work and find the same. Make the change cheaper, "
            "or say in the pull request why the work is worth it."
        )
    if any(result.startswith("Warning") for result in verdicts):
        out.append(
            "The searches themselves changed (other moves or, for `alphabeta_bench`, "
            "other node counts), so their instructions cannot be compared directly."
        )
    return "\n".join(out), not failed


def percent(text: str) -> float:
    value = float(text)
    if not (math.isfinite(value) and value >= 0):
        raise argparse.ArgumentTypeError(f"{text} is not a percentage of 0 or more")
    return value


def checkouts(base: Path, head: Path) -> tuple[Path, Path]:
    base, head = base.resolve(), head.resolve()
    for folder in (base, head):
        if not (folder / "crates/gomoku-brain/Cargo.toml").exists():
            sys.exit(f"{folder} is not a checkout of this repository")
    if base == head:
        sys.exit("base and head are the same folder")
    return base, head


def main() -> None:
    parser = argparse.ArgumentParser(description="Compares the work of the searches.")
    parser.add_argument("--limit", type=percent, default=5.0)
    parser.add_argument("base", type=Path)
    parser.add_argument("head", type=Path)
    options = parser.parse_args()
    base, head = checkouts(options.base, options.head)

    comparable = [name for name in BENCHMARKS if same_benchmark(name, base, head)]
    runs = [(name, base) for name in comparable] + [(name, head) for name in BENCHMARKS]
    commands = [build(name, folder) for name, folder in runs]
    if len({command[0] for command in commands}) != len(runs):
        sys.exit("both checkouts build into the same folder; unset CARGO_TARGET_DIR")
    measured = dict(zip(runs, measure(commands, head), strict=True))
    results = {name: (measured.get((name, base)), measured[name, head]) for name in BENCHMARKS}
    text, good = report(results, options.limit)
    print(text)
    sys.exit(not good)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Mutation tests in two passes, with cargo-mutants.

    python3 tools/mutants/mutants.py run --output mutants/0 [--minutes N] -- ARGS
    python3 tools/mutants/mutants.py summary [--shards N] [--diff] mutants

`run` changes the code in one place at a time, in this working tree, and runs
the tests. ARGS choose the changes, as for `cargo mutants`: `--in-diff FILE`,
`--file GLOB`, `--shard 0/4`. The first pass runs the fast tests of the changed
crate. The second one tries the changes that nobody noticed again, with every
test of the workspace. Documentation examples are not run: nextest cannot.

`summary` prints one Markdown table of all runs in a folder. It fails when a
change is unnoticed or was not tried, or when there was nothing to change. With
`--diff` that is fine: a diff may hold no such code.
"""

import argparse
import json
import resource
import signal
import subprocess
import sys
import time
from collections import Counter
from os import environ
from pathlib import Path

FAST, ALL = "fast", "all"
# In .config/nextest.toml.
FAST_PROFILE, ALL_PROFILE = "mutants", "mutants-all"
# Bytes of address space for one process. As many tests as the machine has cores
# run at once, and a change can make all of them take memory without end.
MEMORY = 2 * 1024**3
# What a run leaves in its folder when it ends: "finished", "cut off" or
# "failed". Without the file the run itself was stopped.
STATE = "state"


def names(folder: Path, result: str) -> list[str]:
    """The changes with this result in one pass, as cargo-mutants names them."""
    path = folder / "mutants.out" / f"{result}.txt"
    return path.read_text(encoding="utf-8").splitlines() if path.exists() else []


def planned(folder: Path) -> list[str]:
    path = folder / "mutants.out" / "mutants.json"
    if not path.exists():
        return []
    return [mutant["name"] for mutant in json.loads(path.read_text(encoding="utf-8"))]


def limit_memory() -> None:
    """A changed loop may never end and take memory all the time."""
    resource.setrlimit(resource.RLIMIT_AS, (MEMORY, MEMORY))


def execute(command: list[str], profile: str, deadline: float, good: tuple[int, ...]) -> str:
    """Runs one command until the deadline. Returns the state it ended in."""
    process = subprocess.Popen(
        command, env={**environ, "NEXTEST_PROFILE": profile}, preexec_fn=limit_memory
    )
    try:
        code = process.wait(timeout=max(deadline - time.monotonic(), 0))
    except subprocess.TimeoutExpired:
        # An interrupted cargo-mutants puts the changed file back.
        process.send_signal(signal.SIGINT)
        process.wait()
        return "cut off"
    return "finished" if code in good else "failed"


def cargo_mutants(folder: Path, profile: str, args: list[str], deadline: float) -> str:
    command = ["cargo", "mutants", "--in-place", "--test-tool", "nextest"]
    # 2: a change was not noticed, 3: a test ran too long. Others, such as
    # tests that fail without any change, are errors.
    return execute([*command, "--output", str(folder), *args], profile, deadline, (0, 2, 3))


def second_pass(missed: list[str], folder: Path, deadline: float) -> str:
    """Tries the changes again with all tests. cargo-mutants would measure the
    unchanged code with the tests of the changed crate only, and its time limit
    would be far too short, so this function measures all tests itself."""
    start = time.monotonic()
    state = execute(["cargo", "nextest", "run", "--workspace"], ALL_PROFILE, deadline, (0,))
    if state != "finished":
        return state
    limit = str(max(60, round(3 * (time.monotonic() - start))))
    skip_all_but(missed, folder)
    args = ["--iterate", "--test-workspace", "true", "--baseline", "skip", "--timeout", limit]
    return cargo_mutants(folder, ALL_PROFILE, args, deadline)


def all_but(chosen: list[str], listing: str) -> list[str]:
    every = set(listing.splitlines())
    if unknown := set(chosen) - every:
        sys.exit(f"cargo mutants --list does not name these changes: {sorted(unknown)}")
    return sorted(every - set(chosen))


def skip_all_but(chosen: list[str], folder: Path) -> None:
    """Make `--iterate` try only `chosen`: it skips what an earlier run in the
    folder has caught. (`--re` cannot choose them, because cargo-mutants 27.1.0
    does not apply it to deleted struct fields.)"""
    command = ["cargo", "mutants", "--list", "--no-config", "--colors", "never"]
    listing = subprocess.run(command, check=True, capture_output=True, text=True).stdout
    caught = all_but(chosen, listing)
    earlier = folder / "mutants.out"
    earlier.mkdir(parents=True)
    (earlier / "caught.txt").write_text("".join(f"{name}\n" for name in caught), encoding="utf-8")


def run(output: Path, minutes: float, args: list[str]) -> str:
    deadline = time.monotonic() + 60 * minutes
    output.mkdir(parents=True)
    fast = output / FAST
    fast.mkdir()
    state = cargo_mutants(fast, FAST_PROFILE, args, deadline)
    missed = names(fast, "missed")
    if state == "finished" and missed:
        state = second_pass(missed, output / ALL, deadline)
    (output / STATE).write_text(state, encoding="utf-8")
    return state


def results(folder: Path) -> dict[str, str]:
    """The result of each change of one run: "noticed", "unnoticed",
    "does not compile" or "not finished"."""
    found = dict.fromkeys(planned(folder / FAST), "not finished")
    found |= dict.fromkeys(names(folder / FAST, "unviable"), "does not compile")
    for result in ("caught", "timeout"):
        found |= dict.fromkeys(names(folder / FAST, result), "noticed")
    # When the second pass was cut off early, its folder still holds the list
    # that `skip_all_but` wrote.
    tried_again = set(names(folder / FAST, "missed"))
    for result, meaning in (("caught", "noticed"), ("timeout", "noticed"), ("missed", "unnoticed")):
        found |= dict.fromkeys(tried_again.intersection(names(folder / ALL, result)), meaning)
    return found


def summary(folder: Path, shards: int, diff: bool = False) -> tuple[str, bool]:
    """The report, and whether every change was tried and noticed."""
    runs = sorted(path for path in folder.glob("*") if path.is_dir())
    states = Counter(
        path.read_text(encoding="utf-8") if (path := run / STATE).exists() else "lost"
        for run in runs
    )
    states["lost"] += max(shards - len(runs), 0)
    found: dict[str, str] = {}
    for one in runs:
        found |= results(one)
    unnoticed, unfinished = (
        sorted(name for name, result in found.items() if result == wanted)
        for wanted in ("unnoticed", "not finished")
    )

    kinds = ("noticed", "unnoticed", "not finished", "does not compile")
    files: dict[str, Counter[str]] = {}
    for name, result in found.items():
        files.setdefault(name.split(":")[0], Counter())[result] += 1
    out = ["### Mutation tests", ""]
    nothing = not found and states["finished"] == len(runs) == shards
    if nothing and diff:
        out.append("The changed lines hold no code that could be mutated.")
    elif nothing:
        out.append("**Nothing was tried:** no file with code to change was found. Check the names.")
    elif found:
        out += ["| File | Noticed | Unnoticed | Not finished | Does not compile |"]
        out += ["|---|---|---|---|---|"]
        total = sum(files.values(), Counter())
        for file, counts in [*sorted(files.items()), ("**All**", total)]:
            out.append(f"| {file} | " + " | ".join(str(counts[kind]) for kind in kinds) + " |")
    if unnoticed:
        out += ["", "No test of the workspace notices these changes (documentation examples were not run):", "", "```"]
        out += [*unnoticed, "```"]
        out += ["Add a test, or an entry with a reason to `.cargo/mutants.toml`."]
    problems = {
        "cut off": "stopped at the time limit",
        "failed": "failed (see the log)",
        "lost": "ended without a result (see the log)",
    }
    incomplete = [f"{states[key]} {text}" for key, text in problems.items() if states[key]]
    if unfinished or incomplete:
        runs_text = f" Of {max(shards, len(runs))} runs: {', '.join(incomplete)}." if incomplete else ""
        out += ["", f"**Incomplete:** {len(unfinished)} known changes were not finished.{runs_text}"]
    return "\n".join(out), not (unnoticed or unfinished or incomplete or (nothing and not diff))


def main() -> None:
    parser = argparse.ArgumentParser(description="Mutation tests in two passes.")
    commands = parser.add_subparsers(dest="command", required=True)
    run_parser = commands.add_parser("run")
    run_parser.add_argument("--output", type=Path, required=True)
    run_parser.add_argument("--minutes", type=float, default=24 * 60)
    run_parser.add_argument("args", nargs="*")
    summary_parser = commands.add_parser("summary")
    summary_parser.add_argument("--shards", type=int, default=1)
    summary_parser.add_argument("--diff", action="store_true")
    summary_parser.add_argument("folder", type=Path)
    options = parser.parse_args()
    if options.command == "run":
        state = run(options.output, options.minutes, options.args)
        print(f"mutation tests: {state}")
        sys.exit(state == "failed")
    text, good = summary(options.folder, options.shards, options.diff)
    print(text)
    sys.exit(not good)


if __name__ == "__main__":
    main()

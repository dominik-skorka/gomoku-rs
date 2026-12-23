#!/usr/bin/env python3
"""Markdown summary of a coverage report, without the test code in `src/`.

    cargo llvm-cov report --lcov --output-path lcov.info
    python3 tools/coverage/summary.py lcov.info

Prints the line coverage of each crate, the files with the most uncovered
lines and the test files that the `coverage` profile of nextest leaves out.
Coverage tools count the unit tests inside `src/` as code; they nearly always
run, so they would make the numbers look better. This script drops every item
marked `#[cfg(test)]`. It relies on the layout that rustfmt produces.
"""

import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORST_FILES = 10


def test_lines(source: str) -> tuple[set[int], list[str]]:
    """Line numbers of the `#[cfg(test)]` items, and the test modules that
    are files of their own (`mod name;`)."""
    lines = source.splitlines()
    dropped: set[int] = set()
    modules = []
    for start, line in enumerate(lines):
        if line.strip() != "#[cfg(test)]":
            continue
        indent = line[: line.index("#")]
        item = start + 1
        while lines[item].lstrip().startswith(("#[", "//")):
            item += 1
        end = item
        # A field or `mod name;` is one line, anything else ends with the
        # closing brace at its own indentation.
        if not lines[item].endswith((";", ",", "}")):
            while lines[end] != indent + "}":
                end += 1
        if module := re.fullmatch(r"\s*(?:pub(?:\(\w+\))? )?mod (\w+);", lines[item]):
            modules.append(module[1])
        dropped.update(range(start + 1, end + 2))
    return dropped, modules


def read_lcov(text: str) -> dict[Path, dict[int, int]]:
    """Execution counts by line, for each source file."""
    files: dict[Path, dict[int, int]] = {}
    counts: dict[int, int] = {}
    for line in text.splitlines():
        if line.startswith("SF:"):
            counts = files.setdefault(Path(line[3:]), {})
        elif line.startswith("DA:"):
            number, count = line[3:].split(",")[:2]
            counts[int(number)] = counts.get(int(number), 0) + int(count)
    return files


def production_coverage(files: dict[Path, dict[int, int]]) -> dict[Path, tuple[int, int]]:
    """Covered and all lines of each file, without test code."""
    result = {}
    test_files = set()
    for path, counts in files.items():
        dropped, modules = test_lines(path.read_text(encoding="utf-8"))
        # `mod name;` in `mod.rs`, `lib.rs` or `main.rs` is a file next to it.
        folder = path.parent
        if path.name not in ("mod.rs", "lib.rs", "main.rs"):
            folder /= path.stem
        for name in modules:
            test_files |= {folder / f"{name}.rs", folder / name / "mod.rs"}
        kept = [count for number, count in counts.items() if number not in dropped]
        result[path] = (sum(count > 0 for count in kept), len(kept))
    return {path: lines for path, lines in result.items() if path not in test_files}


def percent(covered: int, lines: int) -> str:
    return f"{100 * covered / lines:.1f}%" if lines else "-"


def summary(coverage: dict[Path, tuple[int, int]], left_out: list[str]) -> str:
    crates: dict[str, list[int]] = {}
    files = []
    for path, (covered, lines) in coverage.items():
        name = path.relative_to(ROOT / "crates")
        crate = crates.setdefault(name.parts[0], [0, 0])
        crate[0] += covered
        crate[1] += lines
        files.append((lines - covered, name.as_posix(), covered, lines))
    total = [sum(crate[i] for crate in crates.values()) for i in (0, 1)]

    out = ["### Line coverage", "", "| Crate | Covered | Lines not covered |", "|---|---|---|"]
    for name, (covered, lines) in [*sorted(crates.items()), ("**All**", total)]:
        out.append(f"| {name} | {percent(covered, lines)} | {lines - covered} of {lines} |")
    out += ["", f"Files with the most uncovered lines (at most {WORST_FILES}):", ""]
    out += ["| File | Covered | Lines not covered |", "|---|---|---|"]
    files.sort(key=lambda file: (-file[0], file[1]))
    for missing, name, covered, lines in files[:WORST_FILES]:
        if missing:
            out.append(f"| `{name}` | {percent(covered, lines)} | {missing} of {lines} |")
    out += ["", "Unit tests inside `src/` are not counted. The HTML report does count them."]
    names = ", ".join(f"`{name}`" for name in left_out)
    out += ["", f"Test files left out, because they are slow with coverage: {names}."]
    out += ["Documentation examples are not measured either. The `test` job runs all of these."]
    return "\n".join(out)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: summary.py LCOV_FILE")
    files = read_lcov(Path(sys.argv[1]).read_text(encoding="utf-8"))
    if not files:
        sys.exit(f"{sys.argv[1]} contains no source files")
    config = tomllib.loads((ROOT / ".config/nextest.toml").read_text(encoding="utf-8"))
    left_out = re.findall(r"binary\((\w+)\)", config["profile"]["coverage"]["default-filter"])
    print(summary(production_coverage(files), left_out))


if __name__ == "__main__":
    main()

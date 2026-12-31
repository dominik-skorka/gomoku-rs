"""Writes the output of `cargo test` as JUnit XML.

    cargo test --workspace --locked 2>&1 | tee cargo-test.log
    python3 tools/test_results/junit.py cargo-test.log test-results/rust.xml

`cargo test` has no stable output for programs, and cargo-nextest leaves out
documentation tests and, in its JUnit file, ignored ones. This reads the text,
so it counts: the exit status is 1 when the results found are not those that
the test programs announce, or when a program ended without its result. The
file is written in any case.
"""

import re
import sys
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from pathlib import Path

COLOUR = re.compile(r"\x1b\[[0-9;]*m")
PROGRAM = re.compile(r"\s*(?:Running (?:unittests )?(?P<file>\S+) \(.*/(?P<name>[^/]+)-[0-9a-f]+\)|Doc-tests (?P<doc>\S+))$")
START = re.compile(r"running (\d+) tests?$")
RESULT = re.compile(r"test (?P<name>.+?) \.\.\. (?P<result>ok|FAILED|ignored)(?:, (?P<reason>.*))?$")
END = re.compile(
    r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; .* finished in ([\d.]+)s$",
)
# `cargo test` adds it to the name in the list of results only.
SHOULD_PANIC = " - should panic"
DETAILS = re.compile(r"---- (?P<name>.+) stdout ----$")
# What XML 1.0 cannot hold.
FORBIDDEN = re.compile(r"[^\t\n\r\x20-\ud7ff\ue000-\ufffd\U00010000-\U0010ffff]")


@dataclass
class Suite:
    """One test program, or the documentation tests of one crate."""

    name: str
    announced: int = 0
    seconds: str = "0"
    ended: bool = False
    counted: tuple[int, int, int] = (0, 0, 0)
    results: list[tuple[str, str, str]] = field(default_factory=list)
    details: dict[str, list[str]] = field(default_factory=dict)

    def message(self, name: str) -> str:
        lines = self.details.get(name) or self.details.get(name.removesuffix(SHOULD_PANIC), [])
        return "\n".join(lines).strip()

    def count(self, result: str) -> int:
        return sum(found == result for _, found, _ in self.results)

    def problem(self) -> str | None:
        """Why the results are not complete, if they are not."""
        if not self.ended:
            return "ended without a result"
        found = (self.count("ok"), self.count("FAILED"), self.count("ignored"))
        if found != self.counted or len(self.results) != self.announced:
            return f"announced {self.announced} tests and (passed, failed, ignored) {self.counted}, found {found}"
        return None


def program_name(program: re.Match[str]) -> str:
    if program["doc"]:
        return f"{program['doc']} (documentation)"
    return f"{program['name']} ({program['file']})"


def parse(text: str) -> list[Suite]:
    suites: list[Suite] = []
    # Cargo names a program on stderr, the program writes to stdout: a name can
    # come before the last lines of the program before.
    name = "unknown"
    current: Suite | None = None
    details: list[str] | None = None
    for line in FORBIDDEN.sub("?", COLOUR.sub("", text)).splitlines():
        if program := PROGRAM.match(line):
            name = program_name(program)
        elif (start := START.match(line)) and details is None:  # also after a program that was killed
            current = Suite(name, int(start[1]))
            suites.append(current)
        elif current is None:
            continue
        elif end := END.match(line):
            current.counted = (int(end[1]), int(end[2]), int(end[3]))
            current.seconds = end[4]
            current.ended = True
            current = details = None
        elif header := DETAILS.match(line):
            details = current.details.setdefault(header["name"], [])
        elif details is not None:
            if line == "failures:":  # the list of names at the end
                details = None
            else:
                details.append(line)
        elif result := RESULT.match(line):
            current.results.append((result["name"], result["result"], result["reason"] or ""))
    return suites


def junit(suites: list[Suite]) -> ET.ElementTree:
    def totals(of: list[Suite]) -> dict[str, str]:
        return {
            "tests": str(sum(len(suite.results) for suite in of)),
            "failures": str(sum(suite.count("FAILED") for suite in of)),
            "errors": str(sum(suite.problem() is not None for suite in of)),
            "skipped": str(sum(suite.count("ignored") for suite in of)),
        }

    root = ET.Element("testsuites", name="cargo test", **totals(suites))
    for suite in suites:
        element = ET.SubElement(root, "testsuite", name=suite.name, time=suite.seconds, **totals([suite]))
        for name, result, reason in suite.results:
            case = ET.SubElement(element, "testcase", classname=suite.name, name=name)
            if result == "ignored":
                ET.SubElement(case, "skipped", message=reason)
            elif result == "FAILED":
                failure = ET.SubElement(case, "failure", message="failed")
                failure.text = suite.message(name)
        if problem := suite.problem():
            ET.SubElement(element, "system-err").text = problem
    tree = ET.ElementTree(root)
    ET.indent(tree)
    return tree


def main(log: Path, output: Path) -> int:
    suites = parse(log.read_text(encoding="utf-8", errors="replace"))
    output.parent.mkdir(parents=True, exist_ok=True)
    tree = junit(suites)
    tree.write(output, encoding="utf-8", xml_declaration=True)
    counts = tree.getroot().attrib
    print(f"{output}: {counts['tests']} tests, {counts['failures']} failed, {counts['skipped']} ignored")
    problems = [f"{suite.name}: {problem}" for suite in suites if (problem := suite.problem())]
    if not counts["tests"].strip("0"):
        problems.append("no tests found")
    for problem in problems:
        print(f"INCOMPLETE: {problem}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: junit.py LOG OUTPUT")
    sys.exit(main(Path(sys.argv[1]), Path(sys.argv[2])))

"""Tests of mutants.py: python3 -m unittest discover tools/mutants"""

import json
import tempfile
import unittest
from pathlib import Path

from mutants import ALL, FAST, STATE, all_but, summary

BOARD, RULES = "crates/core/src/board.rs", "crates/core/src/rules.rs"
CAUGHT, MISSED, SLOW, UNVIABLE = (
    f"{file}:{line}:5: replace a with b" for file, line in ((BOARD, 1), (BOARD, 2), (RULES, 3), (RULES, 4))
)


def write_pass(folder: Path, planned: list[str], **results: list[str]) -> None:
    out = folder / "mutants.out"
    out.mkdir(parents=True)
    (out / "mutants.json").write_text(json.dumps([{"name": name} for name in planned]))
    for result, names in results.items():
        (out / f"{result}.txt").write_text("".join(f"{name}\n" for name in names))


class SummaryTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def one_run(self, state: str = "finished", second: dict[str, list[str]] | None = None) -> None:
        every = [CAUGHT, MISSED, SLOW, UNVIABLE]
        fast = {"caught": [CAUGHT], "missed": [MISSED, SLOW], "unviable": [UNVIABLE]}
        write_pass(self.folder / "0" / FAST, every, **fast)
        if second is not None:
            write_pass(self.folder / "0" / ALL, [MISSED, SLOW], **second)
        (self.folder / "0" / STATE).write_text(state)

    def test_the_second_pass_decides_what_is_unnoticed(self) -> None:
        self.one_run(second={"missed": [MISSED], "timeout": [SLOW]})
        text, good = summary(self.folder, 1)
        self.assertFalse(good)
        self.assertIn(f"| {BOARD} | 1 | 1 | 0 | 0 |", text)
        self.assertIn(f"| {RULES} | 1 | 0 | 0 | 1 |", text)
        self.assertIn("| **All** | 2 | 1 | 0 | 1 |", text)
        self.assertIn(f"```\n{MISSED}\n```", text)
        self.assertNotIn("Incomplete", text)

    def test_everything_noticed_is_good(self) -> None:
        self.one_run(second={"caught": [MISSED, SLOW]})
        text, good = summary(self.folder, 1)
        self.assertTrue(good, text)

    def test_a_run_cut_off_before_the_second_pass_is_incomplete(self) -> None:
        self.one_run(state="cut off")
        text, good = summary(self.folder, 1)
        self.assertFalse(good)
        self.assertIn("**Incomplete:** 2 known changes", text)
        self.assertIn("1 stopped at the time limit", text)

    def test_a_missing_run_is_incomplete(self) -> None:
        self.one_run(second={"caught": [MISSED, SLOW]})
        text, good = summary(self.folder, 2)
        self.assertFalse(good)
        self.assertIn("1 ended without a result", text)

    def test_a_run_without_a_state_is_incomplete(self) -> None:
        self.one_run(second={"caught": [MISSED, SLOW]})
        (self.folder / "0" / STATE).unlink()
        self.assertFalse(summary(self.folder, 1)[1])

    def test_nothing_to_change_is_good(self) -> None:
        (self.folder / "0").mkdir()
        (self.folder / "0" / STATE).write_text("finished")
        text, good = summary(self.folder, 1)
        self.assertTrue(good)
        self.assertIn("no code that could be mutated", text)

    def test_no_run_at_all_is_incomplete(self) -> None:
        self.assertFalse(summary(self.folder, 1)[1])


class SelectionTest(unittest.TestCase):
    def test_the_second_pass_skips_all_other_changes(self) -> None:
        listing = f"{CAUGHT}\n{MISSED}\n{SLOW}\n"
        self.assertEqual(all_but([MISSED], listing), [CAUGHT, SLOW])

    def test_an_unknown_change_is_an_error(self) -> None:
        # For example when the list has colour codes.
        with self.assertRaises(SystemExit):
            all_but([MISSED], f"\x1b[1m{MISSED}\x1b[0m\n")


if __name__ == "__main__":
    unittest.main()

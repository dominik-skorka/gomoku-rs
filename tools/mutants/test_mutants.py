"""Tests of mutants.py: python3 -m unittest discover tools/mutants"""

import json
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

import mutants
from mutants import ALL, FAST, STATE, all_but, execute, run, summary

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

    def test_a_diff_with_nothing_to_change_is_good(self) -> None:
        (self.folder / "0").mkdir()
        (self.folder / "0" / STATE).write_text("finished")
        text, good = summary(self.folder, 1, diff=True)
        self.assertTrue(good)
        self.assertIn("no code that could be mutated", text)

    def test_nothing_to_change_is_an_error_without_a_diff(self) -> None:
        # For example a file name with a typing mistake.
        (self.folder / "0").mkdir()
        (self.folder / "0" / STATE).write_text("finished")
        text, good = summary(self.folder, 1)
        self.assertFalse(good)
        self.assertIn("Nothing was tried", text)

    def test_the_list_of_skipped_changes_is_no_result(self) -> None:
        self.one_run(state="cut off", second={"caught": [CAUGHT, UNVIABLE, "other.rs:1:1: change"]})
        text, good = summary(self.folder, 1)
        self.assertFalse(good)
        self.assertIn("| **All** | 1 | 0 | 2 | 1 |", text)

    def test_no_run_at_all_is_incomplete(self) -> None:
        self.assertFalse(summary(self.folder, 1, diff=True)[1])


class SelectionTest(unittest.TestCase):
    def test_the_second_pass_skips_all_other_changes(self) -> None:
        listing = f"{CAUGHT}\n{MISSED}\n{SLOW}\n"
        self.assertEqual(all_but([MISSED], listing), [CAUGHT, SLOW])

    def test_an_unknown_change_is_an_error(self) -> None:
        # For example when the list has colour codes.
        with self.assertRaises(SystemExit):
            all_but([MISSED], f"\x1b[1m{MISSED}\x1b[0m\n")


class RunTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.output = Path(folder.name) / "0"

    def exit_with(self, code: int, *good: int) -> str:
        command = [sys.executable, "-c", f"raise SystemExit({code})"]
        return execute(command, "mutants", time.monotonic() + 60, good)

    def test_the_exit_code_decides_the_state(self) -> None:
        self.assertEqual(self.exit_with(2, 0, 2, 3), "finished")
        self.assertEqual(self.exit_with(4, 0, 2, 3), "failed")

    def test_a_command_is_interrupted_at_the_deadline(self) -> None:
        start = time.monotonic()
        command = [sys.executable, "-c", "import time; time.sleep(60)"]
        self.assertEqual(execute(command, "mutants", start + 0.3, (0,)), "cut off")
        self.assertLess(time.monotonic() - start, 30)

    def run_with(self, first: str, second: str = "finished") -> mock.Mock:
        """`run`, where the first pass ends in this state and misses a change."""

        def first_pass(folder: Path, *_: object) -> str:
            write_pass(folder, [MISSED], missed=[MISSED])
            return first

        with (
            mock.patch.object(mutants, "cargo_mutants", first_pass),
            mock.patch.object(mutants, "second_pass", return_value=second) as again,
        ):
            state = run(self.output, 1, [])
        self.assertEqual((self.output / STATE).read_text(), state)
        self.assertFalse(summary(self.output.parent, 1)[1])
        return again

    def test_unnoticed_changes_go_to_the_second_pass(self) -> None:
        self.assertEqual(self.run_with("finished").call_args.args[0], [MISSED])

    def test_a_failure_of_either_pass_is_the_state_of_the_run(self) -> None:
        self.run_with("failed").assert_not_called()
        self.assertEqual((self.output / STATE).read_text(), "failed")
        self.output = self.output.parent / "1"
        self.run_with("finished", "failed").assert_called_once()
        self.assertEqual((self.output / STATE).read_text(), "failed")


if __name__ == "__main__":
    unittest.main()

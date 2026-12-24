"""Tests of speed.py: python3 -m unittest discover tools/speed"""

import argparse
import json
import sys
import tempfile
import unittest
from pathlib import Path

from speed import (
    BENCHMARKS,
    SOURCES,
    Measurement,
    checkouts,
    checksum,
    executable,
    execute,
    instructions,
    percent,
    report,
    same_benchmark,
    seconds,
)

THREAT = """==7== Callgrind, a call-graph generating cache profiler
20 positions x 2 sides: VCF found 9, VCT found 15, PNS proved 14
checksum 5b2a794a141171a7
best of 1: 27.396 s
==7== Events    : Ir
==7== Collected : 6749771852
"""
ALPHABETA = "defaults: 4 positions in 0.109 s, 1676 nodes, checksum 0b031ebcd07d23bd\n"
BASE = Measurement(1_000_000, "a" * 16, 0.5)


def one(base: Measurement | None, head: Measurement) -> tuple[str, bool]:
    return report({"threat_bench": (base, head)}, 5)


class OutputTest(unittest.TestCase):
    def test_reads_both_benchmarks(self) -> None:
        self.assertEqual(checksum(THREAT), "5b2a794a141171a7")
        self.assertEqual(instructions(THREAT), 6_749_771_852)
        self.assertEqual(seconds(THREAT), 27.396)
        self.assertEqual(checksum(ALPHABETA), "0b031ebcd07d23bd")
        self.assertEqual(seconds(ALPHABETA), 0.109)

    def test_a_missing_value_is_an_error(self) -> None:
        for read in (checksum, instructions, seconds):
            with self.assertRaises(SystemExit):
                read("nothing of interest\n")

    def test_a_failing_program_is_an_error(self) -> None:
        with self.assertRaises(SystemExit) as error:
            execute([sys.executable, "-c", "print('why'); raise SystemExit(3)"], Path.cwd())
        self.assertIn("why", str(error.exception))


class InputTest(unittest.TestCase):
    def test_finds_the_built_program(self) -> None:
        other = {"executable": None, "target": {"name": "threat_bench"}}
        built = {"executable": "/t/threat_bench", "target": {"name": "threat_bench"}}
        output = f"   Compiling x\n{json.dumps(other)}\n{json.dumps(built)}\n"
        self.assertEqual(executable(output, "threat_bench"), "/t/threat_bench")
        with self.assertRaises(SystemExit):
            executable(output, "alphabeta_bench")

    def test_wrong_folders_are_errors(self) -> None:
        root = Path(__file__).resolve().parents[2]
        for base in (root, root / "missing", root / "tools"):
            with self.assertRaises(SystemExit):
                checkouts(base, root)

    def test_the_limit_is_a_percentage(self) -> None:
        self.assertEqual(percent("2.5"), 2.5)
        for text in ("nan", "inf", "-1"):
            with self.assertRaises(argparse.ArgumentTypeError):
                percent(text)


class SameBenchmarkTest(unittest.TestCase):
    def test_compares_the_sources(self) -> None:
        with tempfile.TemporaryDirectory() as name:
            base, head = Path(name, "base"), Path(name, "head")
            for folder in (base, head):
                (folder / SOURCES).mkdir(parents=True)
            (head / SOURCES / "threat_bench.rs").write_text("new")
            self.assertFalse(same_benchmark("threat_bench", base, head))
            (base / SOURCES / "threat_bench.rs").write_text("old")
            self.assertFalse(same_benchmark("threat_bench", base, head))
            (base / SOURCES / "threat_bench.rs").write_text("//! A comment.\nnew\n")
            self.assertTrue(same_benchmark("threat_bench", base, head))

    def test_the_benchmarks_exist(self) -> None:
        root = Path(__file__).resolve().parents[2]
        for name in BENCHMARKS:
            self.assertTrue((root / SOURCES / f"{name}.rs").exists(), name)


class ReportTest(unittest.TestCase):
    def test_up_to_the_limit_passes(self) -> None:
        text, good = one(BASE, Measurement(1_050_000, BASE.checksum, 0.6))
        self.assertTrue(good)
        self.assertIn("| 1,000,000 | 1,050,000 | +5.00% | Pass | 0.500 s | 0.600 s |", text)

    def test_more_work_for_the_same_results_fails(self) -> None:
        text, good = one(BASE, Measurement(1_050_100, BASE.checksum, 0.4))
        self.assertFalse(good)
        self.assertIn("| +5.01% | FAIL |", text)

    def test_a_failure_never_shows_the_limit_itself(self) -> None:
        text, good = one(BASE, Measurement(1_050_040, BASE.checksum, 0.4))
        self.assertFalse(good)
        self.assertIn("| just over +5.00% | FAIL |", text)

    def test_less_work_passes(self) -> None:
        text, good = one(BASE, Measurement(500_000, BASE.checksum, 0.4))
        self.assertTrue(good)
        self.assertIn("| -50.00% | Pass |", text)

    def test_other_results_are_a_warning(self) -> None:
        text, good = one(BASE, Measurement(2_000_000, "b" * 16, 0.4))
        self.assertTrue(good)
        self.assertIn("| +100.00% | Warning: other results |", text)
        self.assertIn("The searches themselves changed", text)

    def test_a_changed_benchmark_is_not_compared(self) -> None:
        text, good = one(None, BASE)
        self.assertTrue(good)
        self.assertIn("|  | 1,000,000 |  | Not comparable", text)

    def test_one_failure_is_enough(self) -> None:
        slow = Measurement(2_000_000, BASE.checksum, 1.0)
        self.assertFalse(report({"a": (BASE, slow), "b": (BASE, BASE)}, 5)[1])


if __name__ == "__main__":
    unittest.main()

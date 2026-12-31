"""Tests of junit.py: python3 -m unittest discover tools/test_results"""

import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

from junit import main

PASSED = """\
   Compiling gomoku-core v0.2.1
     Running unittests src/lib.rs (target/debug/build/gomoku-core/13ab/out/gomoku_core-13ab)

running 3 tests
test board::tests::empty ... ok
test board::tests::slow has been running for over 60 seconds
test board::tests::slow ... ignored, takes a minute
test board::tests::full - should panic ... ok

test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.52s

\x1b[1m\x1b[92m   Doc-tests\x1b[0m gomoku_core

running 1 test
test crates/gomoku-core/src/lib.rs - version (line 31) ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s

"""

FAILED = """\
     Running tests/binary.rs (target/debug/build/gomoku-api/f7/out/binary-f7)

running 2 tests
test starts ... ok
test stops ... FAILED

failures:

---- stops stdout ----
thread 'stops' panicked at tests/binary.rs:9:5: 1 < 2 & \x07
test looks like a result ... ok


failures:
    stops

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.01s

error: test failed, to rerun pass `-p gomoku-api --test binary`
"""


class JunitTest(unittest.TestCase):
    def convert(self, log: str) -> tuple[int, ET.Element]:
        with tempfile.TemporaryDirectory() as directory:
            source, output = Path(directory, "log"), Path(directory, "new", "rust.xml")
            source.write_text(log, encoding="utf-8")
            return main(source, output), ET.parse(output).getroot()

    def test_passed_ignored_and_documentation_tests(self) -> None:
        status, root = self.convert(PASSED)
        self.assertEqual(status, 0)
        self.assertEqual((root.get("tests"), root.get("failures"), root.get("skipped")), ("4", "0", "1"))
        self.assertEqual(
            [suite.get("name") for suite in root], ["gomoku_core (src/lib.rs)", "gomoku_core (documentation)"]
        )
        self.assertEqual(root.find(".//skipped").get("message"), "takes a minute")
        self.assertEqual(root[1][0].get("name"), "crates/gomoku-core/src/lib.rs - version (line 31)")

    def test_a_failure_keeps_its_message(self) -> None:
        status, root = self.convert(FAILED)
        self.assertEqual(status, 0)  # the results are complete; `cargo test` itself fails the job
        self.assertEqual((root.get("tests"), root.get("failures")), ("2", "1"))
        self.assertIn("1 < 2 & ?", root.find(".//failure").text)

    def test_a_test_that_should_panic_and_does_not(self) -> None:
        log = FAILED.replace("test stops ... FAILED", "test stops - should panic ... FAILED")
        self.assertIn("1 < 2", self.convert(log)[1].find(".//failure").text)

    def test_characters_that_xml_cannot_hold(self) -> None:
        status, root = self.convert(PASSED.replace("takes a minute", "takes \x07 a minute"))
        self.assertEqual((status, root.find(".//skipped").get("message")), (0, "takes ? a minute"))

    def test_a_program_that_was_killed(self) -> None:
        status, root = self.convert(FAILED.split("\nfailures:")[0] + PASSED)
        self.assertEqual(status, 1)
        self.assertEqual((root.get("tests"), root.get("errors")), ("6", "1"))

    def test_a_result_that_is_not_recognised(self) -> None:
        status, _ = self.convert(PASSED.replace("empty ... ok", "empty ... noise ok"))
        self.assertEqual(status, 1)

    def test_the_name_of_the_next_program_comes_early(self) -> None:
        early = "     Running tests/binary.rs (target/debug/build/gomoku-api/f7/out/binary-f7)\n"
        last = "test board::tests::full"
        status, root = self.convert(PASSED.split("\x1b")[0].replace(last, early + last) + FAILED.replace(early, ""))
        self.assertEqual(status, 0)
        self.assertEqual([suite.get("name") for suite in root], ["gomoku_core (src/lib.rs)", "binary (tests/binary.rs)"])

    def test_no_tests(self) -> None:
        self.assertEqual(self.convert("error: could not compile")[0], 1)


if __name__ == "__main__":
    unittest.main()

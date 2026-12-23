"""Tests of summary.py: python3 -m unittest discover tools/coverage"""

import tempfile
import unittest
from pathlib import Path

from summary import ROOT, production_coverage, read_lcov, summary, test_lines

SOURCE = """\
struct State {
    cells: u8,
    #[cfg(test)]
    scan_only: bool,
}

impl State {
    /// Only for tests.
    #[cfg(test)]
    fn alive(&self) -> bool {
        if true {
            true
        } else {
            false
        }
    }

    fn cells(&self) -> u8 {
        self.cells
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    fn helper() {}
}

fn last() {}
"""


class SummaryTest(unittest.TestCase):
    def test_every_kind_of_test_item_is_dropped(self) -> None:
        dropped, modules = test_lines(SOURCE)
        self.assertEqual(dropped, {3, 4, *range(9, 17), *range(23, 28)})
        self.assertEqual(modules, [])

    def test_a_test_module_in_its_own_file_is_dropped(self) -> None:
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            (folder / "mod.rs").write_text("#[cfg(test)]\nmod parity;\nfn used() {}\n")
            (folder / "parity.rs").write_text("fn check() {}\n")
            lcov = (
                f"SF:{folder}/mod.rs\nDA:3,0\nend_of_record\n"
                f"SF:{folder}/parity.rs\nDA:1,5\nend_of_record\n"
            )
            self.assertEqual(production_coverage(read_lcov(lcov)), {folder / "mod.rs": (0, 1)})

    def test_the_tables(self) -> None:
        crates = ROOT / "crates"
        text = summary(
            {
                crates / "a/src/full.rs": (10, 10),
                crates / "a/src/half.rs": (5, 10),
                crates / "b/src/lib.rs": (0, 4),
            },
            ["slow_test"],
        )
        self.assertIn("| a | 75.0% | 5 of 20 |", text)
        self.assertIn("| **All** | 62.5% | 9 of 24 |", text)
        self.assertLess(text.index("a/src/half.rs"), text.index("b/src/lib.rs"))
        self.assertNotIn("full.rs", text)
        self.assertIn("`slow_test`", text)


if __name__ == "__main__":
    unittest.main()

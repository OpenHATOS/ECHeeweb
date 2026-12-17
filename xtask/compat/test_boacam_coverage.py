"""Offline checks of Test262 coverage accounting."""

import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import boacam_coverage as coverage


class CoverageTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.report = self.root / "array.tsv"
        self.expected = {"built-ins/Array/a.js": coverage.variants("onlyStrict")}
        self.header = f"revision\t{coverage.BASE}\n"
        self.rows = [f"pass\tArray/a.js\tstrict=true\tstress={mode}\tsteps=12\n"
                     for mode in ("true", "false")]

    def test_inventory_excludes_import_fixtures(self):
        paths = "test/built-ins/ShadowRealm/test.js\ntest/built-ins/ShadowRealm/import_FIXTURE.js\n"
        with patch.object(coverage.subprocess, "check_output", side_effect=[paths, ""]):
            self.assertEqual(coverage.inventory(self.root), {
                "built-ins/ShadowRealm/test.js": coverage.variants("")
            })

    def test_reject_invalid_reports(self):
        good = self.header + "".join(self.rows)
        for bad in (self.header, self.header + self.rows[0], good + self.rows[1],
                    good.replace("pass", "runtime"), good.replace("strict=true", "strict=false"),
                    good.replace("steps=12", "steps=?"), good.replace("Array/a", "Array/b"),
                    good.replace(coverage.BASE, "other")):
            with self.subTest(report=bad), self.assertRaises(ValueError):
                self.report.write_text(bad)
                coverage.check_report(self.report, "built-ins", self.expected)

    def test_separate_parse_checks_and_merge_overlaps(self):
        self.expected["built-ins/Array/b.js"] = coverage.variants("noStrict phase: parse")
        self.expected["built-ins/Array/c.js"] = coverage.variants("")
        self.report.write_text(self.header + "".join(self.rows) +
                               "pass\tArray/b.js\tstrict=false\tphase=parse\texpected=SyntaxError\n")
        self.expected["built-ins/Array/d.js"] = coverage.variants("onlyStrict")
        unique = [row.replace("Array/a.js", "Array/d.js") for row in self.rows]
        (self.root / "builtins.tsv").write_text(self.header + "".join(self.rows + unique))
        with patch.object(coverage, "inventory", return_value=self.expected), \
                patch.object(coverage, "REPORTS", {"built-ins": ["array", "builtins"]}):
            coverage.audit(self.root, self.root, self.root)
        self.assertEqual((self.root / "missing.txt").read_text(), "built-ins/Array/c.js\n")
        self.assertEqual((self.root / "coverage.tsv").read_text().splitlines()[1],
                         "built-ins\tArray\t2\t1\t0\t1\t4")

    def test_proposal_only_and_default_overlap(self):
        self.expected["built-ins/Array/b.js"] = coverage.variants("onlyStrict")
        self.report.write_text(self.header + "".join(self.rows))
        tagged = "".join(self.rows).replace("\n", "\tproposal=example\n")
        with patch.object(coverage, "inventory", return_value=self.expected), \
                patch.object(coverage, "REPORTS", {"built-ins": ["array", "builtins"]}):
            second = self.root / "builtins.tsv"
            second.write_text(self.header + tagged + tagged.replace("a.js", "b.js"))
            coverage.audit(self.root, self.root, self.root)
            self.assertEqual((self.root / "coverage.tsv").read_text().splitlines()[1],
                             "built-ins\tArray\t1\t0\t1\t0\t2")
            second.write_text(self.header + tagged.replace("\tproposal=example", "", 1))
            with self.assertRaises(ValueError):
                coverage.audit(self.root, self.root, self.root)

    def test_distinguish_keyed_promises_from_default_methods(self):
        standard = self.header + "".join(self.rows)
        keyed = self.header + "".join(self.rows).replace("\n", "\tproposal=await-dictionary\n")
        for name, good, bad in [("promise", standard, keyed), ("promise-proposals", keyed, standard)]:
            report = self.root / (name + ".tsv")
            report.write_text(good)
            coverage.check_report(report, "built-ins", self.expected)
            report.write_text(bad)
            with self.assertRaises(ValueError):
                coverage.check_report(report, "built-ins", self.expected)

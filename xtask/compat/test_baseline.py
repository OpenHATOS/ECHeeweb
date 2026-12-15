"""Offline regression checks for the baseline gate."""

import copy
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import baseline as b

D8 = b.HERE / "testdata/d8"
CFG = b.read(D8 / "input.json")
REV = CFG["candidate_rev"]
FIXTURE = b.read(b.HERE / "testdata/baseline.json")
ROWS = list(map(json.loads, (D8 / "rep-1.jsonl").read_text().splitlines()))[1:-1]
IDS = [r["case_id"] for r in ROWS]


class Evidence(unittest.TestCase):
    def test_browser_backend_must_match_each_case(self):
        flags = ["--compat-backend", "boa", "--headless"]
        cfg = {
            "candidate_rev": REV,
            "dirty": False,
            "mode": "headless",
            "repetitions": 3,
            "runner": dict(CFG["runner"], id="echeeweb", flags=flags),
            "command": ["$BINARY", *flags],
            "cases": [{"arguments": [*flags, "--bidi", "0"]}],
            "host": CFG["host"],
            "wpt": b.CORPORA["wpt"],
            "schema": "echeeweb.compat.browser-input/1",
            "harness": {p.name: b.sha(p) for p in (b.HERE / "browser").glob("*.py")},
        }
        b.verify_input(cfg, "echeeweb-headless", REV)
        for target in (cfg["command"], cfg["cases"][0]["arguments"], flags):
            with self.subTest(target=target):
                idx = target.index("boa")
                target[idx] = "boacam"
                with self.assertRaisesRegex(ValueError, "expected explicit Boa"):
                    b.verify_input(cfg, "echeeweb-headless", REV)
                target[idx] = "boa"

    def test_complete_d8_reviewed_samples(self):
        b.verify_input(CFG, "d8", REV)
        failed = b.calibrations(CFG, b.read(D8 / "capabilities.json"))
        self.assertEqual(set(failed), b.D8_PHASE)
        self.assertEqual({p.name: b.sha(p) for p in D8.iterdir()}, FIXTURE["replay"])
        for i in b.REPS:
            rows = list(
                map(json.loads, (D8 / f"rep-{i}.jsonl").read_text().splitlines())
            )[1:-1]
            values = b.normalize(rows, IDS)
            self.assertEqual(b.compare({"d8": values}, FIXTURE), [])
            result = b.coverage(values)
            self.assertEqual(result["denominator"], 21)
            self.assertEqual(result["outcomes"]["fixture_failure"], 5)
            self.assertEqual(result["outcomes"]["pass"], 16)
            self.assertEqual(result["pass_percent"], 76.19)
            self.assertIn("Promise", result["features"])

    def test_unexpected_probe_failure_and_drift(self):
        for all_reps in (True, False):
            caps = b.read(D8 / "capabilities.json")
            for c in caps if all_reps else caps[1:]:
                c["probes"][0]["passed"] = False
            with self.assertRaises(ValueError):
                b.calibrations(CFG, caps)

    def test_stale_and_missing_provenance(self):
        for key, value in (
            ("dirty", True),
            ("omitted_paths", 1),
            ("pins_toml", ""),
            ("driver_sha256", ""),
            ("candidate_rev", ""),
        ):
            with self.subTest(key=key), self.assertRaises(ValueError):
                b.verify_input({**CFG, key: value}, "d8", REV)
        with self.assertRaises(ValueError):
            b.verify_input(
                {**CFG, "runner": {**CFG["runner"], "artifact_sha256": ""}}, "d8", REV
            )

    def test_reject_duplicate_missing_or_reordered_case(self):
        for rows in [ROWS[:-1], ROWS[::-1], ROWS + [ROWS[0]]]:
            with self.assertRaises(ValueError):
                b.normalize(rows, IDS)

    def test_changed_graph_and_events(self):
        rows = copy.deepcopy(ROWS)
        rows[0]["observation"]["root"]["value"] = False
        with self.assertRaises(ValueError):
            b.normalize(rows, IDS)
        rows[0]["observation_sha256"] = b.digest(rows[0]["observation"])
        self.assertTrue(b.compare({"d8": b.normalize(rows, IDS)}, FIXTURE))
        rows = copy.deepcopy(ROWS)
        rows[0]["trace"].reverse()
        self.assertTrue(b.compare({"d8": b.normalize(rows, IDS)}, FIXTURE))
        rows[0]["trace"].reverse()
        rows[0]["duration_ms"] += 15
        self.assertFalse(b.compare({"d8": b.normalize(rows, IDS)}, FIXTURE))

    def test_repetitions_must_agree_even_when_totals_match(self):
        with tempfile.TemporaryDirectory() as temp, patch("baseline.subprocess.run"):
            root = Path(temp) / "d8"
            shutil.copytree(D8, root)
            b.read_run(root, "d8", "unused", REV)
            second = root / "rep-2.jsonl"
            rows = list(map(json.loads, second.read_text().splitlines()))
            rows[1]["trace"].reverse()
            second.write_text("".join(json.dumps(r) + "\n" for r in rows))
            with self.assertRaisesRegex(ValueError, "drift"):
                b.read_run(root, "d8", "unused", REV)
            second.unlink()
            with self.assertRaisesRegex(ValueError, "inventory"):
                b.read_run(root, "d8", "unused", REV)

    def test_only_parallel_wpt_harness_pair_can_swap(self):
        def sample(name, paths):
            requests = [{"origin": "main", "status": 200, "path": p} for p in paths]
            row = {
                **ROWS[0],
                "case_id": name,
                "trace": [{"event": "navigation", "requests": requests}],
            }
            return b.normalize([row], [name])

        ordered = [
            "/start",
            "/resources/testharness.js",
            "/resources/testharnessreport.js",
        ]
        swapped = [ordered[0], ordered[2], ordered[1]]
        self.assertEqual(
            sample("browser/wpt-child", ordered), sample("browser/wpt-child", swapped)
        )
        self.assertNotEqual(
            sample("browser/wpt-child", ordered),
            sample("browser/wpt-child", ordered[::-1]),
        )
        self.assertNotEqual(
            sample("browser/redirect-html", ordered),
            sample("browser/redirect-html", swapped),
        )

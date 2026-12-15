"""Offline tests for measure.py. They use fake POSIX shell stand-ins, so no build is needed."""

import contextlib
import hashlib
import io
import json
import platform
import sys
import tempfile
import time
import unittest
from pathlib import Path
from shlex import quote

sys.path.insert(0, str(Path(__file__).resolve().parent))

import measure
from measure import MeasureError

PROTOCOL = (
    b"@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n"
    b"@@STAGE jobs ok\n@@DONE {}\n"
)
PROTOCOL_SH = (
    r"printf '@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n"
    r"@@STAGE jobs ok\n@@DONE {}\n'"
)
BUILD_INFO = (
    "rustc 1.92.0 (0123abc 2026-01-01) target=x86_64-unknown-linux-gnu "
    "profile=debug opt-level=0"
)
VERSION_LINE = "compat-boa-shell 0.1.0"


def write_shell(directory, body, *, build_info=BUILD_INFO, version=VERSION_LINE):
    """Writes a fake shell. Flags get fixed answers, and any other argument runs `body`."""
    path = directory / "fake-shell"
    text = (
        "#!/bin/sh\n"
        'case "$1" in\n'
        f"  --build-info) echo '{build_info}'; exit 0 ;;\n"
        f"  --version) echo '{version}'; exit 0 ;;\n"
        "esac\n"
        f"{body}\n"
    )
    path.write_text(text, encoding="ascii")
    path.chmod(0o755)
    return path


def leaves(value):
    """Yields every scalar in a nested JSON value."""
    if isinstance(value, dict):
        for item in value.values():
            yield from leaves(item)
    elif isinstance(value, list):
        for item in value:
            yield from leaves(item)
    else:
        yield value


class ParsingTests(unittest.TestCase):
    def test_build_info_line_is_parsed(self):
        self.assertEqual(
            measure.parse_build_info(BUILD_INFO + "\n"),
            {
                "rustc": "rustc 1.92.0 (0123abc 2026-01-01)",
                "target": "x86_64-unknown-linux-gnu",
                "profile": "debug",
                "opt_level": "0",
            },
        )

    def test_build_info_rejects_other_text(self):
        with self.assertRaises(MeasureError):
            measure.parse_build_info(VERSION_LINE + "\n")

    def test_version_line_is_parsed(self):
        self.assertEqual(
            measure.parse_version(VERSION_LINE + "\n"),
            {"name": "compat-boa-shell", "version": "0.1.0"},
        )

    def test_version_rejects_other_crate_and_partial_version(self):
        for text in ("other-crate 0.1.0", "compat-boa-shell 0.1"):
            with self.subTest(text=text), self.assertRaises(MeasureError):
                measure.parse_version(text)

    def test_cpu_model_is_read_from_cpuinfo(self):
        text = "processor\t: 0\nmodel name\t: AMD Ryzen 7 5800X\nflags\t: fpu\n"
        self.assertEqual(measure.parse_cpu_model(text), "AMD Ryzen 7 5800X")

    def test_missing_cpu_model_is_none(self):
        self.assertIsNone(measure.parse_cpu_model("processor\t: 0\n"))


class PlatformAndVersionTests(unittest.TestCase):
    def test_linux_x86_64_is_accepted(self):
        self.assertEqual(
            measure.check_platform("Linux", "x86_64"),
            {"os": "linux", "arch": "x86_64"},
        )

    def test_other_platforms_are_rejected(self):
        for system, machine in [
            ("Linux", "aarch64"),
            ("Darwin", "x86_64"),
            ("Windows", "AMD64"),
        ]:
            with (
                self.subTest(system=system, machine=machine),
                self.assertRaises(MeasureError),
            ):
                measure.check_platform(system, machine)

    def test_python_older_than_3_11_is_rejected(self):
        with self.assertRaises(MeasureError):
            measure.check_python((3, 10, 12))
        measure.check_python((3, 11, 0))


class OutputValidationTests(unittest.TestCase):
    def test_exact_protocol_is_accepted(self):
        measure.check_stdout(PROTOCOL)

    def test_stage_throw_is_rejected(self):
        bad = PROTOCOL.replace(b"evaluate ok", b'evaluate throw {"ctor":null}')
        with self.assertRaises(MeasureError):
            measure.check_stdout(bad)

    def test_missing_done_is_rejected(self):
        with self.assertRaises(MeasureError):
            measure.check_stdout(PROTOCOL.replace(b"@@DONE {}\n", b""))

    def test_extra_output_is_rejected(self):
        with self.assertRaises(MeasureError):
            measure.check_stdout(PROTOCOL + b"x")

    def test_nonzero_status_and_stderr_are_rejected(self):
        ok = measure.Run(0, PROTOCOL, b"", 5, 1000)
        measure.check_run(ok)
        for bad in (
            measure.Run(3, PROTOCOL, b"", 5, 1000),
            measure.Run(-9, PROTOCOL, b"", 5, 1000),
            measure.Run(0, PROTOCOL, b"warning\n", 5, 1000),
            measure.Run(0, PROTOCOL, b"", 0, 1000),
            measure.Run(0, PROTOCOL, b"", 5, 0),
        ):
            with self.subTest(run=bad), self.assertRaises(MeasureError):
                measure.check_run(bad)


class StatisticsAndHashTests(unittest.TestCase):
    def test_median_of_three(self):
        self.assertEqual(measure.median_int([3, 1, 2]), 2)
        self.assertEqual(measure.median_int([10, 30, 20]), 20)

    def test_sha256_file_matches_hashlib(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "data.bin"
            path.write_bytes(b"abc" * 100000)
            digest, size = measure.sha256_file(path)
        self.assertEqual(digest, hashlib.sha256(b"abc" * 100000).hexdigest())
        self.assertEqual(size, 300000)


class ExecuteTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def test_success_reports_output_wall_time_and_peak_rss(self):
        shell = write_shell(self.dir, PROTOCOL_SH)
        run = measure._execute([str(shell), "workload.js"], self.dir, 10.0)
        self.assertEqual(run.returncode, 0)
        self.assertEqual(run.stdout, PROTOCOL)
        self.assertEqual(run.stderr, b"")
        self.assertGreater(run.wall_time_ns, 0)
        self.assertGreater(run.peak_rss_kib, 0)
        measure.check_run(run)

    def test_wall_time_covers_the_child_run(self):
        shell = write_shell(self.dir, "sleep 0.2\n" + PROTOCOL_SH)
        run = measure._execute([str(shell), "workload.js"], self.dir, 10.0)
        self.assertGreaterEqual(run.wall_time_ns, 200_000_000)

    def test_timeout_kills_the_child(self):
        shell = write_shell(self.dir, "exec sleep 30")
        started = time.monotonic()
        with self.assertRaisesRegex(MeasureError, "timed out"):
            measure._execute([str(shell), "workload.js"], self.dir, 0.3)
        self.assertLess(time.monotonic() - started, 10.0)

    def test_output_limit_is_enforced(self):
        shell = write_shell(self.dir, "exec head -c 2097152 /dev/zero")
        with self.assertRaisesRegex(MeasureError, "output limit"):
            measure._execute([str(shell), "workload.js"], self.dir, 10.0)

    def test_run_failures_are_reported_by_check_run(self):
        cases = {
            "exit 3": "status 3",
            "kill -9 $$": "status -9",
            "echo oops >&2\n" + PROTOCOL_SH: "stderr",
            "printf 'x'": "success protocol",
        }
        for body, expected in cases.items():
            with self.subTest(body=body):
                shell = write_shell(self.dir, body)
                run = measure._execute([str(shell), "workload.js"], self.dir, 10.0)
                with self.assertRaisesRegex(MeasureError, expected):
                    measure.check_run(run)


class MeasureTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)
        self.log = self.dir / "runs.log"
        self.shell = write_shell(
            self.dir, f"echo run >> {quote(str(self.log))}\n" + PROTOCOL_SH
        )

    def tearDown(self):
        self._tmp.cleanup()

    def test_three_fresh_processes_run_the_workload(self):
        measure.measure(self.shell)
        self.assertEqual(self.log.read_text().splitlines(), ["run", "run", "run"])

    def test_report_has_the_documented_fields(self):
        report = measure.measure(self.shell)
        self.assertEqual(report["schema"], measure.SCHEMA)
        self.assertEqual(report["platform"], {"os": "linux", "arch": "x86_64"})
        self.assertEqual(
            report["crate"], {"name": "compat-boa-shell", "version": "0.1.0"}
        )
        self.assertEqual(
            report["build"],
            {
                "rustc": "rustc 1.92.0 (0123abc 2026-01-01)",
                "target": "x86_64-unknown-linux-gnu",
                "profile": "debug",
                "opt_level": "0",
            },
        )
        self.assertEqual(
            report["workload"],
            {
                "name": measure.WORKLOAD_NAME,
                "bytes": len(measure.WORKLOAD),
                "sha256": hashlib.sha256(measure.WORKLOAD).hexdigest(),
            },
        )
        digest, size = measure.sha256_file(self.shell)
        self.assertEqual(report["executable"], {"sha256": digest, "bytes": size})
        self.assertIn("model", report["cpu"])
        self.assertIsInstance(report["cpu"]["logical_cpus"], int)

    def test_repetitions_and_medians_are_consistent(self):
        report = measure.measure(self.shell)
        reps = report["repetitions"]
        self.assertEqual([r["repetition"] for r in reps], [1, 2, 3])
        for rep in reps:
            self.assertEqual(rep["exit_code"], 0)
            self.assertGreater(rep["wall_time_ns"], 0)
            self.assertGreater(rep["peak_rss_kib"], 0)
        self.assertEqual(
            report["median"],
            {
                "wall_time_ns": measure.median_int([r["wall_time_ns"] for r in reps]),
                "peak_rss_kib": measure.median_int([r["peak_rss_kib"] for r in reps]),
            },
        )

    def test_report_contains_no_paths_or_private_fields(self):
        report = measure.measure(self.shell)
        text = json.dumps(report)
        self.assertNotIn(str(self.dir), text)
        for value in leaves(report):
            if isinstance(value, str):
                self.assertFalse(value.startswith("/"), value)

    def test_unparseable_build_info_fails_the_measurement(self):
        shell = write_shell(self.dir, PROTOCOL_SH, build_info="not a build line")
        with self.assertRaises(MeasureError):
            measure.measure(shell)

    def test_missing_binary_fails_before_any_run(self):
        with self.assertRaises(MeasureError):
            measure.measure(self.dir / "missing-shell")
        self.assertFalse(self.log.exists())


class CommandLineTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def test_writes_the_report_and_exits_zero(self):
        shell = write_shell(self.dir, PROTOCOL_SH)
        out = self.dir / "report.json"
        with contextlib.redirect_stderr(io.StringIO()):
            status = measure.main(["--binary", str(shell), "--out", str(out)])
        self.assertEqual(status, 0)
        self.assertEqual(json.loads(out.read_text())["schema"], measure.SCHEMA)

    def test_failure_exits_one_and_writes_no_report(self):
        shell = write_shell(self.dir, "exit 1")
        out = self.dir / "report.json"
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            status = measure.main(["--binary", str(shell), "--out", str(out)])
        self.assertEqual(status, 1)
        self.assertIn("repetition 1", stderr.getvalue())
        self.assertFalse(out.exists())

    def test_binary_and_out_are_required(self):
        for argv in (["--out", "x.json"], ["--binary", "shell"]):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as caught:
                    measure.main(argv)
                self.assertEqual(caught.exception.code, 2)


class HostTests(unittest.TestCase):
    def test_host_is_the_only_supported_platform_for_real_runs(self):
        # Keeps the CLI tests honest: they only pass on Linux x86-64.
        self.assertEqual((platform.system(), platform.machine()), ("Linux", "x86_64"))


if __name__ == "__main__":
    unittest.main()

"""Measure the start-up time and peak memory of the Boa compatibility shell.

The tool runs the shell three times on one fixed script. Each run is a fresh
process. It checks the output and the exit status of every run, then writes
one JSON report. The report holds measurements and descriptions of the build,
the workload and the CPU. It holds no path, host name, user name or
environment value.

Usage:
    python xtask/compat/measure.py --binary PATH --out FILE

Requires Linux x86-64 and Python 3.11 or later. Uses only the standard library.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass
from pathlib import Path

SCHEMA = "echeeweb.compat.boa-measure/1"
REPETITIONS = 3
TIMEOUT_S = 30.0
OUTPUT_LIMIT = 1 << 20  # bytes kept from each output stream
DRAIN_S = 5.0  # longest wait for output pipes after the shell exits
POLL_MIN_S = 0.0002
POLL_MAX_S = 0.002
WORKLOAD_NAME = "minimal-success-script"
WORKLOAD = b"let x = 1 + 2;\n"
EXPECTED_STDOUT = (
    b"@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n"
    b"@@STAGE jobs ok\n@@DONE {}\n"
)
CHILD_ENV = {"TZ": "UTC", "LC_ALL": "C.UTF-8"}

BUILD_INFO = re.compile(
    r"(rustc \S+ \([^()]*\)) target=(\S+) profile=(\S+) opt-level=(\S+)"
)
VERSION = re.compile(r"(compat-boa-shell) (\d+\.\d+\.\d+)")


class MeasureError(Exception):
    """A check failed. The message names the check and contains no path."""


@dataclass(frozen=True)
class Run:
    returncode: int
    stdout: bytes
    stderr: bytes
    wall_time_ns: int
    peak_rss_kib: int


class _Pipe(threading.Thread):
    """Reads one child stream. It keeps at most OUTPUT_LIMIT bytes and drains the rest."""

    def __init__(self, stream):
        super().__init__(daemon=True)
        self._stream = stream
        self.data = b""
        self.overflow = False

    def run(self):
        kept = bytearray()
        while chunk := self._stream.read(65536):
            room = max(0, OUTPUT_LIMIT - len(kept))
            kept += chunk[:room]
            if len(chunk) > room:
                self.overflow = True
        self.data = bytes(kept)


def _execute(argv, cwd, timeout_s):
    """Runs one fresh process. It raises MeasureError on a timeout or an output overflow.

    The wall time runs from before the spawn to the reap, on the monotonic
    clock. Peak RSS is the ru_maxrss that wait4 returns for this child (KiB on Linux).
    """
    started = time.monotonic_ns()
    try:
        child = subprocess.Popen(
            argv,
            cwd=cwd,
            env=CHILD_ENV,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    except OSError:
        raise MeasureError("cannot start the shell") from None
    pipes = (_Pipe(child.stdout), _Pipe(child.stderr))
    for pipe in pipes:
        pipe.start()
    deadline = started + round(timeout_s * 1e9)
    timed_out = False
    reaped = False
    delay = POLL_MIN_S
    try:
        # Poll with WNOHANG and call wait4 ourselves. Popen.poll or kill would reap the child first.
        while True:
            pid, status, usage = os.wait4(child.pid, os.WNOHANG)
            if pid == child.pid:
                reaped = True
                break
            if not timed_out and time.monotonic_ns() >= deadline:
                timed_out = True
                os.kill(child.pid, signal.SIGKILL)
            time.sleep(delay)
            delay = min(delay * 2, POLL_MAX_S)
    finally:
        if not reaped:
            os.kill(child.pid, signal.SIGKILL)
            os.wait4(child.pid, 0)
    finished = time.monotonic_ns()
    child.returncode = os.waitstatus_to_exitcode(status)
    for pipe in pipes:
        pipe.join(DRAIN_S)
    if any(pipe.is_alive() for pipe in pipes):
        raise MeasureError("output stayed open after the shell exited")
    child.stdout.close()
    child.stderr.close()
    if timed_out:
        raise MeasureError(f"the shell timed out after {timeout_s:g} s")
    if any(pipe.overflow for pipe in pipes):
        raise MeasureError("the shell wrote more than the output limit")
    return Run(
        returncode=child.returncode,
        stdout=pipes[0].data,
        stderr=pipes[1].data,
        wall_time_ns=finished - started,
        peak_rss_kib=usage.ru_maxrss,
    )


def check_stdout(stdout: bytes) -> None:
    if stdout != EXPECTED_STDOUT:
        raise MeasureError("the shell output does not match the success protocol")


def check_run(run: Run) -> None:
    if run.returncode != 0:
        raise MeasureError(f"the shell exited with status {run.returncode}")
    if run.stderr:
        raise MeasureError("the shell wrote to stderr")
    check_stdout(run.stdout)
    if run.wall_time_ns <= 0:
        raise MeasureError("the wall time is not positive")
    if run.peak_rss_kib <= 0:
        raise MeasureError("the peak RSS is not positive")


def check_platform(system: str, machine: str) -> dict:
    if (system, machine) != ("Linux", "x86_64"):
        raise MeasureError("this tool runs on Linux x86-64 only")
    return {"os": "linux", "arch": "x86_64"}


def check_python(version_info) -> None:
    if tuple(version_info[:2]) < (3, 11):
        raise MeasureError("Python 3.11 or later is required")


def parse_build_info(text: str) -> dict:
    match = BUILD_INFO.fullmatch(text.strip())
    if not match:
        raise MeasureError("unexpected --build-info output")
    rustc, target, profile, opt_level = match.groups()
    return {
        "rustc": rustc,
        "target": target,
        "profile": profile,
        "opt_level": opt_level,
    }


def parse_version(text: str) -> dict:
    match = VERSION.fullmatch(text.strip())
    if not match:
        raise MeasureError("unexpected --version output")
    name, version = match.groups()
    return {"name": name, "version": version}


def parse_cpu_model(cpuinfo: str) -> str | None:
    for line in cpuinfo.splitlines():
        key, separator, value = line.partition(":")
        if separator and key.strip() == "model name":
            return value.strip() or None
    return None


def read_cpu_model() -> str | None:
    try:
        return parse_cpu_model(Path("/proc/cpuinfo").read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError):
        return None


def sha256_file(path: Path) -> tuple[str, int]:
    digest = hashlib.sha256()
    size = 0
    with path.open("rb") as handle:
        while chunk := handle.read(1 << 20):
            digest.update(chunk)
            size += len(chunk)
    return digest.hexdigest(), size


def median_int(values: list[int]) -> int:
    return int(statistics.median(values))


def _capture(binary: Path, flag: str, cwd: Path) -> str:
    run = _execute([str(binary), flag], cwd, TIMEOUT_S)
    if run.returncode != 0 or run.stderr:
        raise MeasureError(f"{flag} failed")
    try:
        return run.stdout.decode("utf-8")
    except UnicodeDecodeError:
        raise MeasureError(f"{flag} output is not UTF-8") from None


def measure(binary: Path) -> dict:
    """Measures the shell at `binary`, and returns the report as a dict."""
    binary = binary.resolve()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise MeasureError("the binary is not an executable file")
    platform_info = check_platform(platform.system(), platform.machine())
    executable_sha, executable_size = sha256_file(binary)
    with tempfile.TemporaryDirectory(prefix="boa-measure-") as tmp:
        work = Path(tmp)
        (work / "workload.js").write_bytes(WORKLOAD)
        build = parse_build_info(_capture(binary, "--build-info", work))
        crate = parse_version(_capture(binary, "--version", work))
        repetitions = []
        for number in range(1, REPETITIONS + 1):
            try:
                run = _execute([str(binary), "workload.js"], work, TIMEOUT_S)
                check_run(run)
            except MeasureError as error:
                raise MeasureError(f"repetition {number}: {error}") from None
            repetitions.append(
                {
                    "repetition": number,
                    "exit_code": run.returncode,
                    "wall_time_ns": run.wall_time_ns,
                    "peak_rss_kib": run.peak_rss_kib,
                }
            )
    return {
        "schema": SCHEMA,
        "workload": {
            "name": WORKLOAD_NAME,
            "bytes": len(WORKLOAD),
            "sha256": hashlib.sha256(WORKLOAD).hexdigest(),
        },
        "platform": platform_info,
        "cpu": {"model": read_cpu_model(), "logical_cpus": os.cpu_count()},
        "build": build,
        "executable": {"sha256": executable_sha, "bytes": executable_size},
        "crate": crate,
        "method": {
            "repetitions": REPETITIONS,
            "fresh_process_per_repetition": True,
            "timeout_s": TIMEOUT_S,
            "output_limit_bytes": OUTPUT_LIMIT,
            "wall_clock": "time.monotonic_ns, from before spawn to reap",
            "peak_rss": "wait4 ru_maxrss, KiB",
            "median": "statistics.median, rounded down",
        },
        "repetitions": repetitions,
        "median": {
            "wall_time_ns": median_int([r["wall_time_ns"] for r in repetitions]),
            "peak_rss_kib": median_int([r["peak_rss_kib"] for r in repetitions]),
        },
    }


def _write_report(out: Path, report: dict) -> None:
    partial = out.with_name(out.name + ".partial")
    partial.write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    os.replace(partial, out)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(
        description="Measure start-up time and peak RSS of the Boa compatibility shell."
    )
    parser.add_argument(
        "--binary", required=True, type=Path, help="the compat-boa-shell executable"
    )
    parser.add_argument(
        "--out", required=True, type=Path, help="the JSON report to write"
    )
    args = parser.parse_args(argv)
    try:
        check_python(sys.version_info)
        report = measure(args.binary)
    except MeasureError as error:
        print(f"measure: {error}", file=sys.stderr)
        return 1
    try:
        _write_report(args.out, report)
    except OSError as error:
        print(f"measure: cannot write the report: {error.strerror}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

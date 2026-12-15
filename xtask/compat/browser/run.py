"""Run the local browser suite. See the compatibility guide before use."""

import argparse
import hashlib
import json
import os
import platform
import subprocess
import sys
import time
import tomllib
from collections import Counter
from contextlib import nullcontext
from dataclasses import asdict
from datetime import UTC, datetime
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4

from drivers import backend_flags, browser_flags, candidate, candidate_flags, reference
from fixtures import HERE, ROOT, digest, inputs, origins
from suite import CASES, REF, assess, exercise


def canonical(value):
    return json.dumps(
        value, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode()


def utc():
    return datetime.now(UTC).isoformat()


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True, timeout=15).strip()


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def config(args, files):
    pins = tomllib.loads((HERE.parent / "pins.toml").read_text())
    pin = next(p for p in pins["runner"] if p["id"] == args.runner)
    wpt = next(p for p in pins["corpus"] if p["id"] == "wpt")
    version = output(args.binary, *backend_flags(args.backend), "--version")
    candidate_run = args.runner == "echeeweb"
    if not candidate_run and version.split()[-1] != pin["version"]:
        raise ValueError(f"expected {pin['version']}, found {version}")
    if candidate_run and not version.startswith("echeeweb "):
        raise ValueError("unexpected candidate binary")
    flags = browser_flags(args.runner, args.mode, args.backend)
    fonts = ROOT / "crates/echeeweb-fonts/assets"
    return {
        "schema": "echeeweb.compat.browser-input/1",
        "candidate_rev": output("git", "rev-parse", "HEAD"),
        "dirty": bool(output("git", "status", "--porcelain")),
        "mode": args.mode,
        "runner": {
            "id": args.runner,
            "version": version,
            "version_probe": version,
            "flags": flags,
            "source_rev": "unknown" if candidate_run else pin["revision"],
            "artifact_sha256": sha(args.binary),
            "toolchain": None,
        },
        "driver": None
        if candidate_run
        else {
            "version": output(args.driver, "--version").splitlines()[0],
            "sha256": sha(args.driver),
        },
        "command": ["$BINARY", *flags]
        if candidate_run
        else ["$WEBDRIVER", "$BINARY", *flags],
        "env": {"TZ": "UTC", "LC_ALL": "C.UTF-8"},
        "seed": {"mode": "uncontrolled"},
        "host": {
            "os": platform.system(),
            "kernel": platform.release(),
            "cpu": platform.processor() or platform.machine() or "unknown",
            "arch": platform.machine(),
            "libc": " ".join(platform.libc_ver()),
            "display": "X11" if args.mode == "headed" else "none",
            "viewport": "1280x900",
            "dpr": "1",
            "color_scheme": "light",
            "font_set_sha256": digest(
                canonical({p.name: sha(p) for p in sorted(fonts.glob("*.ttf"))})
            )
            if candidate_run
            else digest(
                canonical(
                    sorted(output("fc-list", ":", "family", "style").splitlines())
                )
            ),
        },
        "wpt": wpt,
        "source_archive": None if candidate_run else pin["sha256"],
        "python": platform.python_version(),
        "repetitions": 3,
        "cases": [
            dict(
                **asdict(c),
                arguments=candidate_flags(args.mode, c.history, "$URL", args.backend)
                if candidate_run
                else flags,
            )
            for c in CASES
        ],
        "files": {name: digest(data) for name, data in files.items()},
        "harness": {p.name: sha(p) for p in HERE.glob("*.py")},
    }


def save(out, folder, name, data):
    path = folder / name
    path.write_bytes(data)
    return {
        "kind": path.suffix[1:],
        "path": path.relative_to(out).as_posix(),
        "sha256": digest(data),
    }


def normalize(url, urls):
    for name, base in urls.items():
        if url.startswith(base + "/"):
            return name + url[len(base) :]
    return "unexpected-origin"


def run_case(args, work, urls, requests, ref, folder, case):
    requests.clear()
    url = urls[case.origin] + case.path
    with (
        nullcontext(ref) if ref else candidate(args, work, url, case.history)
    ) as browser:
        snap, network, back = exercise(browser, case, urls, requests)
    if not ref:
        # Wait for the child and its diagnostics reader before checking errors.
        snap.error = browser.error.is_set()
    captured = {"page": snap}
    if back:
        captured["back"] = back
    if case.name == "wpt-br":
        with (
            nullcontext(ref)
            if ref
            else candidate(args, work, urls["main"] + REF.path, False)
        ) as browser:
            captured["reference"] = exercise(browser, REF, urls, requests)[0]
    checks, text, error = assess(
        case, snap, urls, network, back, captured.get("reference")
    )
    folder.mkdir()
    artifacts = [save(args.out, folder, "requests.json", canonical(requests))]
    events = [{"event": "navigation", "requests": network, "action": case.action}]
    for name, shot in captured.items():
        artifacts.append(save(args.out, folder, name + ".html", shot.dom.encode()))
        artifacts.append(save(args.out, folder, name + ".png", shot.png))
        events.append(
            {"event": name, "url": normalize(shot.url, urls), "tabs": shot.tabs}
        )
    if case.name == "checkpoint":
        events.append(
            {
                "event": "checkpoint",
                "error": "checkpoint-test" if error else None,
                "mutations": text.split("-"),
            }
        )
    events.append({"event": "assertions", "checks": checks})
    # Preserve the observable string as UTF-16 code units, including surrogates.
    graph = {
        "root": {
            "kind": "string",
            "value": text.encode("utf-16-be", errors="surrogatepass").hex(),
        },
        "symbols": [],
        "objects": [],
    }
    failed = [key for key, ok in checks.items() if not ok]
    return {
        "outcome": "incorrect_result" if failed else "pass",
        "detail": ", ".join(failed) or None,
        "observation": graph,
        "observation_sha256": digest(canonical(graph)),
        "artifacts": artifacts,
        "trace": events,
    }


def repetition(args, cfg, rep):
    header = {
        k: cfg[k]
        for k in (
            "candidate_rev",
            "dirty",
            "mode",
            "runner",
            "host",
            "command",
            "env",
            "seed",
        )
    }
    header.update(
        record="run",
        schema="echeeweb.compat.run/2",
        run_id=uuid4().hex,
        input_sha256=digest(canonical(cfg)),
        repetition=rep,
        started_at=utc(),
    )
    records = []
    folder = args.out / f"rep-{rep}"
    folder.mkdir()
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        with (
            origins(args.files, work) as (urls, requests),
            (
                nullcontext() if args.runner == "echeeweb" else reference(args, work)
            ) as ref,
        ):
            for case in CASES:
                start = time.monotonic()
                recipe = {
                    "case": asdict(case),
                    "files": cfg["files"],
                    "server": cfg["harness"]["fixtures.py"],
                }
                data = canonical(recipe)
                fixture = digest(data)
                (args.out / "inputs" / fixture).write_bytes(data)
                case_id = "browser/" + case.name
                row = {
                    "record": "case",
                    "case_id": case_id,
                    "features": [case.name],
                    "fixture_sha256": fixture,
                    "variant": {
                        "kind": "browser",
                        "name": case.name,
                        "parameters": {"viewport": "1280x900"},
                    },
                    "expected": {
                        "phase": "none",
                        "error_type": None,
                        "assertion": case.expected or "match reference",
                    },
                    "observed_phase": "none",
                }
                try:
                    result = run_case(
                        args, work, urls, requests, ref, folder / case.name, case
                    )
                except Exception as exc:  # noqa: BLE001 - isolate individual adapter failures
                    # Do not persist process output, endpoint addresses, or profile paths.
                    failure_dir = folder / case.name
                    failure_dir.mkdir(exist_ok=True)
                    result = {
                        "outcome": "timeout"
                        if isinstance(exc, (TimeoutError, subprocess.TimeoutExpired))
                        else "fixture_failure",
                        "detail": type(exc).__name__,
                        "trace": [],
                        "observation": None,
                        "observation_sha256": None,
                        "artifacts": [
                            save(
                                args.out,
                                failure_dir,
                                "requests.json",
                                canonical(requests),
                            )
                        ],
                    }
                    if args.verbose:
                        print(case_id, type(exc).__name__, file=sys.stderr)
                row.update(result, duration_ms=int((time.monotonic() - start) * 1000))
                records.append(row)
                print(rep, case_id, row["outcome"], row["detail"] or "", flush=True)
    header["finished_at"] = utc()
    counts = Counter(r["outcome"] for r in records)
    log = args.out / f"rep-{rep}.jsonl"
    log.write_bytes(
        b"".join(
            canonical(r) + b"\n"
            for r in [header, *records, {"record": "summary", "counts": counts}]
        )
    )
    subprocess.run([args.validator, "compat-validate", log], check=True, timeout=15)
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--runner", choices=["echeeweb", "chrome", "firefox"], required=True
    )
    parser.add_argument(
        "--backend", choices=["boa", "boacam"], help="ECHeeweb only (default: boa)"
    )
    parser.add_argument("--mode", choices=["headed", "headless"], required=True)
    for name in ("binary", "driver", "wpt", "out", "validator"):
        parser.add_argument("--" + name, type=Path, required=name != "driver")
    parser.add_argument("--verbose", action="store_true")
    args = parser.parse_args()
    if args.runner == "echeeweb":
        args.backend = args.backend or "boa"
    elif args.backend:
        parser.error("--backend applies only to ECHeeweb")
    if args.runner != "echeeweb" and not args.driver:
        parser.error("reference runs require --driver")
    if args.mode == "headed" and not os.environ.get("DISPLAY"):
        parser.error("headed runs require an isolated X11 display")
    for key in ("binary", "driver", "validator"):
        if path := getattr(args, key):
            setattr(args, key, path.resolve(strict=True))
    os.environ.update(TZ="UTC", LC_ALL="C.UTF-8")
    args.files = inputs(args.wpt)
    try:
        cfg = config(args, args.files)
    except subprocess.CalledProcessError as error:
        parser.error(f"browser or driver probe failed (exit {error.returncode})")
    args.out.mkdir(parents=True)
    (args.out / "inputs").mkdir()
    (args.out / "input.json").write_bytes(canonical(cfg))
    for data in args.files.values():
        (args.out / "inputs" / digest(data)).write_bytes(data)
    (args.out / "LICENSE-WPT.md").write_bytes(args.files["/LICENSE.md"])
    counts = [repetition(args, cfg, rep) for rep in (1, 2, 3)]
    # Differences are observations. Missing evidence is a failed invocation.
    return int(any(c["fixture_failure"] or c["timeout"] for c in counts))


if __name__ == "__main__":
    sys.exit(main())

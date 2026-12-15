"""Compare complete compat/2 runs. Never promote an observation to a pass."""

import argparse
import hashlib
import json
import re
import subprocess
import tomllib
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PINS = tomllib.loads((HERE / "pins.toml").read_text())
RUNNERS = {r["id"]: r for r in PINS["runner"]}
CORPORA = {r["id"]: r for r in PINS["corpus"]}
MODES = ("headed", "headless")
SHELLS = ("boa", "spidermonkey", "d8")
BROWSERS = ("chrome", "firefox", "echeeweb")
MATRIX = [*SHELLS, *(f"{r}-{mode}" for mode in MODES for r in BROWSERS)]
REPS = (1, 2, 3)
D8_PHASE = {"module-parse", "module-resolution", "module-runtime", "parse", "runtime"}
URL = "https://github.com/OpenHATOS/ECHeeweb/"
EVIDENCE = {
    "#106": URL + "issues/106#issuecomment-7716000082",
    "#107": URL + "pull/108",
    "#83": URL + "issues/83#issuecomment-7722402152",
    "#93": URL + "issues/93#issuecomment-7722363774",
}
OUTCOMES = (
    "pass",
    "incorrect_result",
    "unsupported_feature",
    "expected_failure",
    "crash",
    "timeout",
    "fixture_failure",
    "unavailable",
)
# Event order and type tags are significant. Wall times, artifact paths and
# paint encodings vary, so compare assertion results instead of image bytes.
FIELDS = (
    "case_id",
    "fixture_sha256",
    "variant",
    "features",
    "expected",
    "observed_phase",
    "outcome",
    "observation",
    "observation_sha256",
    "trace",
    "detail",
)


def read(path):
    return json.loads(path.read_bytes())


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def digest(value):
    return hashlib.sha256(
        json.dumps(
            value,
            sort_keys=True,
            separators=(",", ":"),
            ensure_ascii=False,
            allow_nan=False,
        ).encode()
    ).hexdigest()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def calibrations(cfg, reports):
    require(len(reports) == 3, "missing calibration")
    names = [probe[0] for probe in cfg["calibration"]]
    require(len(names) == len(set(names)) == 16, "probe inventory")
    d8 = cfg["runner"]["id"] == "d8"
    for i, c in enumerate(reports, 1):
        require(
            c["repetition"] == i and c["probes"] == reports[0]["probes"],
            "calibration drift",
        )
        require([p["probe"] for p in c["probes"]] == names, "missing probe")
        for p in c["probes"]:
            require(
                p["exit_success"] and not p["timeout"] and not p["output_limit"],
                "unhealthy probe",
            )
        failed = {p["probe"] for p in c["probes"] if not p["passed"]}
        require(failed == (D8_PHASE if d8 else set()), "unexpected failed calibration")
        for k in (
            "module",
            "async",
            "prelude_delivery_calibrated",
            "script_semantics_calibrated",
            "module_phase_calibrated",
            "script_phase_calibrated",
        ):
            require(
                c[k] is (not (d8 and k.endswith("_phase_calibrated"))),
                f"invalid calibration: {k}",
            )
    return sorted(failed)


def verify_input(cfg, name, rev):
    runner, _, mode = name.partition("-")
    meta = cfg["runner"]
    pin = RUNNERS[runner]
    require(
        meta["id"] == runner
        and cfg.get("mode", "") == mode
        and cfg["repetitions"] == 3,
        "runner or mode mismatch",
    )
    require(
        cfg["dirty"] is False
        and cfg["candidate_rev"] == rev
        and re.fullmatch("[0-9a-f]{40}", rev),
        "dirty or stale checkout",
    )
    require(
        meta["version"]
        and meta["version"] == meta["version_probe"]
        and re.fullmatch("[0-9a-f]{64}", meta["artifact_sha256"]),
        "missing binary provenance",
    )
    if pin["role"] == "reference":
        require(
            meta["source_rev"] == pin["revision"]
            and meta["version"].endswith(pin["version"]),
            "reference revision",
        )
    require(
        cfg["host"]["arch"] == "x86_64"
        and cfg["host"]["os"].lower() == "linux"
        and cfg["host"]["kernel"]
        and cfg["host"]["libc"],
        "host provenance",
    )
    if mode:
        require(
            cfg["wpt"] == CORPORA["wpt"]
            and cfg["schema"] == "echeeweb.compat.browser-input/1",
            "WPT or browser schema mismatch",
        )
        if runner == "echeeweb":
            prefix = ["--compat-backend", "boa"]
            require(
                meta["flags"][:2] == prefix
                and cfg["command"] == ["$BINARY", *meta["flags"]]
                and cfg["cases"]
                and all(c["arguments"][:2] == prefix for c in cfg["cases"]),
                "expected explicit Boa browser backend",
            )
        else:
            require(
                cfg["source_archive"] == pin["sha256"]
                and cfg["driver"]["version"]
                and re.fullmatch("[0-9a-f]{64}", cfg["driver"]["sha256"]),
                "browser provenance",
            )
        require(
            cfg["harness"] == {p.name: sha(p) for p in (HERE / "browser").glob("*.py")},
            "browser harness mismatch",
        )
    else:
        require(
            cfg["schema"] == "echeeweb.compat.shell-input/2"
            and cfg["test262_revision"] == CORPORA["test262"]["revision"],
            "Test262 or shell schema mismatch",
        )
        require(
            cfg["suite"] == (HERE / "shell.toml").read_text()
            and cfg["pins_toml"] == (HERE / "pins.toml").read_text(),
            "stale suite",
        )
        require(
            cfg["matched_paths"] == len(cfg["paths"]) == len(cfg["selection"])
            and sorted(p["path"] for p in cfg["paths"]) == sorted(cfg["selection"])
            and not any(p["excluded"] for p in cfg["paths"])
            and not any(
                cfg[k]
                for k in ("truncated", "omitted_variants", "omitted_paths", "excluded")
            ),
            "incomplete selection",
        )
        if runner != "boa":
            require(
                cfg["driver_sha256"] == sha(HERE / "harness" / f"driver-{runner}.js"),
                "stale shell driver",
            )
        else:
            require(meta["toolchain"], "missing Boa build information")


def normalize(rows, ids):
    require(
        [r["case_id"] for r in rows] == ids and len(set(ids)) == len(ids),
        "case identity or order drift",
    )
    result = {}
    for r in rows:
        key = r["case_id"]
        require(
            r["trace"]
            and r["observation"] is not None
            and r["observation_sha256"] == digest(r["observation"]),
            f"missing or invalid evidence: {key}",
        )
        result[key] = {field: r[field] for field in FIELDS}
        # Same narrow allowance as browser/suite.py::assess. Keep the original
        # trace in the log and only normalize the concurrent harness pair.
        if key in ("browser/wpt-doctype", "browser/wpt-child"):
            nav, *later = r["trace"]
            requests = nav["requests"]
            if len(requests) == 3 and {q["path"] for q in requests[1:]} == {
                "/resources/testharness.js",
                "/resources/testharnessreport.js",
            }:
                ordered = [requests[0], *sorted(requests[1:], key=lambda q: q["path"])]
                result[key]["trace"] = [{**nav, "requests": ordered}, *later]
    return result


def read_run(folder, name, validator, rev):
    cfg = read(folder / "input.json")
    verify_input(cfg, name, rev)
    shell = name in SHELLS
    probes = calibrations(cfg, read(folder / "capabilities.json")) if shell else []
    ids = [c["id"] if shell else "browser/" + c["name"] for c in cfg["cases"]]
    require(len(ids) == (21 if shell else 15), "unexpected suite size")
    inputs = sha(folder / "input.json")
    reports = []
    run_ids = []
    require(
        sorted(p.name for p in folder.glob("rep-*.jsonl"))
        == [f"rep-{i}.jsonl" for i in REPS],
        "repetition inventory",
    )
    for i in REPS:
        path = folder / f"rep-{i}.jsonl"
        subprocess.run(
            [validator, "compat-validate", path],
            check=True,
            timeout=20,
            stdout=subprocess.DEVNULL,
        )
        first, *rows, last = map(json.loads, path.read_bytes().splitlines())
        require(
            first["repetition"] == i
            and first["input_sha256"] == inputs
            and first["mode"] == cfg.get("mode", "shell"),
            "wrong input or repetition",
        )
        for k in ("runner", "command", "host", "candidate_rev", "dirty", "seed", "env"):
            require(
                first[k] == cfg["environment" if shell and k == "env" else k],
                f"header mismatch: {k}",
            )
        require(
            last["counts"] == Counter(r["outcome"] for r in rows), "incorrect totals"
        )
        require(
            first["run_id"] and first["run_id"] not in run_ids,
            "duplicate or missing run ID",
        )
        run_ids.append(first["run_id"])
        current = normalize(rows, ids)
        if reports:
            require(
                current == reports[0],
                f"repetition {i} drift: {[k for k in ids if current[k] != reports[0][k]]}",
            )
        reports.append(current)
    if shell:
        for item in cfg["cases"]:
            require(
                reports[0][item["id"]]["fixture_sha256"] == item["fixture_sha256"],
                "shell fixture mismatch",
            )
    return cfg, reports[0], probes, run_ids


def coverage(rows):
    features = defaultdict(Counter)
    total = Counter()
    for row in rows.values():
        outcome = row["outcome"]
        total[outcome] += 1
        for feature in set(row["features"]) or {"untagged"}:
            features[feature][outcome] += 1
    return {
        "outcomes": {key: total[key] for key in OUTCOMES},
        "features": dict(features),
        "denominator": len(rows),
        "pass_percent": round(100 * total["pass"] / len(rows), 2),
    }


def compare(records, expected):
    errors = []
    for name, rows in records.items():
        approved = expected[name]
        if set(approved) != set(rows):
            errors.append(f"{name}: case inventory changed")
        for key, row in rows.items():
            if approved.get(key) != digest(row):
                errors.append(f"{name}: changed evidence for {key}")
    return errors


def inventory(root, validator, revision):
    fixture = read(HERE / "testdata/baseline.json")
    configs = {}
    records = {}
    expected = {}
    runs = {}
    for name in MATRIX:
        folder = root / name
        replay = name == "d8" and not folder.exists()
        rev = revision
        if replay:
            folder = HERE / "testdata/d8"
            require(
                {f.name: sha(f) for f in folder.iterdir()} == fixture["replay"],
                "invalid d8 recording",
            )
            rev = read(folder / "input.json")["candidate_rev"]
        cfg, rows, failed, run_ids = read_run(folder, name, validator, rev)
        configs[name] = cfg
        records[name] = rows
        key = (
            name
            if name.startswith("echeeweb") or name == "d8"
            else "shell"
            if name in SHELLS
            else "reference"
        )
        expected[name] = fixture[key]
        report = coverage(rows)
        report.update(
            source="recorded" if replay else "executed",
            revision=rev,
            input_sha256=sha(folder / "input.json"),
            runner=cfg["runner"],
            failed_probes=failed,
            run_ids=run_ids,
            log_sha256=[sha(folder / f"rep-{i}.jsonl") for i in REPS],
            gaps={
                k: {"outcome": r["outcome"], "detail": r["detail"]}
                for k, r in rows.items()
                if r["outcome"] != "pass"
            },
        )
        if name in SHELLS:
            report["selection"] = {
                k: cfg[k]
                for k in (
                    "matched_paths",
                    "excluded",
                    "omitted_paths",
                    "omitted_variants",
                )
            }
            report["selection"]["selected_test262_variants"] = sum(
                k.startswith("test262/") for k in rows
            )
            report["selection"]["selected_variants"] = len(rows)
        runs[name] = report

    errors = compare(records, expected)
    # The general-purpose runners cannot infer where a user-supplied
    # executable came from. The collector builds these exact workspace
    # binaries before execution. Bind its source attribution to their hashes.
    for runner, filename in (("boa", "compat-boa-shell"), ("echeeweb", "echeeweb")):
        built = sha(ROOT / "target/debug" / filename)
        for report in runs.values():
            if report["runner"]["id"] == runner:
                require(
                    report["runner"]["artifact_sha256"] == built,
                    "candidate executable changed",
                )
                report["workspace_build"] = {
                    "revision": revision,
                    "artifact_sha256": built,
                    "profile": "dev",
                    "rustc": subprocess.check_output(
                        ["rustc", "--version"], text=True
                    ).strip(),
                    "features": ["compat-fixtures"] if runner == "echeeweb" else [],
                }
    for mode in MODES:
        first = configs[f"chrome-{mode}"]
        for browser in BROWSERS:
            other = configs[f"{browser}-{mode}"]
            require(first["files"] == other["files"], "browser fixture mismatch")
    for name in SHELLS:
        for field in ("selection", "paths", "calibration", "suite", "pins_toml"):
            require(
                configs[name][field] == configs["boa"][field],
                f"{name}: shell input mismatch: {field}",
            )
        for k, row in records[name].items():
            if (
                k not in records["boa"]
                or row["fixture_sha256"] != records["boa"][k]["fixture_sha256"]
            ):
                errors.append(f"{name}: fixture mismatch: {k}")
    metrics = read(root / "measure.json")
    require(
        metrics["executable"]["sha256"] == configs["boa"]["runner"]["artifact_sha256"],
        "Boa metric binary mismatch",
    )
    require(
        metrics["schema"] == "echeeweb.compat.boa-measure/1"
        and metrics["workload"]["sha256"]
        == hashlib.sha256(b"let x = 1 + 2;\n").hexdigest()
        and [m["repetition"] for m in metrics["repetitions"]] == list(REPS),
        "unexpected Boa workload",
    )
    for field in ("wall_time_ns", "peak_rss_kib"):
        require(
            metrics["median"][field]
            == sorted(m[field] for m in metrics["repetitions"])[1],
            "incorrect measurement median",
        )
    require(
        len(metrics["repetitions"]) == 3
        and all(
            m["exit_code"] == 0 and min(m["wall_time_ns"], m["peak_rss_kib"]) > 0
            for m in metrics["repetitions"]
        ),
        "missing Boa measurements",
    )
    return {
        "schema": "echeeweb.compat.baseline/1",
        "revision": revision,
        "runs": runs,
        "errors": errors,
        "evidence": EVIDENCE,
        "boa_measurement": metrics,
        "live": read(HERE / "testdata/live.json"),
        "allowances": [
            "Only the arrival order of testharness.js and testharnessreport.js can vary in wpt-doctype and wpt-child. The preload scanner fetches them concurrently.",
            "d8 reports parse-or-evaluate. Its five unclassified negatives stay fixture failures. Compare each shell with its own protocol stages.",
        ],
    }


def markdown(report):
    lines = [
        "# Boacam characterization",
        "",
        f"Revision `{report['revision']}`. Three repetitions per row. Counts refer to one repetition.",
        "The denominator includes all selected variants, including fixture failures. A feature can occur in more than one group.",
        "",
        "| Runner | Evidence | Pass / selected | Pass % | Incorrect | Fixture failure |",
        "|---|---|---:|---:|---:|---:|",
    ]
    for name, r in report["runs"].items():
        counts = r["outcomes"]
        lines.append(
            f"| {name} | {r['source']} | {counts['pass']} / {r['denominator']} | {r['pass_percent']} | {counts['incorrect_result']} | {counts['fixture_failure']} |"
        )
    selection = report["runs"]["boa"]["selection"]
    lines.extend(
        [
            "",
            "## Shell scope",
            "",
            f"Test262 paths matched {selection['matched_paths']}, excluded {selection['excluded']}, omitted {selection['omitted_paths']}.",
            f"Test262 variants selected {selection['selected_test262_variants']}, omitted {selection['omitted_variants']}. The suite adds two upstream regressions and one local root test.",
            "",
            "## Calibration, allowances and open gaps",
            "",
            *report["allowances"],
            "These measurements do not authorize release exceptions. Compare the full per-feature counts and provenance in baseline.json.",
            "",
        ]
    )
    for name, r in report["runs"].items():
        if r["failed_probes"]:
            lines.append(
                f"- {name} failed calibration probes — " + ", ".join(r["failed_probes"])
            )
        for k, gap in r["gaps"].items():
            reason = (gap["detail"] or gap["outcome"]).split(";")[0]
            lines.append(f"- {name} — `{k}` — {gap['outcome']} ({reason})")
    m = report["boa_measurement"]
    lines.extend(
        [
            "",
            "## Boa startup and memory",
            "",
            f"Three fresh processes ran `{m['workload']['name']}` on {m['platform']['arch']}, {m['build']['profile']} profile.",
            f"Median spawn to exit {m['median']['wall_time_ns']} ns. Median peak RSS {m['median']['peak_rss_kib']} KiB.",
            "",
            "## Live support (historical, outside this gate)",
            "",
            f"[Source]({report['live']['source']}). No public site test ran in this job.",
            "",
            "| Site | Chrome and Firefox | Headed ECHeeweb | Headless ECHeeweb |",
            "|---|---|---|---|",
        ]
    )
    for name, results in report["live"]["sites"].items():
        lines.append("| " + " | ".join([name, *results]) + " |")
    lines.extend(
        [
            "",
            "## Evidence",
            "",
            " · ".join(f"[{k}]({v})" for k, v in EVIDENCE.items()),
            "",
            "## Deterministic gate",
            "",
            *(
                report["errors"]
                or ["All repeated observations match the reviewed baseline."]
            ),
        ]
    )
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--validator", type=Path, default=ROOT / "target/debug/xtask")
    args = parser.parse_args()
    rev = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
    ).strip()
    try:
        report = inventory(args.root, args.validator, rev)
    except (
        ValueError,
        OSError,
        KeyError,
        TypeError,
        IndexError,
        subprocess.SubprocessError,
    ) as exc:
        (args.root / "summary.md").write_text(f"Baseline rejected. {exc}\n")
        raise
    (args.root / "baseline.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n"
    )
    (args.root / "summary.md").write_text(markdown(report))
    return int(bool(report["errors"]))


if __name__ == "__main__":
    raise SystemExit(main())

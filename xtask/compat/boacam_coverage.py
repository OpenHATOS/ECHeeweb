"""Audit built-in and intl402 report variants against the pinned Test262 tree."""

import argparse
import subprocess
import tomllib
from collections import Counter, defaultdict
from pathlib import Path

PINS = tomllib.loads(Path(__file__).with_name("pins.toml").read_text())
BASE = next(c["revision"] for c in PINS["corpus"] if c["id"] == "test262")
DATETIME = "61dc4de40b466df629a796773055b825e7a9e8fe"
REPORTS = {
    "built-ins": """realms shadow array regexp regexp-sets async-functions string typed immutable codec dataview
        keyed primitive object utility date instant duration plain-date plain-time now
        plain-datetime zoned-datetime partial-date generator iterator eval functions
        promise promise-proposals async-iteration from-async async-disposal agents waits
        function-source prototypes uri numeric buffer builtins""".split(),
    "intl402": """realms-intl intl number locale-method time-intl now-intl temporal-intl
        partial-intl dtf-temporal datetime-intl""".split(),
}


def inventory(repo):
    def git(*args):
        return subprocess.check_output(["git", "--no-replace-objects", "-C", repo, *args], text=True).splitlines()

    roots = ["test/" + name for name in REPORTS]
    paths = {p.removeprefix("test/") for p in git("ls-tree", "-r", "--name-only", BASE, *roots)
             if p.endswith(".js") and not p.endswith("_FIXTURE.js")}
    # Read metadata from the pinned objects, independent of local edits.
    metadata = defaultdict(set)
    for row in git("grep", "-E", r"^(flags:.*(onlyStrict|noStrict)| +phase: parse)",
                   BASE, "--", *(root + "/*.js" for root in roots)):
        _, path, field = row.split(":", 2)
        metadata[path.removeprefix("test/")].add(field.strip())
    return {p: variants(" ".join(metadata[p])) for p in paths}


def variants(flags):
    modes = {"strict=false", "strict=true"}
    if "onlyStrict" in flags:
        modes.remove("strict=false")
    if "noStrict" in flags:
        modes.remove("strict=true")
    phases = ["phase=parse"] if "phase: parse" in flags else ["stress=false", "stress=true"]
    return {(mode, phase) for mode in modes for phase in phases}


def check_report(file, suite, expected):
    pin = DATETIME if file.stem == "datetime-intl" else BASE
    seen = defaultdict(set)
    profiles = {}
    with file.open(encoding="utf-8") as report:
        if report.readline().rstrip() != "revision\t" + pin:
            raise ValueError(f"{file}: incorrect Test262 revision")
        for line, row in enumerate(report, 2):
            status, name, mode, phase, *details = row.rstrip().split("\t")
            path = suite + "/" + name
            key = (mode, phase)
            if status != "pass" or key not in expected.get(path, ()) or key in seen[path]:
                raise ValueError(f"{file}:{line}: invalid, failed or duplicate check for {path}")
            if phase == "phase=parse" and details != ["expected=SyntaxError"]:
                raise ValueError(f"{file}:{line}: missing syntax error expectation")
            if phase != "phase=parse" and not any(
                d.startswith("steps=") and d[6:].isdecimal() for d in details
            ):
                raise ValueError(f"{file}:{line}: missing execution statistics")
            markers = [d for d in details if d.startswith("proposal=")]
            if len(markers) > 1 or markers == ["proposal="]:
                raise ValueError(f"{file}:{line}: invalid proposal for {path}")
            profile = markers[0] if markers else "default"
            if file.stem == "promise-proposals" and profile != "proposal=await-dictionary":
                raise ValueError(f"{file}:{line}: missing await-dictionary proposal for {path}")
            if file.stem in {"promise", "async-iteration", "from-async", "async-disposal", "agents", "waits"} and markers:
                raise ValueError(f"{file}:{line}: unexpected proposal for {path}")
            if profiles.setdefault(path, profile) != profile:
                raise ValueError(f"{file}:{line}: inconsistent profiles for {path}")
            seen[path].add(key)
    if not seen:
        raise ValueError(f"{file}: empty report")
    for path, checks in seen.items():
        if checks != expected[path]:
            raise ValueError(f"{file}: missing variants for {path}")
    return profiles


def audit(repo, reports, output):
    expected = inventory(repo)
    covered = defaultdict(set)
    for suite, names in REPORTS.items():
        for name in names:
            files = list(reports.rglob(name + ".tsv"))
            if len(files) != 1:
                raise ValueError(f"Expected one {name}.tsv, found {len(files)}")
            for path, profile in check_report(files[0], suite, expected).items():
                covered[path].add(profile)
    counts = defaultdict(Counter)
    missing = []
    for path, checks in sorted(expected.items()):
        suite, group, *rest = path.split("/")
        if not rest:
            group = "(root)"
        kind = "parse" if any(phase == "phase=parse" for _, phase in checks) else "runtime"
        if path not in covered:
            missing.append(path)
            kind = "missing"
        elif "default" not in covered[path]:
            kind = "proposal"
        counts[suite, group][kind] += 1
    output.mkdir(parents=True, exist_ok=True)
    (output / "missing.txt").write_text("".join(p + "\n" for p in missing))
    with (output / "coverage.tsv").open("w") as table:
        print("suite", "group", "runtime", "parse_only", "proposal_only", "missing", "total", sep="\t", file=table)
        for (suite, group), count in sorted(counts.items()):
            print(suite, group, count["runtime"], count["parse"], count["proposal"], count["missing"],
                  count.total(), sep="\t", file=table)
    for suite in REPORTS:
        rows = [count for (root, _), count in counts.items() if root == suite]
        total = sum(rows, Counter())
        print(suite, total.total(), dict(total))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("test262", "reports", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    audit(args.test262, args.reports, args.output)

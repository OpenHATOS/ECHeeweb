"""Fetch pinned baseline inputs into a new directory. Linux x86-64 tooling."""

import argparse
import hashlib
import subprocess
import tomllib
from pathlib import Path

from browser.fixtures import WPT

HERE = Path(__file__).resolve().parent


def fetch(url, path, expected):
    path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            "curl",
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "180",
            "--retry",
            "2",
            url,
            "-o",
            path,
        ],
        check=True,
    )
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise ValueError(f"digest mismatch: {path.name}")


def acquire(work, test262=None):
    pins = tomllib.loads((HERE / "pins.toml").read_text())
    suite = tomllib.loads((HERE / "shell.toml").read_text())
    runners = {r["id"]: r for r in pins["runner"]}
    corpora = {c["id"]: c for c in pins["corpus"]}
    work.mkdir()
    checkout = work / "test262"
    test = corpora["test262"]
    if test262:
        revision = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=test262, text=True
        ).strip()
        if revision != test["revision"]:
            raise ValueError("wrong Test262 checkout")
        checkout.symlink_to(test262.resolve(strict=True), target_is_directory=True)
    else:
        subprocess.run(["git", "init", "-q", checkout], check=True)
        for args in (
            ["fetch", "--depth=1", test["repo"], test["revision"]],
            ["checkout", "-q", "--detach", test["revision"]],
        ):
            subprocess.run(["git", *args], cwd=checkout, check=True)
    js = runners["spidermonkey"]
    fetch(js["artifact"], work / "js.zip", js["sha256"])
    subprocess.run(["unzip", "-q", "js.zip", "-d", "sm"], cwd=work, check=True)
    for regression in suite["regression"]:
        engine = regression["runner"]
        repo = "v8/v8" if engine == "d8" else "mozilla-firefox/firefox"
        rev = runners[engine]["revision"]
        for key, sha in [("path", "sha256"), ("notice", "notice_sha256")]:
            if key in regression:
                path = regression[key]
                fetch(
                    f"https://raw.githubusercontent.com/{repo}/{rev}/{path}",
                    work / "suite" / Path(path).name,
                    regression[sha],
                )
    wpt = corpora["wpt"]["revision"]
    for path, sha in WPT.items():
        fetch(
            f"https://raw.githubusercontent.com/web-platform-tests/wpt/{wpt}/{path}",
            work / "wpt" / path,
            sha,
        )
    subprocess.run(["bash", HERE / "browser/references.sh", work / "refs"], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("--test262", type=Path, help="use an existing pinned checkout")
    args = parser.parse_args()
    acquire(args.work, args.test262)

"""Explicit, sequential live-site checks. Never serialize remote strings."""

import argparse
import json
import logging
import os
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

from drivers import candidate, reference
from flows import START, Flow, Uncertain
from redact import PaintError, safe_dom, safe_paint
from selenium.common.exceptions import TimeoutException, WebDriverException
from websockets.exceptions import ConnectionClosed

REFERENCES = {
    "chrome": ("chrome-linux64/chrome", "chromedriver-linux64/chromedriver"),
    "firefox": ("firefox/firefox", "geckodriver"),
}


def session(opts, runner, mode, site, work):
    args = SimpleNamespace(mode=mode, runner=runner, binary=opts.binary)
    if runner == "echeeweb":
        return candidate(args, work, START[site], False, live=True)
    binary, driver = REFERENCES[runner]
    args.binary = opts.references / binary
    args.driver = opts.references / driver
    return reference(args, work, live=True)


def attempt(opts, runner, mode, site):
    record = {
        "outcome": "inconclusive",
        "action": "launch",
        "chain": [],
        "script_error": None,
    }
    flow = None
    try:
        with (
            TemporaryDirectory() as tmp,
            session(opts, runner, mode, site, Path(tmp)) as browser,
        ):
            capture = (
                browser.capture
                if runner == "echeeweb"
                else lambda: browser.capture(live=True)
            )
            flow = Flow(browser, capture)
            flow.run(site)
    except Uncertain as e:
        record["reason"] = str(e)
    except (TimeoutError, TimeoutException):
        record["reason"] = "timeout"
    except (OSError, WebDriverException, RuntimeError, ConnectionClosed):
        record["reason"] = "transport"
    except Exception:  # noqa: BLE001 - do not expose untrusted diagnostics
        # Diagnostics can include full URLs, page text and driver arguments.
        record["reason"] = "harness"
    else:
        record.update(outcome="pass", reason="completed")
    if flow:
        record.update(
            action=flow.action,
            chain=flow.chain,
            script_error=flow.browser.error.is_set(),
        )
        if flow.last:
            name = f"{mode}-{runner}-{site}.png"
            record["dom"] = safe_dom(flow.last.dom)
            try:
                data = safe_paint(flow.last.png)
                (opts.out / name).write_bytes(data)
            except (OSError, PaintError):
                record["outcome"] = "inconclusive"
                record["paint_error"] = True
                if record["reason"] == "completed":
                    record["reason"] = "artifact_error"
            else:
                record["paint"] = name
    return record


def compare(records):
    refs = [name for name in REFERENCES if records[name]["outcome"] == "pass"]
    result = "inconclusive"
    candidate_record = records["echeeweb"]
    if len(refs) == len(REFERENCES):
        if candidate_record["outcome"] == "pass":
            result = "pass"
        elif candidate_record["reason"] in ("unexpected_page", "control_unavailable"):
            result = "difference_needs_review"
    return {"completed_references": refs, "comparison": result, "runs": records}


def run(opts):
    opts.out.mkdir(mode=0o700)
    rows = {}
    stopped = set()
    last = {}
    for mode in ("headed", "headless"):
        raw = {site: {} for site in START}
        for runner in (*REFERENCES, "echeeweb"):
            for site in START:
                if site in stopped:
                    record = {
                        "outcome": "inconclusive",
                        "reason": "prior_rate_limit",
                        "action": "skip",
                        "chain": [],
                        "script_error": None,
                    }
                else:
                    if site in last:
                        time.sleep(max(0, 30 - (time.monotonic() - last[site])))
                    record = attempt(opts, runner, mode, site)
                    last[site] = time.monotonic()
                    if record["reason"] == "rate_limit":
                        stopped.add(site)
                raw[site][runner] = record
                print(
                    mode, runner, site, record["action"], record["reason"], flush=True
                )
        rows[mode] = {site: compare(records) for site, records in raw.items()}
    (opts.out / "summary.json").write_text(
        json.dumps({"schema": "boacam-live/1", "modes": rows}, indent=2) + "\n"
    )
    return (
        0
        if all(
            item["comparison"] == "pass"
            for sites in rows.values()
            for item in sites.values()
        )
        else 1
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", action="store_true", required=True)
    for name in ("binary", "references", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    opts = parser.parse_args()
    opts.binary = opts.binary.resolve(strict=True)
    opts.references = opts.references.resolve(strict=True)
    if not os.getenv("DISPLAY"):
        parser.error("use an isolated X display for headed tests")
    os.environ.update(TZ="UTC", LC_ALL="C.UTF-8")
    logging.disable(logging.CRITICAL)
    return run(opts)


if __name__ == "__main__":
    raise SystemExit(main())

"""Reduce the Wikipedia contents check to one loopback link for #93."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

from drivers import candidate
from fixtures import origins
from flows import Flow

PAGE = b"""<!doctype html>
<a href="#History">History</a>
<div style="height:1500px"></div>
<h2 id="History">History</h2>"""


def check(binary, mode):
    args = SimpleNamespace(mode=mode, binary=binary)
    with (
        TemporaryDirectory() as tmp,
        origins({"/article": PAGE}, Path(tmp)) as (urls, _),
    ):
        url = urls["main"] + "/article"
        with candidate(args, Path(tmp), url, False, live=True) as browser:
            browser.start(url)
            flow = Flow(browser, browser.capture)
            flow.wait(lambda p: p.visible("a"))
            flow.click(flow.find("contents", "a"))
            flow.wait(lambda p: p.scroll > 0 and p.visible("h2"))
            fragment = flow.page.url == url + "#History"
            print(mode, "scroll", flow.page.scroll, "fragment", fragment)
            return fragment


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    binary = parser.parse_args().binary.resolve(strict=True)
    results = [check(binary, mode) for mode in ("headed", "headless")]
    raise SystemExit(0 if all(results) else 1)

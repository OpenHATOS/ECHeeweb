"""Deterministic browser cases. All engines receive the same bytes and actions."""

from dataclasses import dataclass
from html.parser import HTMLParser
from io import BytesIO
from time import monotonic, sleep

from fixtures import BR
from PIL import Image, ImageChops


@dataclass(frozen=True)
class Case:
    name: str
    path: str
    expected: str
    action: str = ""
    target: str = ""
    origin: str = "main"
    destination: str = "main"
    via: str = ""

    @property
    def history(self):
        return self.action == "fallback" or bool(self.via)


CASES = [
    Case("checkpoint", "/checkpoint.html", "start-throw-job-next"),
    Case("dom-order", "/dom.html", "dom-ok"),
    Case("layout", "/layout.html", "layout-ok"),
    Case("storage", "/storage.html", "storage-ok"),
    Case("https", "/result.html", "result-ok", origin="secure", destination="secure"),
    Case("form", "/form.html", "result-ok", "submit", "/result.html?q=rust"),
    Case(
        "redirect-http",
        "/links.html",
        "result-ok",
        "http",
        "/result.html",
        via="/redirect",
    ),
    Case(
        "redirect-html",
        "/links.html",
        "result-ok",
        "html",
        "/result.html",
        via="/meta.html",
    ),
    Case(
        "redirect-script",
        "/links.html",
        "result-ok",
        "script",
        "/result.html",
        via="/script.html",
    ),
    Case("fallback-back", "/links.html", "result-ok", "fallback", "/result.html"),
    Case(
        "publisher",
        "/links.html",
        "result-ok",
        "publisher",
        "/result.html",
        destination="publisher",
    ),
    Case(
        "new-tab",
        "/links.html",
        "result-ok",
        "tab",
        "/result.html",
        destination="publisher",
    ),
    Case("wpt-doctype", "/dom/nodes/Document-doctype.html", "wpt-0-0,0"),
    Case(
        "wpt-child", "/dom/nodes/Element-childElementCount-dynamic-add.html", "wpt-0-0"
    ),
    Case("wpt-br", "/" + BR + "br-bidi.html", ""),
]
REF = Case("br-reference", "/" + BR + "br-bidi-ref.html", "")


class Trace(HTMLParser):
    def __init__(self, dom):
        super().__init__()
        self.text = ""
        self.error = ""
        self.active = False
        self.feed(dom)

    def handle_starttag(self, tag, attrs):
        if tag == "p" and dict(attrs).get("id") == "trace":
            self.active = True
            self.error = dict(attrs).get("data-error", "")

    def handle_data(self, data):
        if self.active:
            self.text += data

    def handle_endtag(self, tag):
        if tag == "p":
            self.active = False


def image(snap):
    with Image.open(BytesIO(snap.png)) as png:
        if png.size != (1280, 900):
            raise ValueError(f"unexpected viewport {png.size}")
        return png.convert("RGB")


def assess(case, snap, urls, requests, back=None, ref=None):
    trace = Trace(snap.dom)
    error = snap.error or "checkpoint-test" in trace.error
    target = case.target or case.path
    checks = {
        "url": snap.url == urls[case.destination] + target,
        "contexts": snap.tabs == (2 if case.action == "tab" else 1),
        "text": trace.text == case.expected,
    }
    expected = [(case.origin, case.path, 200)]
    if case.via:
        expected.append(
            (case.origin, case.via, 302 if case.via == "/redirect" else 200)
        )
    if case.target:
        expected.append((case.destination, case.target, 200))
    if case.name in ("wpt-doctype", "wpt-child"):
        expected.extend(
            [
                ("main", "/resources/testharness.js", 200),
                ("main", "/resources/testharnessreport.js", 200),
            ]
        )
    actual = [(r["origin"], r["path"], r["status"]) for r in requests]
    # The preload scanner can race the two WPT requests. Check both once.
    if case.name in ("wpt-doctype", "wpt-child"):
        checks["network"] = actual[:1] == expected[:1] and sorted(actual[1:]) == sorted(
            expected[1:]
        )
    else:
        checks["network"] = actual == expected
    pixels = image(snap)
    checks["nonblank"] = pixels.getcolors(maxcolors=1) is None
    if case.name == "layout":
        # Check the complete box and a white border, independent of font rasterization.
        expected_box = Image.new("RGB", (102, 62), "white")
        expected_box.paste("red", (1, 1, 101, 61))
        diff = ImageChops.difference(pixels.crop((19, 19, 121, 81)), expected_box)
        checks["box"] = all(high <= 2 for _, high in diff.getextrema())
    if case.name == "checkpoint":
        checks["exception"] = error
    if case.history:
        checks["back"] = (
            back is not None
            and back.url == urls["main"] + case.path
            and Trace(back.dom).text == "links-ok"
            and back.tabs == 1
        )
    if case.name == "wpt-br":
        checks["match"] = (
            ref is not None
            and ref.url == urls["main"] + REF.path
            and "A Hebrew letter" in snap.dom
            and "A Hebrew letter" in ref.dom
            and ImageChops.difference(pixels, image(ref)).getbbox() is None
        )
    return checks, trace.text, error


def settled(browser, url):
    deadline = monotonic() + 2
    while True:
        snap = browser.capture()
        if snap.url == url or monotonic() >= deadline:
            return snap
        sleep(0.08)


def exercise(browser, case, urls, requests):
    start = urls[case.origin] + case.path
    browser.start(start)
    if case.action:
        initial = settled(browser, start)
        if initial.url != start:
            raise ValueError("wrong initial URL")
        if case.action == "submit":
            browser.click("field")
            browser.type("rust")
        browser.click(case.action)
    snap = settled(browser, urls[case.destination] + (case.target or case.path))
    navigation = list(requests)
    back = None
    if case.history:
        browser.back()
        back = settled(browser, start)
    return snap, navigation, back

"""Live assertions. Only a fresh viewport hit can supply a click point."""

import time
from urllib.parse import parse_qs, unquote, urljoin, urlsplit

from bs4 import BeautifulSoup
from redact import safe_url

START = {
    "google": "https://www.google.com/",
    "slashdot": "https://slashdot.org/",
    "wikipedia": "https://en.wikipedia.org/wiki/Rust_%28programming_language%29",
    "mdn": "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Promise",
    "github": "https://github.com/rust-lang/rust",
}
QUERY = "Rust programming language"
PUBLISHERS = {
    "arstechnica.com",
    "theregister.com",
    "techcrunch.com",
    "theverge.com",
    "wired.com",
    "bbc.com",
    "reuters.com",
    "engadget.com",
    "tomshardware.com",
    "phoronix.com",
    "eff.org",
    "zdnet.com",
    "nytimes.com",
    "cnbc.com",
    "theguardian.com",
    "techspot.com",
    "scientificamerican.com",
    "gizmodo.com",
    "cnn.com",
    "slashgear.com",
    "thedrive.com",
    "404media.co",
    "extremetech.com",
    "pcmag.com",
    "linuxiac.com",
    "lwn.net",
    "techradar.com",
    "space.com",
    "npr.org",
    "nature.com",
    "newscientist.com",
    "bleepingcomputer.com",
    "macrumors.com",
    "9to5mac.com",
    "cnet.com",
    "washingtonpost.com",
    "apnews.com",
    "politico.com",
    "futurism.com",
    "spectrum.ieee.org",
    "science.org",
    "bloomberg.com",
    "wsj.com",
    "ft.com",
    "abcnews.go.com",
    "nbcnews.com",
    "businessinsider.com",
    "technologyreview.com",
    "techdirt.com",
}


class Uncertain(Exception):
    pass


def label(tag):
    return " ".join(tag.stripped_strings).strip()


def host(url):
    parsed = urlsplit(url)
    if parsed.scheme == "https" and parsed.netloc == parsed.hostname:
        return parsed.hostname.removeprefix("www.")
    return ""


def path(url):
    return unquote(urlsplit(url).path).rstrip("/")


def barrier(soup, url):
    title = label(soup.title).lower() if soup.title else ""
    text = soup.get_text(" ", strip=True)[:3000].lower()
    if "too many requests" in text or "rate limit exceeded" in text:
        return "rate_limit"
    if (
        host(url) == "consent.google.com"
        or "before you continue to google" in text
        or soup.select_one('dialog[open] form[action*="consent"]')
    ):
        return "consent"
    if (
        any(
            x in text
            for x in (
                "unusual traffic from",
                "verify you are human",
                "checking your browser",
                "verify you're human",
                "enable javascript and cookies to continue",
            )
        )
        or title.startswith(
            (
                "just a moment",
                "access denied",
                "robot check",
                "captcha",
                "attention required",
                "security verification",
            )
        )
        or soup.select_one("form#captcha-form")
    ):
        return "challenge"
    if title.startswith(
        (
            "service unavailable",
            "bad gateway",
            "error 5",
            "502",
            "503",
            "504",
            "site not found",
            "problem loading page",
            "privacy error",
            "server not found",
            "connection failed",
            "cannot load page",
        )
    ) or text in ("bad gateway", "forbidden", "service unavailable"):
        return "outage"


class Page:
    def __init__(self, snapshot):
        self.url = snapshot.url
        self.tabs = snapshot.tabs
        self.generation = snapshot.generation
        if snapshot.status == 429:
            raise Uncertain("rate_limit")
        if 500 <= snapshot.status <= 599:
            raise Uncertain("outage")
        self.dom = BeautifulSoup(snapshot.dom, "html.parser")
        reason = barrier(self.dom, self.url)
        if reason:
            raise Uncertain(reason)
        if snapshot.status in (401, 403):
            raise Uncertain("challenge")
        if 400 <= snapshot.status <= 499:
            raise Uncertain("unexpected_response")
        first, *rows = snapshot.layout.splitlines()
        self.scroll = float(first)
        self.boxes = {}
        self.focused = None
        groups = {}
        for row in rows:
            name, index, x, y, w, h, hit, *focus = row.split()
            if name not in groups:
                nodes = self.dom.find_all(name)
                groups[name] = (
                    {
                        int(n["data-fixture-index"]): n
                        for n in nodes
                        if "data-fixture-index" in n.attrs
                    }
                    if snapshot.indexed
                    else nodes
                )
            node = groups[name][int(index)]
            if focus == ["1"]:
                self.focused = node
            self.boxes[id(node)] = (float(x), float(y), float(w), float(h), hit == "1")

    def target(self, node):
        return urljoin(self.url, node.get("href", ""))

    def matches(self, selector, test):
        for node in self.dom.select(selector):
            if id(node) in self.boxes and test(node):
                yield node, self.boxes[id(node)]

    def visible(self, selector, test=lambda n: True):
        for node, (x, y, w, h, hit) in self.matches(selector, test):
            if hit and x < 1280 and y < 900 and x + w > 0 and y + h > 0:
                return node


class Flow:
    def __init__(self, browser, capture):
        self.browser = browser
        self.capture = capture
        self.action = "load"
        self.chain = []
        self.last = None

    def read(self):
        self.last = self.capture()
        self.chain.append([self.action, safe_url(self.last.url), self.last.tabs])
        self.page = Page(self.last)

    def wait(self, condition):
        deadline = time.monotonic() + 5
        while True:
            time.sleep(0.35)
            self.read()
            if condition(self.page):
                return
            if time.monotonic() >= deadline:
                raise Uncertain("unexpected_page")

    def find(self, action, selector, test=lambda n: True, *, scroll=True):
        self.action = action
        for _ in range(7):
            p = self.page
            node = p.visible(selector, test)
            if node:
                return node
            candidates = [
                y
                for _, (_, y, _, h, _) in p.matches(selector, test)
                if y >= 900 or y + h <= 0
            ]
            if not scroll or not candidates:
                break
            dy = min(candidates, key=lambda y: abs(y - 350)) - 350
            self.browser.scroll(max(-3000, min(3000, int(dy))))
            time.sleep(0.45)
            self.read()
        raise Uncertain("control_unavailable")

    def recheck(self, node, *, focused=False):
        previous = self.page
        box = previous.boxes[id(node)]
        self.read()
        current = self.page
        if (previous.url, previous.tabs, previous.generation) != (
            current.url,
            current.tabs,
            current.generation,
        ):
            raise Uncertain("changed_control")

        def identity(control):
            fields = (
                "id",
                "href",
                "target",
                "name",
                "type",
                "aria-label",
                "role",
                "data-fixture-index",
            )
            return tuple(control.get(key) for key in fields), label(
                control
            ) if not focused else ""

        for candidate, rect in current.matches(
            node.name, lambda n: identity(n) == identity(node)
        ):
            if (
                rect == box
                and rect[-1]
                and (not focused or current.focused is candidate)
            ):
                return candidate
        raise Uncertain("changed_control")

    def click(self, node):
        node = self.recheck(node)
        x, y, w, h, _ = self.page.boxes[id(node)]
        px = int((max(0, x) + min(1280, x + w)) / 2)
        py = int((max(0, y) + min(900, y + h)) / 2)
        if not (x <= px < x + w and y <= py < y + h):
            raise Uncertain("control_unavailable")
        self.browser.click_at(px, py)
        return node

    def run(self, site):
        self.browser.start(START[site])
        self.wait(
            lambda p: (
                host(p.url) == host(START[site])
                and path(p.url) == path(START[site])
                and p.tabs == 1
            )
        )
        getattr(self, site)()
        self.action = "complete"

    def google(self):
        field = self.click(self.find("query", "textarea[name=q], input[name=q]"))
        field = self.recheck(field, focused=True)
        self.browser.keys(QUERY)
        self.recheck(field, focused=True)
        self.browser.keys("\ue007")

        def results(p):
            return (
                host(p.url) == "google.com"
                and path(p.url) == "/search"
                and parse_qs(urlsplit(p.url).query).get("q") == [QUERY]
                and p.visible(
                    "#search a[href] h3, #rso a[href] h3", lambda n: bool(label(n))
                )
            )

        self.action = "results"
        self.wait(results)
        node = self.find(
            "result",
            "#search a[href], #rso a[href]",
            lambda n: n.find("h3") and host(self.page.target(n)) == "rust-lang.org",
        )
        target = self.page.target(node)
        self.click(node)
        self.wait(
            lambda p: (
                p.tabs == 1
                and host(p.url) == "rust-lang.org"
                and path(p.url) == path(target)
                and p.visible("h1", lambda n: bool(label(n)))
            )
        )
        self.action = "back"
        self.browser.back()
        self.wait(results)

    def slashdot(self):
        node = self.find(
            "publisher",
            "article .body a[href], article .p a[href], .story-body a[href], article .story-sourcelnk a[href]",
            lambda n: bool(label(n)) and host(self.page.target(n)) in PUBLISHERS,
        )
        publisher = host(self.page.target(node))
        # A site handler can open a new tab even without an HTML target.
        target = node.get("target", "").lower()
        tabs = (
            (2,)
            if target == "_blank"
            else (1,)
            if target in ("_self", "_top", "_parent")
            else (1, 2)
        )
        self.click(node)
        self.wait(
            lambda p: (
                p.tabs in tabs
                and host(p.url) == publisher
                and p.dom.title
                and len(label(p.dom.title)) > 12
            )
        )

        self.find("article", "article p, main p", lambda n: len(label(n)) >= 60)
        if host(self.page.url) != publisher or self.page.tabs not in tabs:
            raise Uncertain("unexpected_page")

    def wikipedia(self):
        source = START["wikipedia"]

        def article(p):
            return host(p.url) == host(source) and path(p.url) == path(source)

        self.find("article", "h1", lambda n: "Rust" in label(n))
        toc = self.find(
            "contents",
            "#mw-panel-toc a[href^='#'], .vector-toc a[href^='#'], #toc a[href^='#']",
            lambda n: (
                n["href"] not in ("#", "#top", "#mw-content-text")
                and self.page.dom.find(id=unquote(n["href"][1:])) is not None
            ),
        )
        fragment = urlsplit(self.page.target(toc)).fragment
        before = self.page.scroll
        self.click(toc)
        self.wait(
            lambda p: (
                article(p)
                and unquote(urlsplit(p.url).fragment) == unquote(fragment)
                and abs(p.scroll - before) > 1
            )
        )
        link = self.find(
            "internal",
            "#mw-content-text p a[href]",
            lambda n: (
                bool(label(n))
                and host(self.page.target(n)) == host(source)
                and path(self.page.target(n)).startswith("/wiki/")
                and ":" not in path(self.page.target(n))
                and path(self.page.target(n)) != path(source)
                and "#" not in n["href"]
            ),
        )
        dest = path(self.page.target(link))
        self.click(link)
        self.wait(
            lambda p: (
                host(p.url) == host(source)
                and path(p.url) == dest
                and p.visible(
                    "h1",
                    lambda n: (
                        label(n).casefold() == dest[6:].replace("_", " ").casefold()
                    ),
                )
            )
        )
        self.action = "back"
        self.browser.back()
        self.wait(
            lambda p: (
                article(p)
                and p.visible("h1, #mw-content-text p", lambda n: bool(label(n)))
            )
        )

    def mdn(self):
        self.find("heading", "h1", lambda n: label(n) == "Promise")
        self.find(
            "example",
            "main pre, article pre, mdn-code-example",
            lambda n: "Promise" in label(n),
        )
        dest = path(START["mdn"]) + "/all"
        node = self.find(
            "method",
            "a[href]",
            lambda n: (
                host(self.page.target(n)) == "developer.mozilla.org"
                and path(self.page.target(n)) == dest
            ),
        )
        self.click(node)
        self.wait(
            lambda p: (
                host(p.url) == "developer.mozilla.org"
                and path(p.url) == dest
                and p.visible("h1", lambda n: "Promise.all()" in label(n))
            )
        )

    def github(self):
        def menu(p):
            return p.visible(
                'input[value*="github.com/rust-lang/rust.git"],button[aria-label*="Copy URL"],button[aria-label*="Copy url"]'
            )

        button = self.find(
            "code",
            "button, summary",
            lambda n: label(n) == "Code" or n.get("aria-label") == "Code",
        )
        if menu(self.page):
            raise Uncertain("unexpected_page")
        self.click(button)
        self.wait(menu)
        self.action = "escape"
        self.browser.keys("\ue00c")
        self.wait(
            lambda p: (
                p.url.rstrip("/") == START["github"]
                and not menu(p)
                and p.visible(
                    "button, summary",
                    lambda n: label(n) == "Code" or n.get("aria-label") == "Code",
                )
            )
        )
        node = self.find(
            "readme",
            "a[href]",
            lambda n: (
                host(self.page.target(n)) == "github.com"
                and path(self.page.target(n)).startswith("/rust-lang/rust/blob/")
                and path(self.page.target(n)).endswith("/README.md")
            ),
        )
        dest = path(self.page.target(node))
        self.click(node)
        self.wait(
            lambda p: (
                host(p.url) == "github.com"
                and path(p.url) == dest
                and p.visible(
                    "article p, article h1, article h2", lambda n: "Rust" in label(n)
                )
            )
        )

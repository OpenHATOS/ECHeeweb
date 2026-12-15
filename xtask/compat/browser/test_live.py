"""Offline live-flow contract tests. No public requests."""

import os
import unittest
from contextlib import nullcontext
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

from bs4 import BeautifulSoup
from drivers import Snapshot, Window, candidate
from fixtures import origins
from flows import QUERY, START, Flow, Page, Uncertain
from live import attempt, compare, run


def frame(url, markup, scroll=0, tabs=1, hit=1):
    dom = BeautifulSoup(markup, "html.parser")
    layout = [str(scroll)]
    for tag in ("input", "a", "button", "h1", "h3", "p", "pre"):
        layout.extend(
            f"{tag} {i} 10 20 100 30 {hit} {int(tag == 'input')}"
            for i, _ in enumerate(dom.find_all(tag))
        )
    return Snapshot(markup, url, tabs, b"", layout="\n".join(layout))


class Contract(unittest.TestCase):
    def play(self, site, *frames):
        browser = Mock()
        # Repeat the frame for each pre-input validation.
        reads = {
            "google": [4, 2, 1, 1],
            "wikipedia": [2, 2, 1, 1],
            "github": [2, 1, 2, 1],
            "mdn": [2, 1],
            "slashdot": [2, 1],
        }
        stream = iter(s for i, s in enumerate(frames) for _ in range(reads[site][i]))
        flow = Flow(browser, stream.__next__)
        with patch("flows.time.sleep", return_value=None):
            flow.run(site)
        self.assertEqual(flow.action, "complete")
        browser.start.assert_called_once_with(START[site])
        return browser

    def test_blank_429_stops(self):
        snap = frame(START["google"], "")
        snap.status = 429
        with self.assertRaisesRegex(Uncertain, "rate_limit"):
            Page(snap)

    def test_empty_server_error_is_inconclusive(self):
        for code, reason in [
            (403, "challenge"),
            (404, "unexpected_response"),
            (500, "outage"),
            (503, "outage"),
            (599, "outage"),
        ]:
            snap = frame(START["google"], "")
            snap.status = code
            with self.assertRaisesRegex(Uncertain, reason):
                Page(snap)

    def test_stale_and_subpixel_controls_do_not_receive_clicks(self):
        browser = Mock()
        url = START["github"]
        code = frame(url, "<button>Code</button>")
        replacement = frame(url, "<button>Accept</button>")
        narrow = frame(url, code.dom)
        narrow.layout = "0\nbutton 0 11.3 20 0.2 30 1"
        for initial, next_frame in [(code, replacement), (narrow, narrow)]:
            flow = Flow(browser, iter([initial, next_frame]).__next__)
            flow.read()
            with self.assertRaises(Uncertain):
                flow.click(flow.find("code", "button"))
        browser.click_at.assert_not_called()

    def test_bad_paint_preserves_report(self):
        browser = Mock()
        browser.capture.return_value = frame(START["google"], "<title>captcha</title>")
        with (
            TemporaryDirectory() as tmp,
            patch("live.session", return_value=nullcontext(browser)),
        ):
            opts = SimpleNamespace(out=Path(tmp))
            record = attempt(opts, "chrome", "headed", "google")
            self.assertTrue(record["paint_error"])
            self.assertEqual(record["reason"], "challenge")
            self.assertEqual(list(opts.out.iterdir()), [])

    def test_inert_button_cannot_shift_visible_index(self):
        snap = Snapshot(
            '<template><button>Unused</button></template><button data-fixture-index="0">Code</button>',
            START["github"],
            1,
            b"",
            layout="0\nbutton 0 10 20 100 30 1",
            indexed=True,
        )
        self.assertEqual(Page(snap).visible("button").text, "Code")

    def test_shadow_example_must_have_a_box(self):
        url = START["mdn"]
        snap = Snapshot(
            "<h1>Promise</h1><mdn-code-example>new Promise()</mdn-code-example>",
            url,
            1,
            b"",
            layout="0\nh1 0 10 10 100 50 1",
        )
        with self.assertRaisesRegex(Uncertain, "control_unavailable"):
            self.play("mdn", snap)
        snap.layout += "\nmdn-code-example 0 10 90 200 100 1"
        self.assertTrue(Page(snap).visible("mdn-code-example"))

    def test_window_query_preserves_first_post_input_outage(self):
        browser = Window(None, None)
        browser.start = Mock()
        browser.click_at = Mock()
        browser.focused = Mock()
        field = frame(START["google"], "<input name=q>")
        outage = frame(START["google"], "")
        outage.status = 503
        browser.capture = Mock(side_effect=[field, field, field, outage, field])
        flow = Flow(browser, browser.capture)
        with patch("flows.time.sleep"), self.assertRaisesRegex(Uncertain, "outage"):
            flow.run("google")
        browser.focused.assert_called_once_with("type", "--delay", 40, QUERY)
        self.assertIs(flow.last, outage)

    def test_search_requires_return_to_results(self):
        results = frame(
            "https://www.google.com/search?q=Rust+programming+language",
            '<main id="search"><a href="https://rust-lang.org/"><h3>Official</h3></a></main>',
        )
        browser = self.play(
            "google",
            frame(START["google"], "<input name=q>"),
            results,
            frame("https://rust-lang.org/", "<h1>Rust</h1>"),
            results,
        )
        self.assertEqual(browser.keys.call_args_list, [call(QUERY), call("\ue007")])
        self.assertEqual(browser.click_at.call_count, 2)
        browser.back.assert_called_once()

    def test_publisher_transitions(self):
        for tabs, target in [(1, ""), (2, "_blank"), (2, "")]:
            home = frame(
                START["slashdot"],
                f'<article><div class="body"><a href="https://arstechnica.com/article" target="{target}">Source</a></div></article>',
            )
            self.play(
                "slashdot",
                home,
                frame(
                    "https://arstechnica.com/article",
                    "<title>Publisher article</title><article><p>"
                    + "news " * 25
                    + "</p></article>",
                    tabs=tabs,
                ),
            )
        with self.assertRaisesRegex(Uncertain, "control_unavailable"):
            self.play(
                "slashdot",
                frame(
                    START["slashdot"], home.dom.replace("arstechnica.com", "127.0.0.1")
                ),
            )

    def test_contents_then_internal_and_back(self):
        url = START["wikipedia"]
        dom = '<h1>Rust</h1><div id="toc"><a href="#History">History</a></div><div id="mw-content-text"><p id="History"><a href="/wiki/Software">Software</a></p></div>'
        moved = frame(url + "#History", dom, 200)
        browser = self.play(
            "wikipedia",
            frame(url, dom),
            moved,
            frame("https://en.wikipedia.org/wiki/Software", "<h1>Software</h1>"),
            moved,
        )
        browser.back.assert_called_once()
        with (
            patch("flows.time.monotonic", side_effect=[0, 0, 10]),
            self.assertRaisesRegex(Uncertain, "unexpected_page"),
        ):
            self.play("wikipedia", frame(url, dom), frame(url + "#History", dom))

    def test_example_and_method(self):
        url = START["mdn"]
        home = frame(
            url,
            f'<h1>Promise</h1><main><pre>new Promise()</pre><a href="{url}/all">all</a></main>',
        )
        self.play("mdn", home, frame(url + "/all", "<h1>Promise.all()</h1>"))
        with self.assertRaisesRegex(Uncertain, "control_unavailable"):
            self.play("mdn", frame(url, home.dom, hit=0))

    def test_escape_before_file_view(self):
        url = START["github"]
        dom = '<button>Code</button><a href="/rust-lang/rust/blob/main/README.md">README.md</a>'
        home = frame(url, dom)
        browser = self.play(
            "github",
            home,
            frame(url, dom + '<input value="https://github.com/rust-lang/rust.git">'),
            home,
            frame(
                url + "/blob/main/README.md", "<article><p>Rust compiler</p></article>"
            ),
        )
        browser.keys.assert_called_once_with("\ue00c")

    def test_barriers_and_missing_reference_cannot_pass(self):
        for text, reason in [
            ("Just a moment...", "challenge"),
            ("Before you continue to Google", "consent"),
            ("Too many requests", "rate_limit"),
            ("Service Unavailable", "outage"),
        ]:
            with self.assertRaisesRegex(Uncertain, reason):
                Page(frame(START["google"], f"<title>{text}</title>"))
            passed = {"outcome": "pass", "reason": "completed"}
            missing = {"outcome": "inconclusive", "reason": reason}
            row = compare({"firefox": missing, "chrome": passed, "echeeweb": passed})
            self.assertEqual(row["comparison"], "inconclusive")
            self.assertEqual(row["completed_references"], ["chrome"])

    def test_exception_details_do_not_escape(self):
        with patch("live.session", side_effect=RuntimeError("private-test-string")):
            record = attempt(None, "chrome", "headed", "google")
        self.assertNotIn("private-test-string", str(record))
        self.assertEqual(record["reason"], "transport")

    def test_rate_limit_stops_later_requests(self):
        with (
            TemporaryDirectory() as tmp,
            patch(
                "live.attempt",
                return_value={
                    "outcome": "inconclusive",
                    "reason": "rate_limit",
                    "action": "load",
                },
            ) as attempts,
            patch("builtins.print"),
        ):
            opts = SimpleNamespace(out=Path(tmp) / "out")
            self.assertEqual(run(opts), 1)
            self.assertEqual(attempts.call_count, len(START))
            self.assertIn("prior_rate_limit", (opts.out / "summary.json").read_text())

    @unittest.skipUnless(os.getenv("ECHEEWEB_TEST_BINARY"), "requires a fixture build")
    def test_enter_follows_form_before_next_click(self):
        files = {
            "/first": Path(__file__)
            .with_name("pages")
            .joinpath("form.html")
            .read_bytes(),
            "/result.html": b"<h1>done</h1>",
        }
        args = SimpleNamespace(
            mode="headless", binary=os.environ["ECHEEWEB_TEST_BINARY"]
        )
        with TemporaryDirectory() as tmp, origins(files, Path(tmp)) as (urls, requests):
            url = urls["main"] + "/first"
            with candidate(args, Path(tmp), url, False, live=True) as browser:
                browser.start(url)
                flow = Flow(browser, browser.capture)
                flow.read()
                node = flow.click(flow.find("test", "input"))
                flow.recheck(node, focused=True)
                browser.keys("Rust")
                browser.keys("\ue007")
                flow.read()
                self.assertEqual(flow.last.url, urls["main"] + "/result.html?q=Rust")
                self.assertEqual(len(requests), 2)

    @unittest.skipUnless(os.getenv("ECHEEWEB_TEST_BINARY"), "requires a fixture build")
    def test_same_url_replacement_and_chained_form_navigation(self):
        files = {
            "/first": Path(__file__)
            .with_name("pages")
            .joinpath("form.html")
            .read_bytes(),
            "/result.html": b"<script>location.href='/final';</script>",
            "/final": b"<h1>done</h1>",
        }
        args = SimpleNamespace(
            mode="headless", binary=os.environ["ECHEEWEB_TEST_BINARY"]
        )
        with TemporaryDirectory() as tmp, origins(files, Path(tmp)) as (urls, requests):
            url = urls["main"] + "/first"
            with candidate(args, Path(tmp), url, False, live=True) as browser:
                browser.start(url)
                flow = Flow(browser, browser.capture)
                flow.read()
                self.assertEqual(flow.last.status, 200)
                previous = flow.find("field", "input")
                browser.call(
                    "browsingContext.navigate",
                    context=browser.context,
                    url=url,
                    wait="complete",
                )
                with self.assertRaisesRegex(Uncertain, "changed_control"):
                    flow.click(previous)
                flow.click(flow.find("field", "input"))
                with self.assertRaisesRegex(RuntimeError, "invalid element state"):
                    browser.keys("Rust\ue007suffix")
                flow.read()
                self.assertEqual(flow.last.url, urls["main"] + "/final")
                self.assertEqual(requests[-2]["path"], "/result.html?q=Rust")

    @unittest.skipUnless(os.getenv("ECHEEWEB_TEST_BINARY"), "requires a fixture build")
    def test_real_layout_click_history_and_scroll(self):
        files = {
            "/first": b'<a href="/second">next</a><p style="height:3000px">body</p>',
            "/second": b"<h1>second</h1>",
        }
        args = SimpleNamespace(
            mode="headless", binary=os.environ["ECHEEWEB_TEST_BINARY"]
        )
        with TemporaryDirectory() as tmp, origins(files, Path(tmp)) as (urls, _):
            url = urls["main"] + "/first"
            with candidate(args, Path(tmp), url, False, live=True) as browser:
                browser.start(url)
                flow = Flow(browser, browser.capture)
                flow.read()
                flow.click(flow.find("test", "a"))
                flow.wait(lambda p: p.visible("h1"))
                browser.back()
                flow.wait(lambda p: p.visible("a"))
                browser.scroll(500)
                flow.wait(lambda p: p.scroll > 0)

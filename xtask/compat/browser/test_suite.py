"""Offline tests for the browser oracle, transport and fixture inputs."""

import base64
import os
import subprocess
import unittest
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import Mock

from drivers import Reference, Snapshot, browser_flags, candidate, candidate_flags
from fixtures import WPT, inputs, origins
from flows import Flow, Uncertain
from PIL import Image
from selenium.common.exceptions import WebDriverException
from suite import CASES, Trace, assess

URLS = {"main": "http://127.0.0.1:8001", "publisher": "http://127.0.0.1:8002"}


def capture(text, path="/result.html", origin="main", tabs=1, red="red"):
    data = BytesIO()
    image = Image.new("RGB", (1280, 900), "white")
    image.paste(red, (20, 20, 120, 80))
    image.save(data, "PNG")
    return Snapshot(
        f'<p id="trace">{text}</p>', URLS[origin] + path, tabs, data.getvalue()
    )


def request(path, status=200, origin="main"):
    return {"origin": origin, "path": path, "status": status}


def checks(name, snap, requests, back=None):
    case = next(c for c in CASES if c.name == name)
    return assess(case, snap, URLS, requests, back)[0]


class Oracle(unittest.TestCase):
    def test_live_http_error_survives_navigation_before_paint(self):
        for status, reason in (
            (429, "rate_limit"),
            (503, "outage"),
            (403, "challenge"),
        ):
            with self.subTest(status=status):
                driver = Mock()
                driver.window_handles = ["first"]
                driver.current_url = "https://example.org/after"
                driver.execute_script.side_effect = [
                    ["old", "https://example.org/before", "0", status, 1],
                    ["new", driver.current_url, "0", 200, 2],
                ]
                driver.get_screenshot_as_png.side_effect = WebDriverException()
                ref = Reference(driver)
                flow = Flow(ref, lambda ref=ref: ref.capture(live=True))
                with self.assertRaisesRegex(Uncertain, reason):
                    flow.read()
                self.assertEqual(flow.last.status, status)
                driver.execute_script.assert_called_once()
                self.assertEqual(flow.last.png, b"")
                driver.get_screenshot_as_png.assert_called_once()

    def test_capture_restarts_only_for_confirmed_navigation(self):
        driver = Mock()
        driver.window_handles = ["first"]
        driver.current_window_handle = "first"
        driver.current_url = "after"
        driver.execute_script.side_effect = [
            ["old", "before"],
            ["new", "after"],
            ["new", "after"],
        ]
        driver.get_screenshot_as_png.side_effect = [
            WebDriverException(),
            b"new paint",
            WebDriverException(),
        ]
        ref = Reference(driver)
        snap = ref.capture()
        self.assertEqual((snap.url, snap.dom, snap.png), ("after", "new", b"new paint"))
        with self.assertRaises(WebDriverException):
            ref.capture()
        driver.get.assert_not_called()

    def test_checkpoint_requires_error_and_order(self):
        req = [request("/checkpoint.html")]
        snap = capture("start-throw-job-next", "/checkpoint.html")
        self.assertFalse(checks("checkpoint", snap, req)["exception"])
        snap.error = True
        self.assertTrue(all(checks("checkpoint", snap, req).values()))
        snap.dom = snap.dom.replace("job-next", "next-job")
        self.assertFalse(checks("checkpoint", snap, req)["text"])
        self.assertEqual(
            Trace('<script>var s = "start-throw-job-next";</script>').text, ""
        )

    def test_layout_checks_region_and_tolerance(self):
        for red, ok in [
            ((255, 0, 0), True),
            ((253, 1, 2), True),
            ((252, 0, 0), False),
            ("white", False),
        ]:
            snap = capture("layout-ok", "/layout.html", red=red)
            self.assertEqual(
                checks("layout", snap, [request("/layout.html")])["box"], ok
            )

    def test_navigation_requires_order_and_back(self):
        req = [
            request("/links.html"),
            request("/redirect", 302),
            request("/result.html"),
        ]
        snap = capture("result-ok")
        back = capture("links-ok", "/links.html")
        self.assertTrue(all(checks("redirect-http", snap, req, back).values()))
        self.assertFalse(checks("redirect-http", snap, req)["back"])
        self.assertFalse(checks("redirect-http", snap, req[::-1], back)["network"])

    def test_publisher_and_tab_are_independent(self):
        req = [request("/links.html"), request("/result.html", origin="publisher")]
        snap = capture("result-ok", origin="publisher")
        self.assertTrue(all(checks("publisher", snap, req).values()))
        self.assertFalse(checks("new-tab", snap, req)["contexts"])
        snap.tabs = 2
        self.assertTrue(all(checks("new-tab", snap, req).values()))
        snap.url = URLS["main"] + "/result.html"
        self.assertFalse(checks("new-tab", snap, req)["url"])

    def test_wpt_digest_mismatch_is_fatal(self):
        with TemporaryDirectory() as tmp:
            (Path(tmp) / next(iter(WPT))).write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "digest mismatch"):
                inputs(Path(tmp))

    def test_backend_in_each_candidate_command(self):
        for mode in ("headless", "headed"):
            for history in (True, False):
                flags = candidate_flags(mode, history, "$URL", "boa")
                self.assertEqual(flags[:2], ["--compat-backend", "boa"])
                self.assertEqual(flags[:3], browser_flags("echeeweb", mode, "boa"))
                self.assertEqual(flags[2:], candidate_flags(mode, history, "$URL"))

    @unittest.skipUnless(os.getenv("ECHEEWEB_TEST_BINARY"), "requires a fixture build")
    def test_backend_probe_never_substitutes_boa(self):
        binary = os.environ["ECHEEWEB_TEST_BINARY"]
        for name, reason in (("boacam", "Boacam cannot execute"), ("other", "Unknown")):
            result = subprocess.run(
                [binary, "--compat-backend", name, "--version"],
                capture_output=True,
                timeout=10,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn(reason, result.stderr)
            self.assertFalse(result.stdout)
        self.assertEqual(
            subprocess.check_output([binary, "--version"], timeout=10),
            subprocess.check_output(
                [binary, "--compat-backend", "boa", "--version"], timeout=10
            ),
        )

    @unittest.skipUnless(os.getenv("ECHEEWEB_TEST_BINARY"), "requires a fixture build")
    def test_unread_snapshot_is_immutable_and_protocol_still_works(self):
        args = SimpleNamespace(
            mode="headless", binary=os.environ["ECHEEWEB_TEST_BINARY"]
        )
        with TemporaryDirectory() as tmp:
            work = Path(tmp)
            files = {"/first": b"<p>first</p>", "/second": b"<p>second</p>"}
            with origins(files, work) as (urls, _):
                first = urls["main"] + "/first"
                second = urls["main"] + "/second"
                with candidate(args, work, first, True) as browser:
                    browser.start(first)
                    png = base64.b64decode(browser.tool("screenshot")["data"])
                    browser.tool("navigate", url=second)
                    result = browser.tool("screenshot")
                    self.assertTrue(
                        base64.b64decode(result["data"]).startswith(b"\x89PNG")
                    )
                    original = browser.read()
                    self.assertEqual(original.url, first)
                    self.assertIn("first", original.dom)
                    self.assertEqual(original.png, png)
                    self.assertEqual(browser.capture().url, second)

    @unittest.skipUnless(os.getenv("ECHEEWEB_TEST_BINARY"), "requires a fixture build")
    def test_fixture_ca_is_required(self):
        with TemporaryDirectory() as tmp:
            work = Path(tmp)
            with origins({"/result.html": b"<p>secure-page</p>"}, work) as (
                urls,
                requests,
            ):
                env = os.environ.copy()
                env.pop("ECHEEWEB_FIXTURE_CA", None)
                args = [
                    env["ECHEEWEB_TEST_BINARY"],
                    "--headless",
                    "--dump-dom",
                    urls["secure"] + "/result.html",
                ]
                untrusted = subprocess.run(
                    args, capture_output=True, env=env, timeout=15, check=False
                )
                self.assertEqual(untrusted.returncode, 2)
                self.assertFalse(requests)
                env["ECHEEWEB_FIXTURE_CA"] = str(work / "ca.der")
                trusted = subprocess.run(
                    args, capture_output=True, env=env, timeout=15, check=True
                )
                self.assertIn(b"secure-page", trusted.stdout)
                self.assertEqual(requests, [request("/result.html", origin="secure")])

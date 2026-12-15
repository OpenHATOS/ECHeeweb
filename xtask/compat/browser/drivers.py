"""Browser adapters for trusted loopback pages, with isolated test profiles."""

import base64
import json
import os
import select
import shutil
import struct
import subprocess
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory

from selenium import webdriver
from selenium.common.exceptions import WebDriverException
from selenium.webdriver.chrome.service import Service as ChromeService
from selenium.webdriver.common.by import By
from selenium.webdriver.firefox.service import Service as FirefoxService
from websockets.sync.client import connect


@dataclass
class Snapshot:
    dom: str
    url: str
    tabs: int
    png: bytes
    error: bool = False
    layout: str = ""
    indexed: bool = False
    status: int = 0
    generation: float = 0


def trust(profile, work):
    profile.mkdir(parents=True)
    for args in (
        ["-N", "--empty-password"],
        ["-A", "-n", "fixture", "-t", "C,,", "-i", str(work / "ca.pem")],
    ):
        subprocess.run(
            ["certutil", "-d", "sql:" + str(profile), *args], check=True, timeout=5
        )


def backend_flags(backend):
    return ["--compat-backend", backend] if backend else []


def browser_flags(runner, mode, backend=None):
    if runner == "echeeweb":
        return backend_flags(backend) + [
            "--javascript" if mode == "headed" else "--headless"
        ]
    if runner == "firefox":
        return ["-headless"] if mode == "headless" else []
    flags = [
        "--disable-background-networking",
        "--disable-component-update",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-sync",
        "--disable-gpu",
        "--force-device-scale-factor=1",
        "--ozone-platform=x11",
        "--lang=en-US",
        "--user-data-dir=$PROFILE",
    ]
    if mode == "headless":
        flags.append("--headless")
    return flags


@contextmanager
def reference(args, work, *, live=False):
    """Use explicit binaries and drivers. Do not let Selenium download either."""
    env = dict(
        os.environ,
        HOME=str(work),
        XDG_CONFIG_HOME=str(work / "config"),
        XDG_CACHE_HOME=str(work / "cache"),
        MOZ_ENABLE_WAYLAND="0",
    )
    if args.runner == "chrome":
        options = webdriver.ChromeOptions()
        options.enable_bidi = live
        if not live:
            trust(work / ".pki/nssdb", work)
        for flag in browser_flags(args.runner, args.mode):
            options.add_argument(flag.replace("$PROFILE", str(work / "chrome")))

        options.binary_location = str(args.binary)
        driver = webdriver.Chrome(
            options=options, service=ChromeService(str(args.driver), env=env)
        )
    else:
        options = webdriver.FirefoxOptions()
        profile = work / "firefox"
        options.enable_bidi = live
        if live:
            profile.mkdir()
        else:
            trust(profile, work)
        options.add_argument("-profile")
        options.add_argument(str(profile))
        options.set_preference("layout.css.devPixelsPerPx", "1.0")
        options.set_preference("intl.accept_languages", "en-US")
        options.set_preference("ui.systemUsesDarkTheme", 0)
        options.accept_insecure_certs = False
        for flag in browser_flags(args.runner, args.mode):
            options.add_argument(flag)
        options.binary_location = str(args.binary)
        driver = webdriver.Firefox(
            options=options, service=FirefoxService(str(args.driver), env=env)
        )
    try:
        if driver.capabilities["acceptInsecureCerts"]:
            raise RuntimeError("unexpected TLS settings")
        driver.set_page_load_timeout(12)
        driver.set_window_size(1280, 1000)
        width, height = driver.execute_script(
            "return [outerWidth-innerWidth,outerHeight-innerHeight]"
        )
        driver.set_window_size(1280 + width, 900 + height)
        if driver.execute_script(
            "return [innerWidth,innerHeight,devicePixelRatio]"
        ) != [1280, 900, 1]:
            raise RuntimeError("reference viewport mismatch")
        ref = Reference(driver)
        if live:
            driver.script.add_javascript_error_handler(lambda _: ref.error.set())
        yield ref
    finally:
        driver.quit()


class Reference:
    def __init__(self, driver):
        self.driver = driver
        self.error = threading.Event()
        self.first = driver.current_window_handle

    def start(self, url):
        for handle in self.driver.window_handles:
            if handle != self.first:
                self.driver.switch_to.window(handle)
                self.driver.close()
        self.driver.switch_to.window(self.first)
        self.driver.get(url)

    def click(self, element):
        self.driver.find_element(By.ID, element).click()

    def type(self, text):
        self.driver.find_element(By.ID, "field").send_keys(text)

    def back(self):
        self.driver.back()

    def click_at(self, x, y):
        actions = webdriver.ActionChains(self.driver)
        actions.w3c_actions.pointer_action.move_to_location(x, y)
        actions.click().perform()

    def scroll(self, dy):
        webdriver.ActionChains(self.driver).scroll_by_amount(0, dy).perform()

    def keys(self, text):
        webdriver.ActionChains(self.driver).send_keys(text).perform()

    def capture(self, *, live=False):
        handles = self.driver.window_handles
        if len(handles) > 1:
            self.driver.switch_to.window(next(h for h in handles if h != self.first))
        # A navigation can commit between the WebDriver page source and
        # URL calls. Read them in one task and check again after painting.
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            state = self.driver.execute_script(
                LIVE_LAYOUT
                if live
                else """
                return document.readyState === 'complete' && document.documentElement
                    ? [document.documentElement.outerHTML, location.href] : null;
            """
            )
            if state:
                dom, url, *layout = state
                # Keep a sampled HTTP error even if a navigation replaces
                # the document before paint. Flow must see the stop status.
                if live and 400 <= layout[1] <= 599:
                    try:
                        png = self.driver.get_screenshot_as_png()
                        if url != self.driver.current_url:
                            png = b""
                    except WebDriverException:
                        png = b""
                    return Snapshot(dom, url, len(handles), png, status=layout[1])
                # Firefox can lose its paint target during a meta refresh.
                # Only re-read if navigation actually changed the URL.
                try:
                    png = self.driver.get_screenshot_as_png()
                except WebDriverException:
                    if url == self.driver.current_url:
                        raise
                    continue
                if url == self.driver.current_url:
                    return Snapshot(
                        dom,
                        url,
                        len(handles),
                        png,
                        indexed=live,
                        status=layout[1] if live else 0,
                        generation=layout[2] if live else 0,
                        layout=layout[0] if live else "",
                    )
            time.sleep(0.05)
        raise TimeoutError("document changed during capture")


# Viewport coordinates from the fixed CSS boxes in pages/.
POINTS = {
    "http": (42, 212),
    "html": (42, 252),
    "script": (42, 292),
    "fallback": (42, 32),
    "publisher": (42, 72),
    "tab": (42, 112),
    "field": (42, 115),
    "submit": (277, 115),
}


class Candidate:
    def __init__(self, work, process):
        self.work = work
        self.process = process
        self.error = threading.Event()

    def read(self):
        ready = self.work / "complete"
        snap = Snapshot(
            (ready / "dom.html").read_text(),
            (ready / "url").read_text(),
            int((ready / "tabs").read_text()),
            (ready / "paint.png").read_bytes(),
        )
        if (ready / "layout").exists():
            snap.status = int((ready / "status").read_text())
            snap.generation = int((ready / "generation").read_text())
            snap.layout = (ready / "layout").read_text()
        if (self.work / "rate-limit").exists():
            snap.status = 429
        shutil.rmtree(ready)
        return snap

    def line(self, stream):
        if not select.select([stream], [], [], 12)[0]:
            raise TimeoutError("browser did not respond")
        line = stream.readline(16 * 1024 * 1024)
        if not line:
            raise RuntimeError("browser exited")
        return line


class Window(Candidate):
    def x(self, *args):
        return subprocess.check_output(
            ["xdotool", *map(str, args)], timeout=8, text=True
        ).strip()

    def start(self, url):
        self.window = self.x(
            "search", "--sync", "--onlyvisible", "--pid", self.process.pid
        ).splitlines()[0]
        self.x("windowsize", "--sync", self.window, 1280, 1008)
        self.x("windowfocus", "--sync", self.window)
        self.x("mousemove", "--window", self.window, 600, 500)

    def focused(self, *args):
        if self.x("getwindowfocus") != self.window:
            raise RuntimeError("fixture window lost focus")
        self.x(*args)

    def click(self, element):
        self.click_at(*POINTS[element])

    def click_at(self, x, y):
        self.focused("mousemove", "--window", self.window, x, y + 84, "click", 1)

    def _type_text(self, text):
        self.focused("type", "--delay", 40, text)

    def type(self, text):
        self._type_text(text)
        # F8 shares the keyboard queue. Wait for the page thread to process
        # the last key before a submit click can overtake it via the pointer.
        self.capture()

    def keys(self, text):
        if text in ("\ue007", "\ue00c"):
            self.focused("key", "Return" if text == "\ue007" else "Escape")
        else:
            # Flow.recheck uses the first F8 snapshot after live input.
            self._type_text(text)

    def scroll(self, dy):
        self.focused(
            "mousemove",
            "--window",
            self.window,
            640,
            534,
            "click",
            "--repeat",
            max(1, abs(dy) // 100),
            5 if dy > 0 else 4,
        )

    def back(self):
        self.focused("key", "alt+Left")

    def capture(self):
        busy = self.work / "busy"
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            self.focused("key", "F8")
            while time.monotonic() < deadline:
                time.sleep(0.05)
                if busy.exists():
                    busy.unlink()
                    break
                if (self.work / "complete").exists():
                    snap = self.read()
                    # Retry a resize only after consuming the previous frame.
                    if struct.unpack(">II", snap.png[16:24]) == (1280, 900):
                        return snap
                    break
        raise TimeoutError("no window capture")


class Bidi(Candidate):
    def call(self, method, **params):
        self.socket.send(json.dumps({"id": 1, "method": method, "params": params}))
        reply = json.loads(self.socket.recv(timeout=12))
        if reply["type"] != "success":
            raise RuntimeError(reply["error"])
        return reply["result"]

    def start(self, url):
        self.call("session.new", capabilities={})
        self.context = self.call("browsingContext.create", type="tab")["context"]
        self.call(
            "browsingContext.navigate", context=self.context, url=url, wait="complete"
        )

    def actions(self, kind, actions):
        self.call(
            "input.performActions",
            context=self.context,
            actions=[{"type": kind, "id": "device", "actions": actions}],
        )

    def click(self, element):
        self.click_at(*POINTS[element])

    def click_at(self, x, y):
        self.actions(
            "pointer",
            [
                {"type": "pointerMove", "x": x, "y": y},
                {"type": "pointerDown", "button": 0},
                {"type": "pointerUp", "button": 0},
            ],
        )

    def type(self, text):
        self.actions(
            "key",
            [
                {"type": kind, "value": char}
                for char in text
                for kind in ("keyDown", "keyUp")
            ],
        )

    keys = type

    def back(self):
        self.call("browsingContext.traverseHistory", context=self.context, delta=-1)

    def scroll(self, dy):
        self.actions(
            "wheel",
            [
                {
                    "type": "scroll",
                    "origin": "viewport",
                    "deltaX": 0,
                    "deltaY": dy,
                    "x": 640,
                    "y": 450,
                    "duration": 0,
                }
            ],
        )

    def capture(self):
        contexts = self.call("browsingContext.getTree")["contexts"]
        context = next(
            (c["context"] for c in contexts if c["context"] != self.context),
            self.context,
        )
        png = self.call("browsingContext.captureScreenshot", context=context)["data"]
        snap = self.read()
        if snap.png != base64.b64decode(png) or snap.tabs != len(contexts):
            raise ValueError("BiDi screenshot or context mismatch")
        return snap


class History(Candidate):
    """The preview exposes Back through MCP. It has no BiDi history command."""

    def rpc(self, method, **params):
        msg = {"jsonrpc": "2.0", "method": method, "params": params}
        if method != "notifications/initialized":
            msg["id"] = 1
        self.process.stdin.write(json.dumps(msg).encode() + b"\n")
        self.process.stdin.flush()
        if "id" in msg:
            return json.loads(self.line(self.process.stdout))["result"]

    def tool(self, name, **arguments):
        result = self.rpc("tools/call", name=name, arguments=arguments)
        if result["isError"]:
            raise RuntimeError("MCP " + name)
        return result["content"][0]

    def start(self, url):
        self.rpc("initialize")
        self.rpc("notifications/initialized")
        self.tool("navigate", url=url)

    def click(self, element):
        x, y = POINTS[element]
        self.tool("click", x=x, y=y)

    def back(self):
        self.tool("back")

    def capture(self):
        png = self.tool("screenshot")["data"]
        snap = self.read()
        if snap.png != base64.b64decode(png):
            raise ValueError("MCP screenshot mismatch")
        return snap


def candidate_flags(mode, history, url, backend=None):
    prefix = backend_flags(backend)
    if mode == "headed":
        return prefix + ["--javascript", url]
    if history:
        return prefix + ["--headless", "--mcp-stdio", "--mcp-allow-script"]
    return prefix + ["--headless", "--bidi", "0"]


@contextmanager
def candidate(args, work, url, history, *, live=False):
    headed = args.mode == "headed"
    env = dict(
        os.environ,
        ECHEEWEB_FIXTURE_CA=str(work / "ca.der"),
        WINIT_UNIX_BACKEND="x11",
    )
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("ECHEEWEB_SMOKE_PNG", None)
    if live:
        env.pop("ECHEEWEB_FIXTURE_CA")
        env.update(
            ECHEEWEB_FIXTURE_LAYOUT="1",
            HOME=str(work),
            XDG_CONFIG_HOME=str(work / "config"),
            XDG_CACHE_HOME=str(work / "cache"),
        )
        if not headed:
            env.pop("DISPLAY", None)
    flags = candidate_flags(args.mode, history, url, getattr(args, "backend", None))
    # A failed capture cannot leave files for a subsequent process.
    with (
        TemporaryDirectory(dir=work) as tmp,
        launch(args, Path(tmp), headed, history, flags, env) as browser,
    ):
        yield browser


@contextmanager
def launch(args, work, headed, history, flags, env):
    env["ECHEEWEB_FIXTURE_CAPTURE"] = str(work)
    diagnostic = (
        b"Page script:"
        if env.get("ECHEEWEB_FIXTURE_LAYOUT")
        else b"Page script: Error: checkpoint-test"
    )
    monitor = None
    with (work / "stderr").open("wb") as errors:
        p = subprocess.Popen(
            [args.binary, *flags],
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=errors if headed or history else subprocess.PIPE,
        )
        try:
            if headed:
                driver = Window(work, p)
                yield driver
            elif history:
                driver = History(work, p)
                yield driver
            else:
                driver = Bidi(work, p)
                endpoint = driver.line(p.stderr).decode().strip()
                if not endpoint.startswith("ws://127.0.0.1:"):
                    raise RuntimeError("unexpected BiDi address")

                # The first line contains the private endpoint. Retain only a
                # boolean for the known exception from subsequent diagnostics.
                def observe():
                    for line in p.stderr:
                        if diagnostic in line:
                            driver.error.set()

                monitor = threading.Thread(target=observe, daemon=True)
                monitor.start()
                with connect(
                    endpoint, proxy=None, max_size=16 << 20, close_timeout=1
                ) as driver.socket:
                    yield driver
        finally:
            p.kill()
            p.wait(timeout=5)
            if monitor:
                monitor.join(timeout=5)
                if monitor.is_alive():
                    raise TimeoutError("diagnostics did not drain")
            for stream in (p.stdin, p.stdout, p.stderr):
                if stream:
                    stream.close()
            if headed or history:
                errors.flush()
                with (work / "stderr").open("rb") as diagnostics:
                    if any(diagnostic in line for line in diagnostics):
                        driver.error.set()


# Read geometry and markup together. Only the input adapters perform actions.
LIVE_LAYOUT = r"""
if (document.readyState !== 'complete' || !document.documentElement) return null;
const rows = [scrollY];
// Match boxes to an inert copy by index before HTML serialization. Inert
// template and noscript markup must not shift the indexes of real buttons.
const inert = document.implementation.createHTMLDocument();
const root = inert.importNode(document.documentElement, true);
for (const el of root.querySelectorAll("template,noscript,script,style")) el.textContent = "";
for (const el of root.querySelectorAll("[data-fixture-index]")) el.removeAttribute("data-fixture-index");
for (const tag of "a button summary input textarea h1 h2 h3 pre code p article dialog table section mdn-code-example".split(" ")) {
  const nodes = document.getElementsByTagName(tag);
  const copies = root.getElementsByTagName(tag);
  if (nodes.length !== copies.length) return null;
  for(let i=0; i<Math.min(nodes.length,4096); i++) {
    const node=nodes[i], copy=copies[i];
    let box=node;
    if (tag === "mdn-code-example") {
      box=node.shadowRoot?.querySelector("pre");
      if (!box) continue;
      copy.textContent=box.innerText;
    }
    const r=box.getBoundingClientRect();
    if (!r.width || !r.height || !box.checkVisibility({opacityProperty:true, visibilityProperty:true})) continue;
    const x=Math.floor((Math.max(0,r.x)+Math.min(innerWidth,r.right))/2);
    const y=Math.floor((Math.max(0,r.y)+Math.min(innerHeight,r.bottom))/2);
    const hit = x>=r.left && x<r.right && y>=r.top && y<r.bottom && node.contains(document.elementFromPoint(x,y)) && !node.disabled;
    copy.setAttribute("data-fixture-index",i);
    rows.push([tag,i,r.x,r.y,r.width,r.height,+hit,+(node===document.activeElement)].join(' '));
  }
}
return [root.outerHTML,location.href,rows.join("\n"),performance.getEntriesByType("navigation")[0]?.responseStatus || 0,performance.timeOrigin];
"""

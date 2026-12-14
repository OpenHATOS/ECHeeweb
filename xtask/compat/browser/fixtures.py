"""Offline inputs and three isolated loopback origins for the browser suite."""

import hashlib
import ssl
import subprocess
import threading
import time
from contextlib import ExitStack, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BR = "html/semantics/text-level-semantics/the-br-element/"
WPT = {
    "LICENSE.md": "5fac07febb0e2a97fb0d7b0def149ec08b642e1ba4b9c345283ab1cbd2af6570",
    "resources/testharness.js": "7a108d7cfa98ac413ddb38f82fd509fb2037dfcc25ccf466567520cbb6bdf1fa",
    "dom/nodes/Document-doctype.html": "5e522f6414df7b172eafb419013d48fb5bc7a247cdcbe587b5c01eb81fdb1672",
    "dom/nodes/Element-childElementCount-dynamic-add.html": "da3b6a349ae20acb6d1119ff61663850ff139cd13350c49c24ee08387189b8c2",
    BR
    + "br-bidi.html": "2566682de61522800de0027ce0a96dc58e0f1405f52032dfca72a52b13318606",
    BR
    + "br-bidi-ref.html": "b27929c976f32182c92146e9968184b74b71be77724dec2d9f1162f91192e5f2",
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inputs(cache):
    files = {"/" + f.name: f.read_bytes() for f in (HERE / "pages").glob("*.html")}
    files["/checkpoint.html"] = (
        ROOT / "crates/echeeweb/tests/fixtures/checkpoint.html"
    ).read_bytes()
    for path, expected in WPT.items():
        data = (cache / path).read_bytes()
        if digest(data) != expected:
            raise ValueError(f"WPT digest mismatch for {path}")
        files["/" + path] = data
    files["/resources/testharnessreport.js"] = (HERE / "report.js").read_bytes()
    return files


def certificates(work):
    """The CA and leaf keys never leave the temporary test directory."""

    def openssl(*args):
        subprocess.run(
            ["openssl", *args],
            cwd=work,
            check=True,
            timeout=20,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
        )

    openssl(
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "1",
        "-subj",
        "/CN=ECHeeweb fixture CA",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
        "-keyout",
        "ca.key",
        "-out",
        "ca.pem",
    )
    openssl("x509", "-in", "ca.pem", "-outform", "der", "-out", "ca.der")
    openssl(
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-subj",
        "/CN=127.0.0.1",
        "-keyout",
        "leaf.key",
        "-out",
        "leaf.csr",
    )
    (work / "extensions").write_text(
        "subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n"
    )
    openssl(
        "x509",
        "-req",
        "-in",
        "leaf.csr",
        "-CA",
        "ca.pem",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "1",
        "-extfile",
        "extensions",
        "-out",
        "leaf.pem",
    )
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(work / "leaf.pem", work / "leaf.key")
    return ctx


@contextmanager
def origins(files, work):
    urls, requests = {}, []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            origin = self.server.label
            path = self.path.split("?", 1)[0]
            if self.headers.get("Host") != urls[origin].split("//")[1]:
                return self.send_error(400)
            if path == "/favicon.ico":
                self.send_response(204)
                self.end_headers()
                return
            status = 302 if path == "/redirect" else 200 if path in files else 404
            requests.append({"origin": origin, "path": self.path, "status": status})
            body = files.get(path, b"").replace(
                b"{{PUBLISHER}}", urls["publisher"].encode()
            )
            if path == "/result.html":
                time.sleep(0.05)
            self.send_response(status)
            if status == 302:
                self.send_header("Location", "/result.html")
            mime = "text/javascript" if path.endswith(".js") else "text/html"
            self.send_header("Content-Type", mime + "; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

    with ExitStack() as stack:
        tls = certificates(work)
        for label in ("main", "publisher", "secure"):
            server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Handler))
            server.label = label
            scheme = "http"
            if label == "secure":
                scheme = "https"
                server.socket = tls.wrap_socket(server.socket, server_side=True)
            urls[label] = f"{scheme}://127.0.0.1:{server.server_port}"
            threading.Thread(
                target=server.serve_forever, args=(0.05,), daemon=True
            ).start()
            stack.callback(server.shutdown)
        yield urls, requests

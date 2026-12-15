"""Redact browser compatibility diagnostics before they leave the test host.

The functions in this module turn untrusted page data into bounded summaries:

- ``safe_url`` maps a URL to one of a fixed set of values.
- ``safe_dom`` counts a fixed set of semantic HTML tags.
- ``safe_paint`` turns a screenshot into a coarse 128x90 grayscale PNG.

No function returns raw page text, attribute values, URL parts or image
metadata. Requires Python 3.11+ and Pillow.
"""

from __future__ import annotations

import io
import struct
from html.parser import HTMLParser
from urllib.parse import urlsplit

from PIL import Image

__all__ = [
    "KNOWN_HOSTS",
    "PaintError",
    "SEMANTIC_TAGS",
    "MAX_DOM_CHARS",
    "MAX_PNG_BYTES",
    "MAX_PNG_DIMENSION",
    "MAX_PNG_PIXELS",
    "OUTPUT_SIZE",
    "safe_dom",
    "safe_paint",
    "safe_url",
]

# Exact public hosts that may appear by name. Matching is exact and
# case-insensitive. Every other host maps to "external".
KNOWN_HOSTS = frozenset(
    {
        "www.google.com",
        "slashdot.org",
        "en.wikipedia.org",
        "developer.mozilla.org",
        "github.com",
    }
)

URL_EXTERNAL = "external"
URL_UNKNOWN = "unknown"

# Fixed allowlist of semantic tag names. Only these names are counted.
SEMANTIC_TAGS = (
    "a",
    "article",
    "aside",
    "button",
    "dialog",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "img",
    "input",
    "label",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "section",
    "select",
    "table",
    "textarea",
    "ul",
)
_SEMANTIC_SET = frozenset(SEMANTIC_TAGS)

# Element contents that are skipped completely.
_SKIPPED_TAGS = frozenset({"script", "style", "template"})

MAX_DOM_CHARS = 2 * 1024 * 1024

OUTPUT_SIZE = (128, 90)
GRID_SIZE = (16, 12)
MAX_PNG_BYTES = 32 * 1024 * 1024
MAX_PNG_DIMENSION = 8192
MAX_PNG_PIXELS = 16 * 1024 * 1024
_PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

# Four gray levels: 0, 85, 170 and 255.
_LEVELS = 4
_QUANTIZE = bytes((value * _LEVELS // 256) * (255 // (_LEVELS - 1)) for value in range(256))


class PaintError(ValueError):
    """Raised when ``safe_paint`` cannot redact an input.

    The message is fixed. It never contains input bytes.
    """


def safe_url(url: str) -> str:
    """Return a redacted label for ``url``.

    Known public hosts return ``https://<host>``. Other valid http or https
    URLs return ``"external"``. Anything else returns ``"unknown"``. The
    result never contains credentials, path, query, fragment or port.
    """
    if not isinstance(url, str):
        raise TypeError("url must be str")
    try:
        parts = urlsplit(url.strip())
        scheme = parts.scheme.lower()
        host = parts.hostname
        port = parts.port
    except ValueError:
        return URL_UNKNOWN
    if scheme not in ("http", "https") or not host:
        return URL_UNKNOWN
    default_port = 443 if scheme == "https" else 80
    if port is not None and port != default_port:
        return URL_EXTERNAL
    if host in KNOWN_HOSTS:
        return f"https://{host}"
    return URL_EXTERNAL


class _TagCounter(HTMLParser):
    """Count allowlisted start tags and skip script, style and template contents."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=False)
        self.counts = dict.fromkeys(SEMANTIC_TAGS, 0)
        self._skip_depth = 0

    def handle_starttag(self, tag, attrs):  # noqa: ARG002 - attributes are never kept
        if tag in _SKIPPED_TAGS:
            self._skip_depth += 1
        elif self._skip_depth == 0 and tag in _SEMANTIC_SET:
            self.counts[tag] += 1

    def handle_endtag(self, tag):
        if tag in _SKIPPED_TAGS and self._skip_depth > 0:
            self._skip_depth -= 1


def safe_dom(dom: str) -> dict:
    """Return a bounded count of semantic tags in ``dom``.

    The result has three keys:

    - ``tags``: a dict with one count for each name in ``SEMANTIC_TAGS``.
    - ``truncated``: True when the input was longer than ``MAX_DOM_CHARS``.
      Only the first ``MAX_DOM_CHARS`` characters were counted.
    - ``parse_error``: True when the parser failed. Counts are then partial.

    Text, attribute values, comments and unknown tags are never returned.
    """
    if not isinstance(dom, str):
        raise TypeError("dom must be str")
    truncated = len(dom) > MAX_DOM_CHARS
    if truncated:
        dom = dom[:MAX_DOM_CHARS]
    counter = _TagCounter()
    parse_error = False
    try:
        counter.feed(dom)
        counter.close()
    except Exception:  # HTMLParser can raise on malformed input; keep partial counts.
        parse_error = True
    return {
        "tags": dict(counter.counts),
        "truncated": truncated,
        "parse_error": parse_error,
    }


def _check_png_header(png: bytes) -> tuple[int, int]:
    """Return (width, height) from the IHDR chunk, or raise PaintError."""
    if len(png) < 33 or png[:8] != _PNG_SIGNATURE:
        raise PaintError("input is not a PNG image")
    if png[8:12] != b"\x00\x00\x00\x0d" or png[12:16] != b"IHDR":
        raise PaintError("input is not a PNG image")
    width, height = struct.unpack(">II", png[16:24])
    if width < 1 or height < 1:
        raise PaintError("PNG dimensions are invalid")
    if width > MAX_PNG_DIMENSION or height > MAX_PNG_DIMENSION:
        raise PaintError("PNG dimensions exceed the limit")
    if width * height > MAX_PNG_PIXELS:
        raise PaintError("PNG pixel count exceeds the limit")
    return width, height


def safe_paint(png: bytes) -> bytes:
    """Return a redacted 128x90 grayscale PNG for a screenshot.

    The steps are:

    1. Reject oversize input and check the PNG header before decoding.
    2. Decode the PNG only. Other image formats are refused.
    3. Composite transparency over white and convert to grayscale.
    4. Average the image into a grid of at most 16x12 tiles.
    5. Quantize the tiles to four gray levels.
    6. Expand the tiles to 128x90 with nearest-neighbour resizing.

    The output is a new image with no metadata or ancillary PNG chunks.
    Raises ``PaintError`` for invalid or over-limit input. Raises
    ``TypeError`` when the input is not bytes.
    """
    if not isinstance(png, (bytes, bytearray, memoryview)):
        raise TypeError("png must be bytes")
    data = bytes(png)
    if len(data) > MAX_PNG_BYTES:
        raise PaintError("input exceeds the size limit")
    width, height = _check_png_header(data)
    try:
        with Image.open(io.BytesIO(data), formats=["PNG"]) as source:
            if source.size != (width, height):
                raise PaintError("PNG header does not match image data")
            source.load()
            rgba = source.convert("RGBA")
    except PaintError:
        raise
    except Exception:  # Pillow raises several error types; report one fixed error.
        raise PaintError("input could not be decoded") from None

    background = Image.new("RGBA", rgba.size, (255, 255, 255, 255))
    gray = Image.alpha_composite(background, rgba).convert("L")
    coarse = gray.resize(GRID_SIZE, Image.Resampling.BOX)
    levels = coarse.point(_QUANTIZE)
    blocky = levels.resize(OUTPUT_SIZE, Image.Resampling.NEAREST)

    # Build a new image from raw pixels so no source metadata is kept.
    out = Image.frombytes("L", OUTPUT_SIZE, blocky.tobytes())
    buffer = io.BytesIO()
    out.save(buffer, format="PNG")
    return buffer.getvalue()

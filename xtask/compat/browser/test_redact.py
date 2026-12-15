"""Offline tests for redaction of URLs, DOM summaries and screenshots."""

import io
import struct
import unittest
import zlib

import redact
from PIL import Image, PngImagePlugin
from redact import (
    KNOWN_HOSTS,
    MAX_DOM_CHARS,
    MAX_PNG_BYTES,
    OUTPUT_SIZE,
    SEMANTIC_TAGS,
    PaintError,
    safe_dom,
    safe_paint,
    safe_url,
)

SECRET = "s3cr3t-token-xyz"


def png_bytes(image, **kwargs):
    buffer = io.BytesIO()
    image.save(buffer, format="PNG", **kwargs)
    return buffer.getvalue()


def png_chunks(data):
    """Return the chunk types of a PNG byte string."""
    pos = 8
    types = []
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        types.append(data[pos + 4 : pos + 8].decode("ascii"))
        pos += 12 + length
    return types


def ihdr_only(width, height):
    """A PNG header that claims a size, with no image data after it."""
    body = b"IHDR" + struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + struct.pack(">I", 13)
        + body
        + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
    )


def decode_output(data):
    image = Image.open(io.BytesIO(data), formats=["PNG"])
    image.load()
    return image


class SafeUrl(unittest.TestCase):
    def test_known_hosts_return_https_host_only(self):
        for host in sorted(KNOWN_HOSTS):
            with self.subTest(host=host):
                url = (
                    f"https://user:{SECRET}@{host}:443/private/path"
                    f"?token={SECRET}#frag-{SECRET}"
                )
                self.assertEqual(safe_url(url), f"https://{host}")
                self.assertEqual(safe_url(f"https://{host}/"), f"https://{host}")

    def test_http_default_port_is_accepted_for_known_host(self):
        self.assertEqual(
            safe_url(f"http://user:{SECRET}@github.com:80/x?{SECRET}"),
            "https://github.com",
        )

    def test_known_host_matching_is_case_insensitive(self):
        self.assertEqual(safe_url("HTTPS://GitHub.COM/a"), "https://github.com")

    def test_known_hosts_are_exactly_the_documented_set(self):
        self.assertEqual(
            KNOWN_HOSTS,
            frozenset(
                {
                    "www.google.com",
                    "slashdot.org",
                    "en.wikipedia.org",
                    "developer.mozilla.org",
                    "github.com",
                }
            ),
        )

    def test_lookalike_and_subdomain_hosts_are_external(self):
        lookalikes = [
            "https://www.google.com.attacker.test/",
            "https://evilgithub.com/",
            "https://github.com.evil.test/",
            "https://api.github.com/",
            "https://slashdot.org.test/",
            "https://wikipedia.org/",
            "https://en.wikipedia.org.test/",
            "https://developer.mozilla.org.test/",
            "https://github.com./",
        ]
        for url in lookalikes:
            with self.subTest(url=url):
                self.assertEqual(safe_url(url), "external")

    def test_userinfo_tricks_resolve_to_the_real_host(self):
        self.assertEqual(safe_url("https://github.com@evil.test/x"), "external")
        self.assertEqual(safe_url("https://github.com%40evil.test/"), "external")
        self.assertEqual(safe_url("https://github.com\\@evil.test/"), "external")
        self.assertEqual(safe_url("https://github.com:x@evil.test/"), "external")

    def test_non_default_port_is_external_even_for_known_host(self):
        self.assertEqual(safe_url("https://github.com:8443/"), "external")
        self.assertEqual(safe_url("http://github.com:8080/"), "external")

    def test_default_ports_for_scheme_are_accepted(self):
        self.assertEqual(safe_url("https://github.com:443/"), "https://github.com")
        self.assertEqual(safe_url("http://github.com:80/"), "https://github.com")

    def test_ip_and_ipv6_literals_are_external(self):
        self.assertEqual(safe_url("http://127.0.0.1:8001/x"), "external")
        self.assertEqual(safe_url("http://[::1]/"), "external")

    def test_other_hosts_are_external(self):
        self.assertEqual(safe_url(f"https://example.test/?q={SECRET}"), "external")

    def test_non_network_schemes_are_unknown(self):
        for url in [
            "javascript:alert(1)",
            f"data:text/html,{SECRET}",
            "file:///etc/passwd",
            "about:blank",
            "ftp://github.com/x",
            "blob:https://github.com/uuid",
            "chrome://settings",
        ]:
            with self.subTest(url=url):
                self.assertEqual(safe_url(url), "unknown")

    def test_empty_and_unparseable_inputs_are_unknown(self):
        for url in ["", "   ", "https://", "http://[::1", "https:///path", "\x00"]:
            with self.subTest(url=repr(url)):
                self.assertEqual(safe_url(url), "unknown")

    def test_invalid_port_is_unknown(self):
        self.assertEqual(safe_url("https://github.com:notaport/"), "unknown")
        self.assertEqual(safe_url("https://github.com:99999/"), "unknown")

    def test_output_never_contains_raw_input_text(self):
        inputs = [
            f"https://{SECRET}.test/",
            f"https://github.com/{SECRET}",
            f"https://user:{SECRET}@github.com/",
            f"  https://github.com/?{SECRET}  ",
            f"https://www.google.com/search?q={SECRET}#{SECRET}",
            f"javascript:{SECRET}",
        ]
        for url in inputs:
            with self.subTest(url=url):
                self.assertNotIn(SECRET, safe_url(url))

    def test_output_is_always_from_the_fixed_set(self):
        allowed = {"external", "unknown"} | {f"https://{h}" for h in KNOWN_HOSTS}
        samples = [
            "",
            "x",
            "https://github.com",
            "https://evil.test",
            "ht!tp://a",
            "https://[bad",
            "http://github.com:1/",
        ]
        for url in samples:
            with self.subTest(url=url):
                self.assertIn(safe_url(url), allowed)

    def test_non_string_is_rejected(self):
        with self.assertRaises(TypeError):
            safe_url(b"https://github.com/")
        with self.assertRaises(TypeError):
            safe_url(None)


class SafeDom(unittest.TestCase):
    def test_counts_only_semantic_tags(self):
        dom = (
            "<main><h1>Title</h1><p>one</p><p>two</p>"
            "<a href='/x'>link</a><div><span>x</span></div>"
            "<ul><li>a</li><li>b</li></ul></main>"
        )
        result = safe_dom(dom)
        self.assertEqual(result["tags"]["main"], 1)
        self.assertEqual(result["tags"]["h1"], 1)
        self.assertEqual(result["tags"]["p"], 2)
        self.assertEqual(result["tags"]["a"], 1)
        self.assertEqual(result["tags"]["ul"], 1)
        self.assertEqual(result["tags"]["li"], 2)
        self.assertFalse(result["truncated"])
        self.assertFalse(result["parse_error"])

    def test_result_shape_is_fixed(self):
        result = safe_dom(f"<div data-{SECRET}='{SECRET}'>{SECRET}</div>")
        self.assertEqual(set(result), {"tags", "truncated", "parse_error"})
        self.assertEqual(tuple(result["tags"]), SEMANTIC_TAGS)
        self.assertTrue(all(v == 0 for v in result["tags"].values()))

    def test_no_raw_text_or_attribute_values_in_result(self):
        dom = (
            f"<!-- {SECRET} --><!DOCTYPE html>"
            f"<p id='{SECRET}' class='{SECRET}' title='{SECRET}'>{SECRET}</p>"
            f"<custom-{SECRET}>{SECRET}</custom-{SECRET}>"
        )
        self.assertNotIn(SECRET, repr(safe_dom(dom)))

    def test_script_style_and_template_contents_are_ignored(self):
        dom = (
            "<script><p>a</p><h1>b</h1></script>"
            "<style>main { } p { }</style>"
            "<template><section><p>c</p></section></template>"
            "<h2>real</h2>"
        )
        tags = safe_dom(dom)["tags"]
        self.assertEqual(tags["h2"], 1)
        self.assertEqual(tags["p"], 0)
        self.assertEqual(tags["h1"], 0)
        self.assertEqual(tags["section"], 0)

    def test_nested_template_keeps_skipping_until_outer_close(self):
        dom = "<template><template><p>x</p></template><p>y</p></template><p>visible</p>"
        self.assertEqual(safe_dom(dom)["tags"]["p"], 1)

    def test_stray_closing_skip_tag_does_not_go_negative(self):
        dom = "</template></script><p>x</p>"
        self.assertEqual(safe_dom(dom)["tags"]["p"], 1)

    def test_unclosed_script_hides_rest_of_document(self):
        self.assertEqual(safe_dom("<script><p>x</p>")["tags"]["p"], 0)

    def test_tag_names_are_case_insensitive(self):
        self.assertEqual(safe_dom("<H1>a</H1><P>b</P>")["tags"]["h1"], 1)

    def test_malformed_markup_does_not_raise(self):
        for dom in ["<a <<<", "<p", "</", "<!--", "<<p>>", "<h1 x='", "\x00<p>"]:
            with self.subTest(dom=dom):
                result = safe_dom(dom)
                self.assertIn("tags", result)

    def test_long_input_is_truncated_and_marked(self):
        dom = "<p></p>" * 10 + "x" * MAX_DOM_CHARS
        result = safe_dom(dom)
        self.assertTrue(result["truncated"])
        self.assertEqual(result["tags"]["p"], 10)

    def test_input_at_limit_is_not_truncated(self):
        result = safe_dom("x" * MAX_DOM_CHARS)
        self.assertFalse(result["truncated"])

    def test_non_string_is_rejected(self):
        with self.assertRaises(TypeError):
            safe_dom(b"<p>")
        with self.assertRaises(TypeError):
            safe_dom(None)


class SafePaint(unittest.TestCase):
    def test_output_is_fixed_size_grayscale_png(self):
        for size in [(1, 1), (3, 700), (640, 480), (1280, 900)]:
            with self.subTest(size=size):
                source = Image.new("RGB", size, (10, 200, 30))
                out = decode_output(safe_paint(png_bytes(source)))
                self.assertEqual(out.size, OUTPUT_SIZE)
                self.assertEqual(out.mode, "L")
                self.assertEqual(out.format, "PNG")

    def test_output_has_no_metadata_chunks(self):
        info = PngImagePlugin.PngInfo()
        info.add_text("Comment", SECRET)
        info.add_itxt("Title", SECRET)
        source = Image.new("RGB", (64, 48), "red")
        data = png_bytes(source, pnginfo=info, dpi=(300, 300))
        self.assertIn(b"tEXt", data)  # the input really carries metadata
        out = safe_paint(data)
        self.assertEqual(png_chunks(out), ["IHDR", "IDAT", "IEND"])
        self.assertNotIn(SECRET.encode(), out)

    def test_fine_detail_and_text_are_not_recoverable(self):
        # A one-pixel checkerboard is averaged away inside each tile.
        source = Image.new("L", (1280, 900))
        source.putdata(
            [0 if (x + y) % 2 else 255 for y in range(900) for x in range(1280)]
        )
        out = decode_output(safe_paint(png_bytes(source)))
        self.assertEqual(len(set(out.tobytes())), 1)

    def test_output_has_at_most_four_gray_levels(self):
        source = Image.new("L", (400, 300))
        source.putdata([(x * 7 + y * 13) % 256 for y in range(300) for x in range(400)])
        out = decode_output(safe_paint(png_bytes(source)))
        self.assertLessEqual(len(set(out.tobytes())), 4)
        self.assertTrue(set(out.tobytes()) <= {0, 85, 170, 255})

    def test_large_coarse_shapes_survive(self):
        source = Image.new("L", (1280, 900), 255)
        source.paste(0, (0, 0, 640, 450))
        out = decode_output(safe_paint(png_bytes(source)))
        self.assertEqual(out.getpixel((10, 10)), 0)
        self.assertEqual(out.getpixel((120, 80)), 255)

    def test_transparent_dark_pixels_become_white(self):
        source = Image.new("RGBA", (50, 50), (0, 0, 0, 0))
        out = decode_output(safe_paint(png_bytes(source)))
        self.assertEqual(set(out.tobytes()), {255})

    def test_partly_transparent_dark_pixels_are_blended_with_white(self):
        source = Image.new("RGBA", (50, 50), (0, 0, 0, 0))
        source.paste((0, 0, 0, 255), (0, 0, 25, 50))
        out = decode_output(safe_paint(png_bytes(source)))
        # The dark half is on the left of the 128x90 output.
        self.assertEqual(out.getpixel((10, 45)), 0)
        self.assertEqual(out.getpixel((110, 45)), 255)

    def test_palette_and_16_bit_inputs_are_accepted(self):
        palette = Image.new("P", (30, 30), 1)
        palette.putpalette([0, 0, 0, 255, 255, 255] + [0] * 762)
        self.assertEqual(
            decode_output(safe_paint(png_bytes(palette))).size, OUTPUT_SIZE
        )
        sixteen = Image.new("I;16", (30, 30), 40000)
        try:
            data = png_bytes(sixteen)
        except (OSError, ValueError):
            self.skipTest("this Pillow build cannot write 16-bit PNG")
        self.assertEqual(decode_output(safe_paint(data)).size, OUTPUT_SIZE)

    def test_output_is_deterministic(self):
        source = Image.new("RGB", (200, 150), "navy")
        data = png_bytes(source)
        self.assertEqual(safe_paint(data), safe_paint(data))

    def test_output_does_not_depend_on_input_size_beyond_content(self):
        small = safe_paint(png_bytes(Image.new("L", (16, 12), 128)))
        large = safe_paint(png_bytes(Image.new("L", (1600, 1200), 128)))
        self.assertEqual(small, large)

    def test_non_png_formats_are_refused(self):
        buffer = io.BytesIO()
        Image.new("RGB", (20, 20), "white").save(buffer, format="BMP")
        with self.assertRaises(PaintError):
            safe_paint(buffer.getvalue())
        buffer = io.BytesIO()
        Image.new("RGB", (20, 20), "white").save(buffer, format="JPEG")
        with self.assertRaises(PaintError):
            safe_paint(buffer.getvalue())

    def test_empty_and_garbage_inputs_are_refused(self):
        for data in [b"", b"\x89PNG", b"not an image at all" * 5, bytes(40)]:
            with self.subTest(data=data[:8]), self.assertRaises(PaintError):
                safe_paint(data)

    def test_truncated_png_is_refused(self):
        data = png_bytes(Image.new("RGB", (200, 200), "blue"))
        with self.assertRaises(PaintError):
            safe_paint(data[: len(data) // 2])

    def test_corrupt_png_data_is_refused_with_fixed_message(self):
        data = bytearray(png_bytes(Image.new("RGB", (64, 64), "green")))
        data[len(data) // 2 :] = b"\xff" * (len(data) - len(data) // 2)
        with self.assertRaises(PaintError) as ctx:
            safe_paint(bytes(data))
        self.assertEqual(str(ctx.exception), "input could not be decoded")

    def test_header_claiming_too_many_pixels_is_refused_before_decoding(self):
        with self.assertRaises(PaintError) as ctx:
            safe_paint(ihdr_only(100000, 100000))
        self.assertIn("limit", str(ctx.exception))

    def test_header_over_dimension_limit_is_refused(self):
        with self.assertRaises(PaintError):
            safe_paint(ihdr_only(redact.MAX_PNG_DIMENSION + 1, 1))

    def test_header_at_pixel_limit_passes_header_check(self):
        # The header check passes, then the missing data fails in decoding.
        with self.assertRaises(PaintError) as ctx:
            safe_paint(ihdr_only(4096, 4096))
        self.assertEqual(str(ctx.exception), "input could not be decoded")

    def test_zero_dimension_is_refused(self):
        with self.assertRaises(PaintError):
            safe_paint(ihdr_only(0, 10))

    def test_header_and_image_size_mismatch_is_refused(self):
        data = bytearray(png_bytes(Image.new("L", (10, 10), 0)))
        data[16:20] = struct.pack(">I", 20)  # claim width 20 in the IHDR
        # Recompute the IHDR CRC so only the size mismatch is left to detect.
        body = bytes(data[12:29])
        data[29:33] = struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
        with self.assertRaises(PaintError):
            safe_paint(bytes(data))

    def test_size_limit_is_checked_before_decoding(self):
        oversize = b"\x89PNG\r\n\x1a\n" + b"\x00" * (MAX_PNG_BYTES + 1)
        with self.assertRaises(PaintError) as ctx:
            safe_paint(oversize)
        self.assertEqual(str(ctx.exception), "input exceeds the size limit")

    def test_errors_do_not_echo_input(self):
        payload = f"{SECRET}".encode()
        for data in [payload, b"\x89PNG\r\n\x1a\n" + payload, ihdr_only(0, 0)]:
            with self.subTest(data=data[:12]):
                with self.assertRaises(PaintError) as ctx:
                    safe_paint(data)
                self.assertNotIn(SECRET, str(ctx.exception))

    def test_non_bytes_is_rejected(self):
        with self.assertRaises(TypeError):
            safe_paint("not bytes")
        with self.assertRaises(TypeError):
            safe_paint(None)

    def test_bytearray_and_memoryview_are_accepted(self):
        data = png_bytes(Image.new("RGB", (8, 8), "gray"))
        self.assertEqual(safe_paint(bytearray(data)), safe_paint(data))
        self.assertEqual(safe_paint(memoryview(data)), safe_paint(data))


if __name__ == "__main__":
    unittest.main()

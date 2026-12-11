#!/usr/bin/env python3
"""Verify and name the window screenshots exported from one sidebar matrix shard."""

import itertools
import json
from pathlib import Path
import re
import shutil
import struct
import sys
import tempfile
import zlib

from PIL import Image

PAGES = {
    "proxy": (
        "home", "proxies", "proxies-groups", "mesh-overview", "mesh-members",
        "mesh-subnets", "mesh-paths", "mesh-own", "rules-mine", "rules-sets",
        "rules-dns", "rules-tools", "extensions-plugins", "extensions-mappings",
        "extensions-decryption", "activity", "requests",
    ),
    "debug": (
        "activity", "extensions-plugins", "extensions-mappings", "extensions-decryption",
        "exit", "proxies", "proxies-groups", "rules-mine", "rules-sets", "rules-dns", "rules-tools",
    ),
}
STATES = ("initial", "collapsed", "reexpanded")
PNG_END = b"\x00\x00\x00\x00IEND\xae\x42\x60\x82"


def validate_png(source, name, logical_width):
    try:
        with Image.open(source, formats=("PNG",)) as image:
            if image.size not in ((logical_width, 674), (logical_width * 2, 1348)):
                raise ValueError(f"{name} has incorrect dimensions {image.width}×{image.height}")
            if image.n_frames != 1:
                raise ValueError(f"{name} has more than one frame")
            image.verify()
        # Pillow's PNG verifier stops at the IEND marker. Require its complete chunk.
        with source.open("rb") as png:
            png.seek(-len(PNG_END), 2)
            if png.read() != PNG_END:
                raise ValueError(f"{name} has an invalid PNG end chunk")
        # Chunk integrity does not guarantee that the compressed image data decodes.
        with Image.open(source, formats=("PNG",)) as image:
            image.load()
    except (OSError, SyntaxError, struct.error, zlib.error, Image.DecompressionBombError) as error:
        raise ValueError(f"{name} is not a valid PNG screenshot: {error}") from error


def collect(attachments, out, language, appearance):
    expected = {
        f"mac-sidebar-{width}-{language}-{appearance}-{mode}-{page}-{state}": width
        for mode, pages in PAGES.items()
        for width, page, state in itertools.product((900, 1024, 1280, 1440), pages, STATES)
    }
    screenshots = {}
    manifest = json.loads((attachments / "manifest.json").read_text(encoding="utf-8"))
    for test in manifest:
        for attachment in test.get("attachments", []):
            name = attachment.get("suggestedHumanReadableName", "")
            if not name.startswith("mac-sidebar-"):
                continue
            # XCTest may add an underscore and export identifier to the attachment title.
            key = re.split(r"[_.]", name, maxsplit=1)[0]
            if key not in expected or key in screenshots:
                raise ValueError(f"unexpected or duplicate sidebar attachment {name}")
            source = attachments / attachment["exportedFileName"]
            validate_png(source, name, expected[key])
            screenshots[key] = source

    missing = expected.keys() - screenshots.keys()
    if missing:
        raise ValueError(f"{len(missing)} sidebar screenshots missing: {', '.join(sorted(missing))}")
    out.mkdir(parents=True, exist_ok=True)
    for name, source in screenshots.items():
        shutil.copyfile(source, out / f"{name}.png")
    print(f"Verified {len(screenshots)} sidebar screenshots for {language}, {appearance}")


def self_test():
    with tempfile.TemporaryDirectory() as temporary:
        directory = Path(temporary)
        source = directory / "sample.png"
        for scale in (1, 2):
            Image.new("RGB", (900 * scale, 674 * scale)).save(source)
            validate_png(source, source.name, 900)
        valid = source.read_bytes()
        # The stream has a valid CRC and dimensions, but has invalid compressed pixel data.
        data = b"IDATinvalid compressed data"
        idat = struct.pack(">I", len(data) - 4) + data + struct.pack(">I", zlib.crc32(data))
        corrupt = valid[:33] + idat + PNG_END

        bad_crc = valid[:-13] + bytes([valid[-13] ^ 1]) + PNG_END
        for invalid in (valid[:24], valid[:-1], bad_crc, corrupt, b"not a PNG"):
            source.write_bytes(invalid)
            try:
                validate_png(source, source.name, 900)
            except ValueError:
                continue
            raise AssertionError("invalid PNG passed sidebar screenshot validation")

        # Even with earlier valid attachments, a later invalid attachment must fail before copying.
        source.write_bytes(corrupt)
        (directory / "valid.png").write_bytes(valid)
        initial = "mac-sidebar-900-en-light-proxy-home-initial"
        collapsed = "mac-sidebar-900-en-light-proxy-home-collapsed"
        attachments = [
            {"suggestedHumanReadableName": initial, "exportedFileName": "valid.png"},
            {"suggestedHumanReadableName": collapsed, "exportedFileName": source.name},
        ]
        (directory / "manifest.json").write_text(json.dumps([{"attachments": attachments}]), encoding="utf-8")
        out = directory / "collected"
        try:
            collect(directory, out, "en", "light")
        except ValueError as error:
            assert str(error).startswith(f"{collapsed} is not a valid PNG screenshot"), error
        else:
            raise AssertionError("collector accepted an invalid screenshot")
        assert not out.exists(), "collector wrote screenshots before validating the manifest"


if __name__ == "__main__":
    try:
        if sys.argv[1:] == ["--self-test"]:
            self_test()
        else:
            collect(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4])
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"::error::{error}")

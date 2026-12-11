#!/usr/bin/env python3
"""Verify and name the window screenshots exported from one sidebar matrix shard."""

import itertools
import json
from pathlib import Path
import re
import shutil
import struct
import sys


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
            with source.open("rb") as png:
                header = png.read(24)
            if len(header) != 24 or header[:16] != b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR":
                raise ValueError(f"{name} is not a PNG screenshot")
            width, height = struct.unpack(">II", header[16:])
            logical_width = expected[key]
            if (width, height) not in ((logical_width, 674), (logical_width * 2, 1348)):
                raise ValueError(f"{name} has incorrect dimensions {width}×{height}")
            screenshots[key] = source

    missing = expected.keys() - screenshots.keys()
    if missing:
        raise ValueError(f"{len(missing)} sidebar screenshots missing: {', '.join(sorted(missing))}")
    out.mkdir(parents=True, exist_ok=True)
    for name, source in screenshots.items():
        shutil.copyfile(source, out / f"{name}.png")
    print(f"Verified {len(screenshots)} sidebar screenshots for {language}, {appearance}")


if __name__ == "__main__":
    try:
        collect(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4])
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"::error::{error}")

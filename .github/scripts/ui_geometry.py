#!/usr/bin/env python3
"""Fail when a screenshot breaks the alignment rules of AnixOps Design (docs/ui-ux.md, "自动检查", second layer).

    python3 .github/scripts/ui_geometry.py <directory> [--out <directory>]
    python3 .github/scripts/ui_geometry.py --self-test

<directory> holds pairs: `<name>.png` and `<name>.layout.json`, written by the platform's screenshot run (Linux:
apps/linux-native/src/layout_dump.rs). A picture without a layout file, or a layout file without a picture, fails.
The layout file lists the widgets that are on the picture, all in picture pixels with the origin at its top left:

    {"schema": 1, "platform": "linux", "page": "overview", "theme": "light", "language": "en",
     "scale": 2.0, "size": [w, h], "form": false,
     "nodes": [{"id": "n3", "parent": "n1", "role": "row", "name": "...", "label": "...",
                "frame": [x, y, w, h], "fontPx": 26.0, "baselinePx": 431.0, "monospace": false}]}

`role` is one of page-content, section, row, text, icon, switch, checkbox, radio, button, badge, separator, chart, table, other.
`lines` (default 1) is the number of lines a text takes; rows of one kind (G6) have the same children, with
the same line counts. `fontPx` and `baselinePx` (the last line's baseline) are written for text where the platform knows them; a
platform that also writes `firstBaselinePx` (Android) has G8 compare that, as a wrapped value lines up with its key
on the first line. `form` is true for a page that is a
form sent with a button (a dialog or sheet); the screenshot run declares it, it is not an exception list.

The rules are guidelines/alignment.md of AnixOps Design. The tolerance is 1 pt, that is `scale` picture pixels:

  G1  checkbox        a checkbox on a page that is not a form: an instant setting is a switch
  G3  gutter          page content or a section closer to the left or right edge of the picture than the gutter
  G4  rounded section a section corner without a radius (the 2 x 2 pixels at the corner are the colour of the
                      section's inside), or a section as wide as the picture (a full-width band)
  G5  separators      the separators of one section start or end at different places, or two of them sit within 4 pt of
                      each other (a row divider drawn twice). Separator nodes are used
                      when there are any; otherwise the section is scanned for lines of 1-2 pt that run across it
  G6  row centring    the vertical centre of a row's text block is not the row's vertical centre (equal space
                      above and below), or rows of one section with the same kind of children (same role
                      sequence) have different heights
  G7  section padding the section adds padding of its own above the first row or below the last row: the
                      first row's text block starts at another distance from the section's top than from its
                      own row's top, or the last row's text block ends at another distance from the section's
                      bottom than from its own row's bottom; or the leading and trailing insets of the rows'
                      content differ
  G8  key-value row   a row with exactly one text on the left and one on the right, on the same line (a title
                      with a sentence under it is not a pair): different font size or a
                      different baseline
  G9  icon centre     an icon, switch or status dot whose vertical centre is not the centre of the row's text
  G11 badges          more than one badge in a row
  G12 text overlap    the glyph boxes of two visible texts intersect (more than 1 px in both directions). The glyph box
                      of a text is its frame, widened to the glyphs: from the first baseline up by the height of its
                      capitals (0.72 of `fontPx`; 0.88 when the label has ideographs, which stand taller) to the last
                      baseline down by the depth of its descenders (0.22 of `fontPx` when the label has one of
                      gjpqy,;()[]{}|_/@ or a letter of a script that goes below the line, 0.12 for ideographs, else 0).
                      A frame that is cut at the capitals and the baseline (Windows `TextLineBounds` Tight) is
                      thus widened to what is drawn, so a line stacked too close under another is found. A text
                      without `fontPx` and `baselinePx` is measured by its frame. Texts of the page that the dump
                      lists with an empty or off-picture frame are not visible and are not compared. A text that the dump
                      marks as partly clipped by a scrolling viewport (`visibleFrame`) is compared only by the part
                      that is drawn. Checked on Linux and Windows dumps (`G12_PLATFORMS`); chrome included.

  L1  switch size     (only a layout that says `"style": "macos-like"`, the Linux window) a switch that is not 38 x 22 pt
  L2  sidebar row     the same: a row of the navigation sidebar that is not 28 pt high
  L3  table row       the same: a row of the node table (the section named `nodes`) that is not 26 pt high

G2 and G10 are static checks in ui_lint.py.

A text whose label has no letter or digit (a dash for a missing value, a separator dot) is a placeholder: its ink has
no cap height. It is part of the text block like any text, but is measured as a capital letter on its baseline (from
the baseline up by `CAP_HEIGHT` times its `fontPx`), not by its ink. A placeholder without `fontPx` and `baselinePx`
is measured by its ink like other text.

The text block of a row (G6, G7, G9): from the top of the first line's glyphs to the baseline of the last line.
Top: the first pixel row inside the text frames whose coverage reaches half of the darkest pixel's (a cap, an
ascender, an ideograph); coverage is the difference from the background of the row. Bottom: the baselinePx of the last line when every text of the row has
one, otherwise the bottom of the dense ink (the pixel rows of the last line that hold less than a quarter of its
densest row, descenders, are not counted). The block's centre is (top + bottom) / 2; G6 and G9 compare it with
the vertical centre of the row and of the icon, switch or dot.
A row that is only a button has the button's extent as its block in G7 (a section's first and last row count even when they hold no text).
G7's insets come from element frames, not ink: leading is the smallest x of the children of the rows minus the
section's x; trailing is the section's right edge minus the largest right edge of the children of the rows that
have trailing content (a child whose centre is in the right half of its row).

Chrome. A section with `"chrome": true` (the navigation sidebar) is window chrome, not page content: G3, G4, G5 and
G7 do not apply to it; the rules of its rows (G6, G8, G9, G11) do.

Calibration (`dump-calibration`, a harness error, not a rule). Before the rules count for a page, the layout must
agree with the picture: the top and bottom edges of every section that has a background of its own, and of the
highlighted (selected) row of a chrome section, are looked up in the pixels and must lie within 1 pt of the
frame. Otherwise the dump is misaligned and the page fails with "layout dump misaligned".

Gutters. Phones keep 16 pt and desktops 24 pt (AnixOps Design guidelines/layout.md); where the platform draws a
grouped form itself, the form's inset is the gutter:

  linux    12 pt   libadwaita AdwPreferencesPage: `clamp > box { margin: 24px 12px }`, the side margin of the
                   boxed lists it draws
  android  16 pt   layout.md, phone
  ios      16 pt   layout.md, phone
  windows  24 pt   layout.md, desktop
  macos    24 pt   layout.md, desktop (app-drawn main-window content)
  macos    20 pt   the grouped `Form` (`.formStyle(.grouped)`) of the Settings window and the sheets, laid out by the
                   system: its sections carry `"system": "grouped-form"` and must be exactly 20 pt from the left and
                   from the right edge (within the 1 pt tolerance); 24 pt would be as wrong for them as 20 pt is for
                   the main window's content. A sheet is a window of its own lying over the window's picture: its
                   sections carry `"container": [x, y, w, h]` (the sheet's frame), and the inset is measured from
                   that frame instead of the picture's edges. A form in the main window lives in a column (the
                   detail column or the inspector: `"containerKind": "detail"` / `"inspector"`, `container` the
                   column's frame); the system picks its inset there, so only the symmetry is checked: the same
                   inset on the left and the right of the column, within the tolerance

Linux, Android and Windows have a layout dump. Android: apps/android-native/app/src/test/java/io/anixops/net/ui/LayoutDump.kt,
from the Compose semantics tree; its cards are Compose surfaces drawn at the page's gutter, so layout.md's 16 pt
holds. Windows: apps/windows-native/src/AnixOps.Net.App/Layout/LayoutDump.cs, from the XAML visual tree; its pages keep
their content in a 32 DIP margin, which is more than layout.md's 24 pt. The other platforms use the layout.md value
until their dump documents the inset their native form draws (a change here and in this docstring).

Every violation is a GitHub `::error title=G<n>::<page> <node> measured=<v> tolerance=<t>` line, and
`geometry-report.json` in the output directory lists the pages and violations. There is no allow list and no
inline marker: a layout that is right but fails is a rule that is wrong, and the rule is changed in AnixOps
Design (guidelines/alignment.md) first.

Python 3 and Pillow (apt: python3-pil). Nothing else.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import statistics
import sys
import tempfile
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from pathlib import Path

try:
    from PIL import Image, ImageChops, ImageDraw
except ImportError:  # pragma: no cover - the message is the point
    sys.exit("ui_geometry.py needs Pillow (apt install python3-pil, or pip install pillow)")

RESAMPLE_BOX = getattr(getattr(Image, "Resampling", Image), "BOX")

# Side gutter in pt, see the docstring for the source of every value.
# The macOS-like style's sizes in pt (LINUX_METRICS of design_tokens.py): the switch (width, height), the sidebar's row
# and the node table's row.
SWITCH_PT = (38.0, 22.0)
SIDEBAR_ROW_PT = 28.0
TABLE_ROW_PT = 26.0

GUTTER_PT = {"linux": 12.0, "android": 16.0, "ios": 16.0, "windows": 24.0, "macos": 24.0}
# A section the system lays out itself (`"system": "grouped-form"` in the layout) sits at the platform's own inset,
# on both sides: it is a platform value, not a deviation from the gutter above.
SYSTEM_INSET_PT = {("macos", "grouped-form"): 20.0}
# The Settings window and the sheets (`containerKind` `settings`, `sheet`) are held to that inset exactly. A form in a
# column of the main window (`detail`, `inspector`) is laid out by the system inside the column, which the app chooses:
# only the symmetry is checked there, never a value the system picks.
COLUMN_KINDS = {"detail", "inspector"}
ROLES = {
    "page-content", "section", "row", "text", "icon", "switch", "checkbox", "radio", "button", "badge",
    "separator", "chart", "table", "other",
}
TOLERANCE_PT = 1.0
# G12: where the glyphs of a text reach, as a share of its size, from its baseline; two texts overlap when their
# glyph boxes share more than this many picture pixels in both directions (rounding of the frames and baselines).
LATIN_ASCENT = 0.72
IDEOGRAPH_ASCENT = 0.88
LATIN_DESCENT = 0.22
IDEOGRAPH_DESCENT = 0.12
DESCENDERS = set("gjpqyQ,;()[]{}|_/@")
TEXT_OVERLAP_PX = 1.0
# The platforms G12 is checked on; the others join when their dumps have been measured against it.
G12_PLATFORMS = {"windows", "linux"}


def is_ideograph(c: str) -> bool:
    """CJK ideographs, kana, hangul and full-width forms: glyphs that stand taller and sink lower than Latin ones."""
    return 0x2E80 <= ord(c) <= 0x9FFF or 0xAC00 <= ord(c) <= 0xD7AF or 0xF900 <= ord(c) <= 0xFAFF or 0xFF00 <= ord(c) <= 0xFFEF
CAP_HEIGHT = 0.7  # cap height of a font as a share of its size, for texts that have no capital to measure
EPS = 1e-6
# A pixel is ink when one of its channels differs from the background by this much (of 255); a line that
# separates rows is much fainter than text, so it has its own threshold.
INK_DELTA = 24
# The top of the text is the first pixel row whose coverage reaches this share of the darkest pixel's: the
# position of the glyphs' top edge as Pango reports it (an anti-aliased row with a faint tail is not ink).
TOP_SHARE = 0.5
LINE_DELTA = 6
# A text line's row of pixels counts when it holds at least this share of the line's densest row.
DENSE_SHARE = 0.25
# CIE76 colour difference below which two colours are the same (a just noticeable difference is about 2.3).
SAME_COLOUR = 1.0
# A separator found in the pixels is at least this share of the section's width.
LINE_MIN_SHARE = 0.25
# Font sizes are exact; two texts are the same size when they differ by less than this many pt.
FONT_EPS_PT = 0.5


class LayoutError(Exception):
    """The layout file or the picture is not what the checker reads."""


@dataclass
class Node:
    id: str
    parent: str | None
    role: str
    name: str
    label: str
    frame: tuple[float, float, float, float]
    font_px: float | None = None
    baseline_px: float | None = None
    first_baseline_px: float | None = None
    lines: int = 1
    monospace: bool = False
    chrome: bool = False
    system: str = ""
    # The frame of what a system section sits in (a sheet's content): its inset is measured from this, not the picture.
    container: tuple[float, float, float, float] | None = None
    # What the container is: `settings`, `sheet`, `detail` (the main window's content column) or `inspector`.
    container_kind: str = ""
    # The part of the frame a scrolling viewport leaves visible, when it cuts the widget (`visibleFrame`); the frame stays real.
    visible_frame: tuple[float, float, float, float] | None = None

    @property
    def drawn_top(self) -> float:
        """The top of what is drawn of the widget: its frame's, or the visible part's when a viewport cuts it."""
        return self.visible_frame[1] if self.visible_frame is not None else self.frame[1]

    @property
    def drawn_bottom(self) -> float:
        return self.visible_frame[1] + self.visible_frame[3] if self.visible_frame is not None else self.frame[1] + self.frame[3]

    @property
    def x0(self) -> float:
        return self.frame[0]

    @property
    def y0(self) -> float:
        return self.frame[1]

    @property
    def x1(self) -> float:
        return self.frame[0] + self.frame[2]

    @property
    def y1(self) -> float:
        return self.frame[1] + self.frame[3]

    @property
    def cy(self) -> float:
        return self.frame[1] + self.frame[3] / 2


@dataclass
class Violation:
    rule: str
    page: str
    node: str
    measured: float
    tolerance: float
    detail: str = ""

    def annotation(self) -> str:
        text = f"{self.page} {self.node} measured={self.measured:.1f}px tolerance={self.tolerance:.1f}px"
        if self.detail:
            text += f" ({self.detail})"
        text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
        return f"::error title={self.rule}::{text}"

    def as_json(self) -> dict:
        return {
            "rule": self.rule, "page": self.page, "node": self.node, "measured": round(self.measured, 2),
            "tolerance": round(self.tolerance, 2), "detail": self.detail,
        }


@dataclass
class Page:
    name: str
    platform: str
    page: str
    theme: str
    scale: float
    size: tuple[int, int]
    form: bool
    nodes: list[Node]
    image: Image.Image
    empty: str = ""
    # The picture is drawn in the macOS-like style of a platform (`"style": "macos-like"`): L1-L3 apply.
    style: str = ""
    by_id: dict[str, Node] = field(default_factory=dict)

    @property
    def tolerance(self) -> float:
        return TOLERANCE_PT * self.scale


def load_page(picture: Path, layout: Path) -> Page:
    try:
        data = json.loads(layout.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise LayoutError(f"{layout.name}: not readable: {error}") from error
    try:
        if data["schema"] != 1:
            raise LayoutError(f"{layout.name}: schema {data['schema']}, expected 1")
        platform = data["platform"]
        if platform not in GUTTER_PT:
            raise LayoutError(f"{layout.name}: unknown platform {platform!r}")
        scale = float(data["scale"])
        if scale <= 0:
            raise LayoutError(f"{layout.name}: scale {scale}")
        nodes = []
        for raw in data["nodes"]:
            if raw["role"] not in ROLES:
                raise LayoutError(f"{layout.name}: unknown role {raw['role']!r}")
            x, y, w, h = (float(value) for value in raw["frame"])
            nodes.append(Node(
                id=raw["id"], parent=raw.get("parent"), role=raw["role"], name=raw.get("name") or "",
                label=raw.get("label") or "", frame=(x, y, w, h), font_px=raw.get("fontPx"),
                baseline_px=raw.get("baselinePx"), first_baseline_px=raw.get("firstBaselinePx"), lines=int(raw.get("lines", 1)), monospace=bool(raw.get("monospace", False)),
                chrome=bool(raw.get("chrome", False)), system=str(raw.get("system") or ""),
                container=tuple(float(v) for v in raw["container"]) if raw.get("container") else None,
                container_kind=str(raw.get("containerKind") or ""),
                visible_frame=tuple(float(v) for v in raw["visibleFrame"]) if raw.get("visibleFrame") else None,
            ))
        empty = data.get("empty", "")
        if not isinstance(empty, str):
            raise LayoutError(f"{layout.name}: `empty` must be a string, the reason the page has no nodes")
        if not nodes and not empty.strip():
            raise LayoutError(f"{layout.name[: -len('.layout.json')]} has no marked nodes (the exporter wrote none and gave no `empty` reason)")
        if nodes and empty:
            raise LayoutError(f"{layout.name}: `empty` ({empty!r}) is set but the page has {len(nodes)} nodes")
        size = (int(data["size"][0]), int(data["size"][1]))
        page = Page(
            name=picture.stem, platform=platform, page=data.get("page", ""), theme=data.get("theme", ""),
            scale=scale, size=size, form=bool(data.get("form", False)), nodes=nodes, image=None,  # type: ignore
            empty=empty, style=str(data.get("style") or ""),
        )
    except (KeyError, TypeError, ValueError, IndexError) as error:
        raise LayoutError(f"{layout.name}: missing or wrong field: {error!r}") from error
    try:
        with Image.open(picture) as opened:
            page.image = opened.convert("RGB")
    except OSError as error:
        raise LayoutError(f"{picture.name}: not a picture: {error}") from error
    if page.image.size != size:
        raise LayoutError(f"{picture.name} is {page.image.size[0]}x{page.image.size[1]}, its layout says {size[0]}x{size[1]}")
    page.by_id = {node.id: node for node in nodes}
    if len(page.by_id) != len(nodes):
        raise LayoutError(f"{layout.name}: node ids are not unique")
    return page


# ---------------------------------------------------------------- the tree

class Tree:
    """Who is inside whom: the nearest row, section and button around every node, from the `parent` links."""

    def __init__(self, page: Page) -> None:
        self.page = page
        self.children: dict[str | None, list[Node]] = defaultdict(list)
        for node in page.nodes:
            self.children[node.parent if node.parent in page.by_id else None].append(node)
        self.row: dict[str, Node | None] = {}
        self.section: dict[str, Node | None] = {}
        self.button: dict[str, Node | None] = {}
        for node in page.nodes:
            self.row[node.id] = self.nearest(node, "row")
            self.section[node.id] = self.nearest(node, "section")
            self.button[node.id] = self.nearest(node, "button")

    def nearest(self, node: Node, role: str) -> Node | None:
        seen = set()
        current = self.page.by_id.get(node.parent) if node.parent else None
        while current is not None and current.id not in seen:
            if current.role == role:
                return current
            seen.add(current.id)
            current = self.page.by_id.get(current.parent) if current.parent else None
        return None

    def in_row(self, row: Node, *roles: str, outside_buttons: bool = False) -> list[Node]:
        """The nodes of the given roles that belong to this row and not to a row inside it."""
        found = []
        for node in self.page.nodes:
            if node.role not in roles or self.row[node.id] is not row:
                continue
            if outside_buttons:
                # A text inside a button belongs to the button; the nearest of row and button decides.
                button = self.button[node.id]
                if button is not None and self.inside(button, row):
                    continue
            found.append(node)
        return found

    def inside(self, node: Node, ancestor: Node) -> bool:
        current = node
        seen = set()
        while current.parent in self.page.by_id and current.id not in seen:
            seen.add(current.id)
            current = self.page.by_id[current.parent]
            if current is ancestor:
                return True
        return False

    def rows_of(self, section: Node) -> list[Node]:
        rows = [n for n in self.page.nodes if n.role == "row" and self.section[n.id] is section]
        return sorted(rows, key=lambda n: (n.y0, n.x0))


def describe(node: Node) -> str:
    return f'{node.role} "{node.label or node.name}"'


# ---------------------------------------------------------------- pixels

def lab(rgb: tuple[int, int, int]) -> tuple[float, float, float]:
    """sRGB to CIE L*a*b* (D65)."""
    def linear(value: int) -> float:
        value /= 255
        return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4

    r, g, b = (linear(v) for v in rgb[:3])
    x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883

    def f(t: float) -> float:
        return t ** (1 / 3) if t > 216 / 24389 else (24389 / 27 * t + 16) / 116

    fx, fy, fz = f(x), f(y), f(z)
    return 116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)


def delta_e(a: tuple[int, int, int], b: tuple[int, int, int]) -> float:
    return math.dist(lab(a), lab(b))


def pixel_box(page: Page, x0: float, y0: float, x1: float, y1: float) -> tuple[int, int, int, int] | None:
    """The picture pixels a frame covers, clipped to the picture; None when nothing is left."""
    width, height = page.image.size
    box = (max(0, round(x0)), max(0, round(y0)), min(width, round(x1)), min(height, round(y1)))
    return box if box[2] > box[0] and box[3] > box[1] else None


def background(page: Page, box: tuple[int, int, int, int]) -> tuple[int, int, int]:
    """The colour most pixels of the box have: the fill behind whatever is drawn on it."""
    region = page.image.crop(box)
    colours = region.getcolors(maxcolors=region.size[0] * region.size[1])
    return max(colours or [(1, (0, 0, 0))])[1]


def ink_mask(page: Page, box: tuple[int, int, int, int], bg: tuple[int, int, int], delta: int,
             share: float = 0.0) -> Image.Image:
    """A picture of the box that is white where a channel is more than `delta` away from `bg`; with `share`,
    more than that share of the strongest difference in the box too (half coverage of the darkest pixel)."""
    region = page.image.crop(box)
    difference = ImageChops.difference(region, Image.new("RGB", region.size, bg))
    channels = difference.split()
    peak = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2])
    if share:
        delta = max(delta, int(share * peak.getextrema()[1]))
    return peak.point(lambda value: 255 if value > delta else 0)


def ink_extent(page: Page, frames: list[Node], within: Node | None = None) -> tuple[int, int, int, int] | None:
    """The ink of the text in these frames as (left, top, right, bottom) in picture pixels, or None.

    The background is what most pixels of `within` (the row; the frame itself when not given) have, not what
    most pixels of the text's own frame have, which text can fill. Left, top and right are the ink's own: the
    top is the first pixel row with at least half the darkest pixel's coverage (a cap, an ascender, an
    ideograph). The bottom is that of the dense part
    of the last line of text, so a descender does not move it. The frames are taken one by one; the result
    spans them."""
    around = pixel_box(page, within.x0, within.y0, within.x1, within.y1) if within else None
    found = []
    for frame in frames:
        box = pixel_box(page, frame.x0, frame.y0, frame.x1, frame.y1)
        if box is None:
            continue
        mask = ink_mask(page, box, background(page, around or box), INK_DELTA)
        bounds = mask.getbbox()
        if bounds is None:
            continue
        height = mask.size[1]
        # Share of ink pixels per pixel row, 0..255.
        density = list(mask.resize((1, height), RESAMPLE_BOX).tobytes())
        last = height
        while density[last - 1] == 0:
            last -= 1
        first = last
        while first > 0 and density[first - 1] > 0:
            first -= 1
        peak = max(density[first:last])
        bottom = max(i for i in range(first, last) if density[i] >= DENSE_SHARE * peak) + 1
        solid = ink_mask(page, box, background(page, around or box), INK_DELTA, TOP_SHARE).getbbox()
        top = solid[1] if solid else bounds[1]
        found.append((box[0] + bounds[0], box[1] + top, box[0] + bounds[2], box[1] + bottom))
    if not found:
        return None
    return (min(f[0] for f in found), min(f[1] for f in found), max(f[2] for f in found), max(f[3] for f in found))


# ---------------------------------------------------------------- the rules

class Checker:
    def __init__(self, page: Page) -> None:
        self.page = page
        self.tree = Tree(page)
        self.tol = page.tolerance
        self.violations: list[Violation] = []
        self.checked: Counter[str] = Counter()
        self._ink: dict[str, tuple[int, int, int, int] | None] = {}

    def fail(self, rule: str, node: Node | str, measured: float, tolerance: float, detail: str = "") -> None:
        name = node if isinstance(node, str) else describe(node)
        self.violations.append(Violation(rule, self.page.name, name, measured, tolerance, detail))

    def row_texts(self, row: Node) -> list[Node]:
        return self.tree.in_row(row, "text", outside_buttons=True)

    @staticmethod
    def placeholder(text: Node) -> bool:
        """A text with no letter or digit in it (a dash for a value that is not there, a separator dot) whose font size
        and baseline the platform wrote: its glyphs have no cap height, so its ink says nothing about where its line
        sits."""
        return (bool(text.label) and not any(c.isalnum() for c in text.label)
                and text.font_px is not None and text.baseline_px is not None)

    def row_ink(self, row: Node) -> tuple[int, int, int, int] | None:
        """The ink of the row's text; the frames of the row's texts are the only place it is looked for. A placeholder
        is measured as a capital letter on its baseline: from the baseline up by the cap height of its font size."""
        if row.id not in self._ink:
            clipped = []
            marks = []
            for t in self.row_texts(row):
                if self.placeholder(t):
                    marks.append((t.baseline_px - CAP_HEIGHT * t.font_px, t.baseline_px))
                    continue
                clipped.append(Node(t.id, t.parent, t.role, t.name, t.label,
                                    (max(t.x0, row.x0), max(t.y0, row.y0), min(t.x1, row.x1) - max(t.x0, row.x0),
                                     min(t.y1, row.y1) - max(t.y0, row.y0))))
            found = ink_extent(self.page, clipped, row) if clipped else None
            if marks:
                top = min(m[0] for m in marks)
                bottom = max(m[1] for m in marks)
                # The extent is (left, top, right, bottom); only the vertical part is used for the block.
                found = (0, top, 0, bottom) if found is None else (found[0], min(found[1], top), found[2], max(found[3], bottom))
            self._ink[row.id] = found
        return self._ink[row.id]

    def block(self, row: Node) -> tuple[float, float] | None:
        """Top and bottom of the row's text block: the top of the first line's glyphs, and the baseline of the last
        line (the dense ink's bottom when a text has no baseline)."""
        ink = self.row_ink(row)
        if ink is None:
            return None
        baselines = [t.baseline_px for t in self.row_texts(row)]
        bottom = max(baselines) if baselines and all(b is not None for b in baselines) else ink[3]
        return float(ink[1]), float(bottom)

    def content(self, row: Node) -> tuple[float, float] | None:
        """What G7 measures a row by: its text block, or, for a row that is only a button (a full-width action such as
        "use a custom certificate"), the button's own extent. The row's content is the button there, so a section whose
        first or last row is such a row is measured at that row, not at the nearest row that has text."""
        block = self.block(row)
        if block is not None:
            return block
        if self.row_texts(row):
            return None
        buttons = self.tree.in_row(row, "button")
        if not buttons:
            return None
        return min(b.y0 for b in buttons), max(b.y1 for b in buttons)

    def edges(self, x: float, y0: float, y1: float, inside, outside, outside_below=None) -> tuple[int, int] | None:
        """Where, on the pixel column x, the colour `inside` starts near y0 and ends near y1 (pixel rows, the end
        exclusive). A pixel is inside when it is closer to `inside` than to `outside` (above), or to `outside_below`
        when the edge at y1 has a different colour beyond it (the gap under a card is not the backdrop above it)."""
        width, height = self.page.image.size
        span = round(8 * self.page.scale)
        column = round(x)
        if not 0 <= column < width:
            return None

        def inner(y: int, beyond) -> bool:
            pixel = self.page.image.getpixel((column, y))
            return delta_e(pixel, inside) < delta_e(pixel, beyond)

        below = outside if outside_below is None else outside_below
        top = [y for y in range(max(0, round(y0) - span), min(height, round(y0) + span + 1)) if inner(y, outside)]
        bottom = [y for y in range(max(0, round(y1) - span), min(height, round(y1) + span)) if inner(y, below)]
        if not top or not bottom:
            return None
        return top[0], bottom[-1] + 1

    def calibrate(self) -> None:
        """The layout must be where the pixels are: see the docstring ("Calibration")."""
        scale = self.page.scale
        width, height = self.page.image.size
        gap = round(6 * scale)
        for section in (n for n in self.page.nodes if n.role == "section"):
            if section.chrome:
                # The selected row of the sidebar: a row with a colour of its own, looked up on a column with no ink around the row's middle.
                box = pixel_box(self.page, section.x0, section.y0, section.x1, section.y1)
                if box is None:
                    continue
                fill = background(self.page, box)
                for row in self.tree.rows_of(section):
                    mid = round((row.y0 + row.y1) / 2)
                    for share in (0.92, 0.8, 0.65, 0.5):
                        x = round(row.x0 + share * row.frame[2])
                        if not (0 <= x < width and 0 <= mid < height):
                            continue
                        colour = self.page.image.getpixel((x, mid))
                        free = all(
                            delta_e(self.page.image.getpixel((x, y)), colour) < SAME_COLOUR
                            for y in range(max(0, mid - round(4 * scale)), min(height, mid + round(4 * scale) + 1))
                        )
                        if not free:
                            continue
                        if delta_e(colour, fill) >= SAME_COLOUR:
                            self.checked["calibration"] += 1
                            self.check_edges(row, x, colour, fill)
                        break
                continue
            box = pixel_box(self.page, section.x0, section.y0, section.x1, section.y1)
            if box is None or section.y0 - gap < 0 or section.y1 + gap >= height:
                continue
            fill = background(self.page, box)
            x = (section.x0 + section.x1) / 2
            above = self.page.image.getpixel((round(x), round(section.y0) - gap))
            below = self.page.image.getpixel((round(x), round(section.y1) + gap))
            if delta_e(above, fill) < SAME_COLOUR or delta_e(below, fill) < SAME_COLOUR:
                # No background of its own to look for.
                continue
            self.checked["calibration"] += 1
            self.check_edges(section, x, fill, above, below)

    def backdrop_flat(self, node: Node, y: float) -> bool:
        """Whether the page behind `node` is one flat colour around the height y: the pixel columns just left and right
        of the node, 8 pt above to 8 pt below y. A gradient there (the soft fade a toolbar draws over the content that
        scrolls under it) hides the edge being looked for: the outside of the edge is as dark as the inside, so the
        pixels cannot say where the edge is. The columns are outside the node, so a misplaced frame cannot make them
        uneven."""
        width, height = self.page.image.size
        span = round(8 * self.page.scale)
        gap = round(4 * self.page.scale)
        for x in (round(node.x0) - gap, round(node.x1) + gap - 1):
            if not 0 <= x < width:
                continue
            column = [
                self.page.image.getpixel((x, row))
                for row in range(max(0, round(y) - span), min(height, round(y) + span + 1))
            ]
            if column and any(delta_e(pixel, column[0]) >= SAME_COLOUR for pixel in column):
                return False
        return True

    def check_edges(self, node: Node, x: float, inside, outside, outside_below=None) -> None:
        found = self.edges(x, node.y0, node.y1, inside, outside, outside_below)
        if found is None:
            return
        # An edge that lies in a gradient of the backdrop cannot be located in the pixels: not judged (as a corner that
        # is not on the picture is not).
        top = abs(found[0] - node.y0) if self.backdrop_flat(node, node.y0) else 0.0
        bottom = abs(found[1] - node.y1) if self.backdrop_flat(node, node.y1) else 0.0
        off = max(top, bottom)
        if off > self.tol + EPS:
            self.fail("dump-calibration", node, off, self.tol,
                      f"layout dump misaligned: frame y {node.y0:.1f}px to {node.y1:.1f}px, pixels {found[0]}px to {found[1]}px")

    def run(self) -> None:
        self.calibrate()
        self.g1()
        self.g3()
        self.g4()
        self.g5()
        self.g6()
        self.g7()
        self.g8()
        self.g9()
        self.g11()
        self.g12()
        self.l1()
        self.l2()
        self.l3()

    # G1: a checkbox is for a form that a button sends.
    def g1(self) -> None:
        for node in self.page.nodes:
            if node.role != "checkbox":
                continue
            self.checked["G1"] += 1
            if not self.page.form:
                self.fail("G1", node, 1, 0, "a setting that takes effect at once is a switch")

    # G3: content keeps the side gutter.
    def g3(self) -> None:
        width = self.page.image.size[0]
        gutter = GUTTER_PT[self.page.platform] * self.page.scale
        for node in self.page.nodes:
            if node.role not in ("page-content", "section") or node.chrome:
                continue
            self.checked["G3"] += 1
            left, right = node.x0, width - node.x1
            if node.system and node.container is not None:
                # A sheet is a window of its own on the picture: the grouped form's inset is from the sheet's edges.
                left, right = node.x0 - node.container[0], node.container[0] + node.container[2] - node.x1
            inset = SYSTEM_INSET_PT.get((self.page.platform, node.system)) if node.system else None
            if inset is not None and node.container_kind in COLUMN_KINDS:
                # A column of the main window: the system lays the form out and the app only chooses the column, so the
                # form is centred in it, the same inset on both sides.
                if abs(left - right) > self.tol + EPS:
                    self.fail("G3", node, abs(left - right), 0.0,
                              f"left {left:.1f}px, right {right:.1f}px in the {node.container_kind} column, "
                              f"the system's grouped form insets both sides alike")
            elif inset is not None:
                # The system's own inset, exactly: both sides, within the tolerance.
                want = inset * self.page.scale
                if abs(left - want) > self.tol + EPS or abs(right - want) > self.tol + EPS:
                    self.fail("G3", node, left if abs(left - want) >= abs(right - want) else right, want,
                              f"left {left:.1f}px, right {right:.1f}px, the system's grouped form insets {want:.1f}px")
            elif min(left, right) < gutter - EPS:
                self.fail("G3", node, min(left, right), gutter, f"left {left:.1f}px, right {right:.1f}px")

    # G4: sections are rounded cards, not bands.
    def g4(self) -> None:
        width, height = self.page.image.size
        for node in self.page.nodes:
            if node.role != "section" or node.chrome:
                continue
            self.checked["G4"] += 1
            if node.frame[2] >= width - 2 - EPS:
                self.fail("G4", node, node.frame[2], width - 2, "full-width band")
                continue
            box = pixel_box(self.page, node.x0, node.y0, node.x1, node.y1)
            if box is None:
                continue
            fill = background(self.page, box)
            square = 0
            left, top, right, bottom = round(node.x0), round(node.y0), round(node.x1), round(node.y1)
            for cx, cy in ((left, top), (right - 2, top), (left, bottom - 2), (right - 2, bottom - 2)):
                # A corner that is not on the picture (the section runs on under the edge) cannot be judged.
                if cx < 0 or cy < 0 or cx + 2 > width or cy + 2 > height:
                    continue
                # Nor can a corner whose backdrop is a gradient: the pixels outside the radius are the card's colour there.
                if not self.backdrop_flat(node, cy):
                    continue
                pixels = [self.page.image.getpixel((cx + dx, cy + dy)) for dx in (0, 1) for dy in (0, 1)]
                if all(delta_e(p, fill) < SAME_COLOUR for p in pixels):
                    square += 1
            if square:
                self.fail("G4", node, square, 0, f"{square} of 4 corners have no radius")

    # G5: every separator of a section has the same start and end.
    def g5(self) -> None:
        for section in (n for n in self.page.nodes if n.role == "section" and not n.chrome):
            lines = [
                (n.x0, n.x1, describe(n), (n.y0 + n.y1) / 2)
                for n in self.page.nodes
                if n.role == "separator" and self.tree.section[n.id] is section
                and section.drawn_top - EPS <= (n.y0 + n.y1) / 2 <= section.drawn_bottom + EPS
            ]
            source = "nodes"
            if not lines:
                lines = self.scan_lines(section)
                source = "pixels"
            self.g5_doubled(section, lines if source == "pixels" else self.scan_lines(section) or lines)
            if len(lines) < 2:
                continue
            self.checked["G5"] += 1
            start = max(line[0] for line in lines) - min(line[0] for line in lines)
            end = max(line[1] for line in lines) - min(line[1] for line in lines)
            worst = max(start, end)
            if worst > self.tol + EPS:
                self.fail("G5", section, worst, self.tol,
                          f"{len(lines)} separators from {source}, start spread {start:.1f}px, end spread {end:.1f}px")

    def g5_doubled(self, section: Node, lines: list[tuple[float, float, str, float]]) -> None:
        """Two separate horizontal lines within 4 pt of each other that cover the same stretch of the section are a row
        divider drawn twice (the row's own line and the list's, stacked): one inset line between rows is the rule. The
        pixels decide when they show lines, because a line of the stylesheet is not a node."""
        limit = 4 * self.page.scale
        ordered = sorted(lines, key=lambda line: line[3])
        for upper, lower in zip(ordered, ordered[1:]):
            gap = lower[3] - upper[3]
            overlap = min(upper[1], lower[1]) - max(upper[0], lower[0])
            if 0.5 < gap <= limit and overlap > 0:
                self.checked["G5"] += 1
                self.fail("G5", section, gap, 0,
                          f"two separators {gap:.1f}px apart ({upper[2]}, {lower[2]}): a row divider drawn twice")

    def scan_lines(self, section: Node) -> list[tuple[float, float, str, float]]:
        """Lines across a section found in the pixels: 1-2 pt high, continuous over a quarter of its width."""
        edge = math.ceil(2 * self.page.scale) + 1
        # Only the part a scrolling viewport leaves visible: below it the picture shows the window's own chrome, whose
        # borders are not the section's separators.
        box = pixel_box(self.page, section.x0, max(section.y0, section.drawn_top) + edge,
                        section.x1, min(section.y1, section.drawn_bottom) - edge)
        if box is None:
            return []
        fill = background(self.page, box)
        mask = ink_mask(self.page, box, fill, LINE_DELTA)
        # What is inside a `chart` is the chart's own gridlines and baselines, not a row separator: its pixels are not
        # scanned. A `table` drawn inside the card is the same: its header rule and row rules are inset by the table's
        # own cell padding, they are not the card's separators.
        blank = ImageDraw.Draw(mask)
        for chart in (n for n in self.page.nodes if n.role in ("chart", "table") and self.tree.section.get(n.id) is section):
            blank.rectangle((
                math.floor(chart.x0) - box[0], math.floor(chart.y0) - box[1],
                math.ceil(chart.x1) - box[0], math.ceil(chart.y1) - box[1],
            ), fill=0)
        width, height = mask.size
        data = mask.tobytes()
        longest = []
        for y in range(height):
            runs = [(m.start(), m.end()) for m in re.finditer(b"\xff+", data[y * width:(y + 1) * width])]
            runs = [r for r in runs if r[1] - r[0] >= LINE_MIN_SHARE * width]
            longest.append(max(runs, key=lambda r: r[1] - r[0]) if runs else None)
        max_thickness = math.ceil(2 * self.page.scale)
        lines = []
        y = 0
        while y < height:
            if longest[y] is None:
                y += 1
                continue
            end = y
            while end < height and longest[end] is not None:
                end += 1
            thickness = end - y
            if thickness <= max_thickness:
                starts = [longest[i][0] for i in range(y, end)]
                ends = [longest[i][1] for i in range(y, end)]
                lines.append((box[0] + min(starts), box[0] + max(ends), f"line at y={box[1] + y}", box[1] + (y + end) / 2))
            y = end
        return lines

    # G6: the text block is centred in its row; rows of one kind are as high as each other.
    def g6(self) -> None:
        for row in (n for n in self.page.nodes if n.role == "row"):
            block = self.block(row)
            if block is None:
                continue
            # A text block that the viewport cuts is not drawn whole: its centre cannot be read from what is visible.
            if block[0] < row.drawn_top - EPS or block[1] > row.drawn_bottom + EPS:
                continue
            self.checked["G6"] += 1
            off = abs((block[0] + block[1]) / 2 - (row.y0 + row.y1) / 2)
            if off > self.tol + EPS:
                self.fail("G6", row, off, self.tol,
                          f"text block {block[0]:.1f}px to {block[1]:.1f}px, row {row.y0:.1f}px to {row.y1:.1f}px")
        for section in (n for n in self.page.nodes if n.role == "section"):
            kinds = defaultdict(list)
            for row in self.tree.rows_of(section):
                # A row's kind: its children's roles and, for a text, how many lines it takes (a row with a wrapped
                # sentence is not the same kind as one whose sentence fits a line).
                # On macOS the dump names a grouped-form row by its control and text lines (`form-row-popup-1`), as the
                # system gives each control its own row height; only that name is part of the kind. Any other row name
                # (on any platform) is not, so rows a page names one by one are still compared with each other.
                control = row.name if self.page.platform == "macos" and row.name.startswith("form-row-") else ""
                kinds[(control, tuple((c.role, c.lines if c.role == "text" else 1) for c in self.tree.children[row.id]))].append(row)
            for rows in kinds.values():
                if len(rows) < 2:
                    continue
                self.checked["G6"] += 1
                heights = [r.frame[3] for r in rows]
                spread = max(heights) - min(heights)
                if spread > self.tol + EPS:
                    tallest = max(rows, key=lambda r: r.frame[3])
                    self.fail("G6", tallest, spread, self.tol,
                              f"rows of one kind are {min(heights):.1f}px to {max(heights):.1f}px high")

    # G7: a section's padding matches its rows.
    def g7(self) -> None:
        for section in (n for n in self.page.nodes if n.role == "section" and not n.chrome):
            rows = [(r, self.content(r)) for r in self.tree.rows_of(section)]
            rows = [(r, b) for r, b in rows if b is not None]
            if not rows:
                continue
            self.checked["G7"] += 1
            # The section adds nothing of its own: the distance from its edge to the text block is the row's own.
            first_row, first_block = rows[0]
            last_row, last_block = rows[-1]
            for label, got, own in (
                ("top", first_block[0] - section.y0, first_block[0] - first_row.y0),
                ("bottom", section.y1 - last_block[1], last_row.y1 - last_block[1]),
            ):
                # An end of the section that a viewport cuts (or whose row it cuts) is not drawn: no padding to read.
                if label == "top" and (section.drawn_top > section.y0 + EPS or first_block[0] < section.drawn_top - EPS):
                    continue
                if label == "bottom" and (section.drawn_bottom < section.y1 - EPS or last_block[1] > section.drawn_bottom + EPS):
                    continue
                if abs(got - own) > self.tol + EPS:
                    self.fail("G7", section, abs(got - own), self.tol,
                              f"{label} padding {got:.1f}px, its row has {own:.1f}px")
            leading = None
            trailing_edge = None
            for row, _ in rows:
                members = self.tree.in_row(row, "text", "icon", "switch", "checkbox", "radio", "button", "badge")
                if not members:
                    continue
                low = min(m.x0 for m in members)
                leading = low if leading is None else min(leading, low)
                if any((m.x0 + m.x1) / 2 > (row.x0 + row.x1) / 2 for m in members):
                    high = max(m.x1 for m in members)
                    trailing_edge = high if trailing_edge is None else max(trailing_edge, high)
            if leading is not None and trailing_edge is not None:
                left, right = leading - section.x0, section.x1 - trailing_edge
                if abs(left - right) > self.tol + EPS:
                    self.fail("G7", section, abs(left - right), self.tol,
                              f"leading inset {left:.1f}px, trailing inset {right:.1f}px")

    # G8: a key-value row has one font size and one baseline.
    def g8(self) -> None:
        for row in (n for n in self.page.nodes if n.role == "row"):
            texts = self.row_texts(row)
            middle = (row.x0 + row.x1) / 2
            left = [t for t in texts if (t.x0 + t.x1) / 2 < middle]
            right = [t for t in texts if (t.x0 + t.x1) / 2 >= middle]
            if len(left) != 1 or len(right) != 1:
                continue
            key, value = left[0], right[0]
            # A key and its value share a line: a title with a long sentence under it is two lines of the left
            # column, even when the sentence's centre falls in the row's right half.
            if min(key.y1, value.y1) - max(key.y0, value.y0) <= EPS:
                continue
            self.checked["G8"] += 1
            if key.font_px is not None and value.font_px is not None:
                difference = abs(key.font_px - value.font_px)
                if difference > FONT_EPS_PT * self.page.scale + EPS:
                    self.fail("G8", row, difference, FONT_EPS_PT * self.page.scale,
                              f'font size {key.font_px:.1f}px "{key.label}" vs {value.font_px:.1f}px "{value.label}"')
            key_line, value_line = self.baseline(key), self.baseline(value)
            if key_line is not None and value_line is not None and abs(key_line - value_line) > self.tol + EPS:
                self.fail("G8", row, abs(key_line - value_line), self.tol,
                          f'baseline {key_line:.1f}px "{key.label}" vs {value_line:.1f}px "{value.label}"')

    def baseline(self, text: Node) -> float | None:
        """The text's baseline: the platform's (the first line's when it gives both: a key and a value that wrap
        line up on their first lines), or the bottom of the ink without descenders."""
        if text.first_baseline_px is not None:
            return text.first_baseline_px
        if text.baseline_px is not None:
            return text.baseline_px
        ink = ink_extent(self.page, [text], self.tree.row[text.id])
        return None if ink is None else float(ink[3])

    # G9: an icon, a switch or a dot is centred on the row's text.
    def g9(self) -> None:
        for row in (n for n in self.page.nodes if n.role == "row"):
            block = self.block(row)
            if block is None:
                continue
            centre = (block[0] + block[1]) / 2
            for item in self.tree.in_row(row, "icon", "switch"):
                self.checked["G9"] += 1
                off = abs(item.cy - centre)
                if off > self.tol + EPS:
                    self.fail("G9", item, off, self.tol, f'in row "{row.label or row.name}", text centre {centre:.1f}px, centre {item.cy:.1f}px')

    # L1-L3: the sizes of the macOS-like style (docs/ui-ux.md, Linux). The numbers are LINUX_METRICS in design_tokens.py
    # (user decision 2026-12-06: Windows and Linux draw native controls like the Mac); they apply only to a layout that
    # says `"style": "macos-like"`, and the same tolerance as the other rules.
    def l1(self) -> None:
        """L1: a switch is a 38 x 22 capsule."""
        if self.page.style != "macos-like":
            return
        scale = self.page.scale
        for node in self.page.nodes:
            if node.role != "switch":
                continue
            self.checked["L1"] += 1
            for measured, wanted, what in ((node.frame[2], SWITCH_PT[0], "width"), (node.frame[3], SWITCH_PT[1], "height")):
                off = abs(measured - wanted * scale)
                if off > self.tol + EPS:
                    self.fail("L1", node, off, self.tol, f"switch {what} {measured / scale:.1f}pt, expected {wanted:.0f}pt")
                    break

    def l2(self) -> None:
        """L2: a row of the sidebar is 28 high."""
        if self.page.style != "macos-like":
            return
        for section in (n for n in self.page.nodes if n.role == "section" and n.chrome):
            for row in (n for n in self.page.nodes if n.role == "row" and n.parent == section.id):
                self.checked["L2"] += 1
                off = abs(row.frame[3] - SIDEBAR_ROW_PT * self.page.scale)
                if off > self.tol + EPS:
                    self.fail("L2", row, off, self.tol, f"sidebar row {row.frame[3] / self.page.scale:.1f}pt, expected {SIDEBAR_ROW_PT:.0f}pt")

    def l3(self) -> None:
        """L3: a row of the node table is 26 high."""
        if self.page.style != "macos-like":
            return
        for section in (n for n in self.page.nodes if n.role == "section" and n.name == "nodes"):
            for row in (n for n in self.page.nodes if n.role == "row" and n.parent == section.id):
                self.checked["L3"] += 1
                off = abs(row.frame[3] - TABLE_ROW_PT * self.page.scale)
                if off > self.tol + EPS:
                    self.fail("L3", row, off, self.tol, f"table row {row.frame[3] / self.page.scale:.1f}pt, expected {TABLE_ROW_PT:.0f}pt")

    # G11: at most one badge in a row.
    def g11(self) -> None:
        for row in (n for n in self.page.nodes if n.role == "row"):
            badges = self.tree.in_row(row, "badge")
            self.checked["G11"] += 1
            if len(badges) > 1:
                self.fail("G11", row, len(badges), 1, ", ".join(f'"{b.label}"' for b in badges))

    # G12: two visible texts do not overlap.
    @staticmethod
    def glyph_box(text: Node) -> tuple[float, float, float, float]:
        """The frame of a text, widened vertically to the glyphs it draws (see the docstring, G12)."""
        top, bottom = text.y0, text.y1
        if text.font_px is not None and text.baseline_px is not None:
            first = text.first_baseline_px if text.first_baseline_px is not None else text.baseline_px
            wide = any(is_ideograph(c) for c in text.label)
            up = (IDEOGRAPH_ASCENT if wide else LATIN_ASCENT) * text.font_px
            if wide:
                down = IDEOGRAPH_DESCENT * text.font_px
            elif any(c in DESCENDERS for c in text.label):
                down = LATIN_DESCENT * text.font_px
            else:
                down = 0.0
            if text.lines > 1 and text.first_baseline_px is None:
                pass  # no first baseline for a wrapped text: the frame's top is the bound
            else:
                top = min(top, first - up)
            bottom = max(bottom, text.baseline_px + down)
        return text.x0, top, text.x1, bottom

    def g12(self) -> None:
        if self.page.platform not in G12_PLATFORMS:
            return
        width, height = self.page.size
        boxes: list[tuple[Node, tuple[float, float, float, float]]] = []
        for node in self.page.nodes:
            # An icon drawn with a symbol font (private use area) is not text; a text with no label is not compared.
            if node.role != "text" or not any(not c.isspace() and not 0xE000 <= ord(c) <= 0xF8FF for c in node.label):
                continue
            if node.frame[2] <= 0 or node.frame[3] <= 0:
                continue
            if node.x1 <= 0 or node.y1 <= 0 or node.x0 >= width or node.y0 >= height:
                continue
            box = self.glyph_box(node)
            if node.visible_frame is not None:
                vx, vy, vw, vh = node.visible_frame
                box = (max(box[0], vx), max(box[1], vy), min(box[2], vx + vw), min(box[3], vy + vh))
                if box[2] <= box[0] or box[3] <= box[1]:
                    continue
            boxes.append((node, box))
        for i, (a, ba) in enumerate(boxes):
            for b, bb in boxes[i + 1:]:
                self.checked["G12"] += 1
                across = min(ba[2], bb[2]) - max(ba[0], bb[0])
                down = min(ba[3], bb[3]) - max(ba[1], bb[1])
                if across > TEXT_OVERLAP_PX and down > TEXT_OVERLAP_PX:
                    self.fail("G12", a, down, TEXT_OVERLAP_PX,
                              f'overlaps {describe(b)}: {down:.1f}px high, {across:.1f}px wide')


def check_page_nodes(page: Page) -> tuple[list[Violation], Counter]:
    """G12 only, on a page built in memory (the self-test of the text overlap rule, which needs no picture)."""
    checker = Checker(page)
    checker.g12()
    return checker.violations, checker.checked


def check_page(page: Page) -> tuple[list[Violation], Counter]:
    checker = Checker(page)
    checker.run()
    return checker.violations, checker.checked


# ---------------------------------------------------------------- the directory

def check_directory(directory: Path) -> tuple[list[Violation], list[str], dict]:
    """Returns the violations, the problems with the files, and the report."""
    pictures = {p.stem: p for p in directory.glob("*.png")}
    layouts = {p.name[: -len(".layout.json")]: p for p in directory.glob("*.layout.json")}
    problems = []
    for stem in sorted(set(pictures) - set(layouts)):
        problems.append(f"{stem}.png has no {stem}.layout.json")
    for stem in sorted(set(layouts) - set(pictures)):
        problems.append(f"{stem}.layout.json has no {stem}.png")
    if not pictures and not layouts:
        problems.append(f"no screenshots in {directory}")
    violations: list[Violation] = []
    pages = []
    total_nodes = 0
    for stem in sorted(set(pictures) & set(layouts)):
        try:
            page = load_page(pictures[stem], layouts[stem])
        except LayoutError as error:
            problems.append(str(error))
            continue
        found, checked = check_page(page)
        violations.extend(found)
        rows = sum(1 for n in page.nodes if n.role == "row")
        sections = sum(1 for n in page.nodes if n.role == "section" and not n.chrome)
        chrome = sum(1 for n in page.nodes if n.role == "section" and n.chrome)
        total_nodes += len(page.nodes)
        pages.append({
            "page": stem, "platform": page.platform, "theme": page.theme, "scale": page.scale,
            "nodes": len(page.nodes), "rows": rows, "sections": sections, "chrome_sections": chrome,
            "checked": dict(sorted(checked.items())), "violations": len(found),
        })
        reason = f" [empty: {page.empty}]" if page.empty else ""
        print(f"{stem}{reason}: {len(page.nodes)} nodes, {rows} rows, {sections} sections ({chrome} chrome), "
              f"{sum(checked.values())} measurements, {len(found)} violations")
    print(f"{len(pages)} pages, {total_nodes} nodes in total")
    report = {
        "schema": 1, "tolerance_pt": TOLERANCE_PT, "total_nodes": total_nodes, "pages": pages, "problems": problems,
        "violations": [v.as_json() for v in violations],
        "summary": dict(sorted(Counter(v.rule for v in violations).items())),
    }
    return violations, problems, report


def run(directory: Path, out: Path) -> int:
    violations, problems, report = check_directory(directory)
    out.mkdir(parents=True, exist_ok=True)
    (out / "geometry-report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for problem in problems:
        print(f"::error title=layout files::{problem}")
    for violation in violations:
        print(violation.annotation())
    if violations or problems:
        print(f"{len(violations)} geometry violations, {len(problems)} problems with the files: {report['summary']}")
        return 1
    print(f"{len(report['pages'])} screenshots, no geometry violations")
    return 0


# ---------------------------------------------------------------- self-test

def fixture(directory: Path, name: str = "page", **options) -> None:
    """Draws a page with one section of three rows and writes its picture and layout (scale 2, 800 x 600 px).

    Every option breaks one thing: margin (px between the picture's edge and the section), radius (corner, px),
    heights (row heights), row_names (each row's name), platform, system (the section's `system` field, and no page-content around it), ink_dy (offset of the text from a centred position, per row), top_pad, bottom_pad (section padding below the last row), gap_x
    (start of each separator), double_sep (the first separator is drawn a second time 4 px below it), chart ("over" or "away": a chart node over the separators or away from them), separator_nodes (False: the separators are only in the pixels), font_right,
    lines (the key's line count, per row), base_right, first_baseline_right (the value's first line's baseline, written beside baselinePx), icon_dy (adds an icon to the first row, its centre this far from the text's centre), badges
    (in the first row), switch_px (adds a switch to the first row, this wide and high in px, centred on the text), style
    (the layout's `style`), section_name (the section's name), checkbox, form, chrome (the section is the sidebar), selected (the index of a row drawn
    highlighted), dump_dy (the layout is this many px lower than the picture), button_last (the last row is only a button) and button_x.
    """
    scale = 2.0
    width, height = 800, 600
    margin = options.get("margin", 48)
    radius = options.get("radius", 24)
    heights = options.get("heights", [88, 88, 88])
    ink_dy = options.get("ink_dy", [0, 0, 0])
    top_pad = options.get("top_pad", 0)
    bottom_pad = options.get("bottom_pad", 0)
    sep_x = options.get("sep_x", [80, 80])
    ink_x = options.get("ink_x", 80)
    text_h = 28
    page_bg, card, ink, line = (242, 242, 247), (255, 255, 255), (40, 40, 40), (200, 200, 200)

    image = Image.new("RGB", (width, height), page_bg)
    draw = ImageDraw.Draw(image)
    section_y = 100
    section_h = top_pad + sum(heights) + bottom_pad
    section = (margin, section_y, width - margin, section_y + section_h)
    if radius:
        draw.rounded_rectangle((section[0], section[1], section[2] - 1, section[3] - 1), radius=radius, fill=card)
    else:
        draw.rectangle((section[0], section[1], section[2] - 1, section[3] - 1), fill=card)

    nodes = [
        {"id": "pc", "parent": None, "role": "page-content", "name": "column", "label": "",
         "frame": [margin, 60, width - 2 * margin, 400]},
        {"id": "s", "parent": "pc", "role": "section", "name": "group", "label": "Group",
         "frame": [section[0], section[1], section[2] - section[0], section_h]},
    ]
    y = section_y + top_pad
    for index, h in enumerate(heights):
        rid = f"r{index}"
        if options.get("selected") == index:
            draw.rectangle((margin, y, width - margin - 1, y + h - 1), fill=(220, 220, 222))
        nodes.append({"id": rid, "parent": "s", "role": "row", "name": options.get("row_names", ["row"] * 3)[index],
                      "label": f"Row {index}",
                      "frame": [margin, y, width - 2 * margin, h]})
        top = y + (h - text_h) // 2 + ink_dy[index]
        if options.get("button_last") and index == len(heights) - 1:
            # A row that is only a button: no text, the button drawn and marked.
            bx = options.get("button_x", ink_x)
            draw.rectangle((bx, top, bx + 139, top + text_h - 1), fill=(200, 200, 205))
            nodes.append({"id": f"{rid}button", "parent": rid, "role": "button", "name": "action", "label": "",
                          "frame": [bx, top, 140, text_h]})
            y += h
            continue
        right_font = options.get("font_right", 28.0)
        right_base = options.get("base_right", 0)
        dashes = options.get("dashes") and index == 0
        for side, (x, w, font, base) in {
            "key": (ink_x, 180, 28.0, 0), "value": (540, 180, right_font, right_base),
        }.items():
            at = top + (options.get("value_dy", 0) if side == "value" else 0)
            if options.get("title_dash") and index == 0:
                continue
            if dashes:
                # A dash: a bar that stands well above the baseline and is a few pixels high.
                draw.rectangle((x, at + 10, x + 27, at + 13), fill=ink)
            else:
                draw.rectangle((x, at, x + w - 1, at + text_h - 1), fill=ink)
            nodes.append({"id": f"{rid}{side}", "parent": rid, "role": "text", "name": side,
                          "label": "\u2014" if dashes else side,
                          "frame": [x, at, w, text_h], "fontPx": font,
                          "baselinePx": at + text_h + base - (4 if dashes else 0)})
            if "first_baseline_right" in options:
                nodes[-1]["firstBaselinePx"] = at + text_h + (options["first_baseline_right"] if side == "value" else 0)
            if side == "key" and "lines" in options:
                nodes[-1]["lines"] = options["lines"][index]
        if index == 0 and options.get("title_dash"):
            # A title with a dash under it (a missing value on the second line): the block runs from the title's cap to the
            # dash's baseline, and is centred in the row.
            draw.rectangle((80, y + 16, 80 + 179, y + 35), fill=ink)
            draw.rectangle((80, y + 60, 80 + 27, y + 63), fill=ink)
            nodes.append({"id": f"{rid}title", "parent": rid, "role": "text", "name": "title", "label": "title",
                          "frame": [80, y + 16, 180, 20], "fontPx": 28.0, "baselinePx": y + 36, "lines": 1})
            nodes.append({"id": f"{rid}dash", "parent": rid, "role": "text", "name": "dash", "label": "\u2014",
                          "frame": [80, y + 46, 180, 28], "fontPx": 28.0, "baselinePx": y + 72, "lines": 1})
        if index == 0 and "icon_dy" in options:
            cy = top + text_h / 2 + options["icon_dy"]
            draw.rectangle((300, cy - 20, 339, cy + 19), fill=(0, 100, 220))
            nodes.append({"id": "icon", "parent": rid, "role": "icon", "name": "icon", "label": "",
                          "frame": [300, cy - 20, 40, 40]})
        if index == 0:
            for number in range(options.get("badges", 0)):
                nodes.append({"id": f"b{number}", "parent": rid, "role": "badge", "name": "badge",
                              "label": f"badge {number}", "frame": [400 + 60 * number, top, 50, text_h]})
            if "switch_px" in options:
                sw, sh = options["switch_px"]
                cy = top + text_h / 2
                draw.rectangle((300, cy - sh / 2, 300 + sw - 1, cy + sh / 2 - 1), fill=(0, 100, 220))
                nodes.append({"id": "sw", "parent": rid, "role": "switch", "name": "switch", "label": "",
                              "frame": [300, cy - sh / 2, sw, sh]})
            if options.get("checkbox"):
                nodes.append({"id": "cb", "parent": rid, "role": "checkbox", "name": "check", "label": "",
                              "frame": [80, top, 28, 28]})
        y += h
        if index < len(heights) - 1:
            boundary = y
            x0 = sep_x[index]
            draw.rectangle((x0, boundary - 1, width - margin - 32 - 1, boundary), fill=line)
            if options.get("double_sep") and index == 0:
                # The same divider drawn a second time 2 pt (4 px) below the first, as the row's own line and the list's can be.
                draw.rectangle((x0, boundary + 3, width - margin - 32 - 1, boundary + 4), fill=line)
                if options.get("separator_nodes", True):
                    nodes.append({"id": "sepdouble", "parent": "s", "role": "separator", "name": "line",
                                  "label": "", "frame": [x0, boundary + 3, width - margin - 32 - x0, 2]})
            if options.get("separator_nodes", True):
                nodes.append({"id": f"sep{index}", "parent": "s", "role": "separator", "name": "line",
                              "label": "", "frame": [x0, boundary - 1, width - margin - 32 - x0, 2]})
    if options.get("cut"):
        # A scrolling viewport that ends at `cut` (px): under it the window's own chrome, two full-width borders 4 px apart
        # (as a status strip draws them). The section and the row the cut passes through keep their frames and get a visibleFrame.
        cut = options["cut"]
        draw.rectangle((0, cut, width - 1, height - 1), fill=(230, 230, 232))
        draw.rectangle((0, cut, width - 1, cut), fill=(120, 120, 125))
        draw.rectangle((0, cut + 4, width - 1, cut + 4), fill=(120, 120, 125))
        for node in nodes:
            fx, fy, fw, fh = node["frame"]
            if node["role"] in ("section", "row") and fy < cut < fy + fh:
                node["visibleFrame"] = [fx, fy, fw, cut - fy]
    if options.get("chart"):
        # "over": a chart that holds every separator-like line (its gridlines); "away": a small chart that holds none.
        frame = ([section[0] + 8, section_y + 8, section[2] - section[0] - 16, section_h - 16] if options["chart"] == "over"
                 else [section[0] + 8, section_y + 8, 40, 20])
        nodes.append({"id": "chart", "parent": "s", "role": options.get("chart_role", "chart"), "name": "chart", "label": "", "frame": frame})
    for node in nodes:
        node["frame"][1] += options.get("dump_dy", 0)
        for field_name in ("baselinePx", "firstBaselinePx"):
            if field_name in node:
                node[field_name] += options.get("dump_dy", 0)
    if options.get("chrome"):
        # The navigation sidebar: a section that is window chrome, not page content.
        nodes.pop(0)
        nodes[0]["parent"] = None
        nodes[0]["chrome"] = True
    if options.get("system"):
        # A section the system lays out: the form itself, with no app-drawn page-content column around it.
        if not options.get("chrome"):
            nodes.pop(0)
            nodes[0]["parent"] = None
        nodes[0]["system"] = options["system"]
        if options.get("container_inset") is not None:
            # A sheet's content: it starts and ends this many px inside the picture.
            inset = options["container_inset"]
            nodes[0]["container"] = [inset, 0, width - inset - options.get("container_right_inset", inset), height]
        if options.get("container_kind"):
            nodes[0]["containerKind"] = options["container_kind"]
    if options.get("section_name"):
        next(node for node in nodes if node["id"] == "s")["name"] = options["section_name"]
    layout = {"schema": 1, "platform": options.get("platform", "linux"), "page": "fixture", "theme": "light", "language": "en",
              "scale": scale, "size": [width, height], "form": options.get("form", False), "nodes": nodes}
    if options.get("style"):
        layout["style"] = options["style"]
    if options.get("no_nodes"):
        layout["nodes"] = []
    if options.get("empty"):
        layout["empty"] = options["empty"]
    image.save(directory / f"{name}.png")
    (directory / f"{name}.layout.json").write_text(json.dumps(layout), encoding="utf-8")


def self_test() -> int:
    failures: list[str] = []

    def rules(**options) -> set[str]:
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            fixture(directory, **options)
            page = load_page(directory / "page.png", directory / "page.layout.json")
            found, _ = check_page(page)
            return {v.rule for v in found}

    def expect(label: str, got: set[str], want: set[str]) -> None:
        # A page that is right has no violation at all; a page that is wrong has at least the rule it breaks.
        if (want and not want <= got) or (not want and got):
            failures.append(f"{label}: expected {sorted(want) or 'no violation'}, got {sorted(got) or 'none'}")

    expect("a correct page", rules(), set())
    expect("a correct page, separators in the pixels only", rules(separator_nodes=False), set())
    # G1
    expect("G1 checkbox on a page", rules(checkbox=True), {"G1"})
    expect("G1 checkbox in a form", rules(checkbox=True, form=True), set())
    # G3: 16 px is 8 pt, the gutter on Linux is 12 pt
    expect("G3 section at 8 pt", rules(margin=16), {"G3"})
    expect("G3 section at 12 pt", rules(margin=24), set())
    # G3 on macOS: the system's grouped form insets 20 pt (40 px) on both sides, the app's own content 24 pt (48 px)
    expect("G3 macOS system form at 20 pt", rules(platform="macos", system="grouped-form", margin=40), set())
    expect("G3 macOS system form at 24 pt", rules(platform="macos", system="grouped-form", margin=48), {"G3"})
    expect("G3 macOS system form at 16 pt", rules(platform="macos", system="grouped-form", margin=32), {"G3"})
    # a system section inside a sheet's container is measured from the container
    expect("G3 system form in a sheet container at 20 pt", rules(platform="macos", system="grouped-form", margin=100, container_inset=60), set())
    expect("G3 system form in a sheet container at 24 pt", rules(platform="macos", system="grouped-form", margin=108, container_inset=60), {"G3"})
    # a form in a column of the main window: centred in the column (any inset), asymmetric fails; the Settings window and
    # a sheet keep exactly 20 pt
    expect("G3 detail column form centred at 10 pt", rules(platform="macos", system="grouped-form", margin=70, container_inset=60, container_kind="detail"), set())
    expect("G3 detail column form centred at 30 pt", rules(platform="macos", system="grouped-form", margin=90, container_inset=60, container_kind="detail"), set())
    expect("G3 inspector column form centred", rules(platform="macos", system="grouped-form", margin=70, container_inset=60, container_kind="inspector"), set())
    expect("G3 detail column form asymmetric", rules(platform="macos", system="grouped-form", margin=70, container_inset=60, container_right_inset=40, container_kind="detail"), {"G3"})
    expect("G3 inspector column form asymmetric", rules(platform="macos", system="grouped-form", margin=70, container_inset=60, container_right_inset=40, container_kind="inspector"), {"G3"})
    expect("G3 settings window form at 20 pt", rules(platform="macos", system="grouped-form", margin=100, container_inset=60, container_kind="settings"), set())
    expect("G3 settings window form at 10 pt", rules(platform="macos", system="grouped-form", margin=70, container_inset=60, container_kind="settings"), {"G3"})
    expect("G3 sheet form at 24 pt", rules(platform="macos", system="grouped-form", margin=108, container_inset=60, container_kind="sheet"), {"G3"})
    expect("G3 macOS main content at 24 pt", rules(platform="macos", margin=48), set())
    expect("G3 macOS main content at 20 pt", rules(platform="macos", margin=40), {"G3"})
    # G4
    expect("G4 square corners", rules(radius=0), {"G4"})
    expect("G4 full-width band", rules(margin=0), {"G3", "G4"})
    expect("chrome section is exempt from G3 and G4", rules(margin=0, radius=0, chrome=True), set())
    expect("a selected sidebar row is where its frame is", rules(margin=0, radius=0, chrome=True, selected=1), set())
    expect("a layout lower than the picture", rules(dump_dy=8), {"dump-calibration"})
    expect("a sidebar highlight lower than its frame", rules(margin=0, radius=0, chrome=True, selected=1, dump_dy=8),
           {"dump-calibration"})
    expect("chrome section still has G6", rules(ink_dy=[0, 0, 12], chrome=True), {"G6"})
    # G5, once from the separator nodes and once from the pixels
    expect("G5 separators start apart (nodes)", rules(sep_x=[80, 120]), {"G5"})
    expect("G5 separators start apart (pixels)", rules(sep_x=[80, 120], separator_nodes=False), {"G5"})
    # G5: a divider drawn twice (two lines 2 pt apart) fails, from the nodes and from the pixels; one line per boundary passes
    expect("G5 divider drawn twice (nodes)", rules(double_sep=True), {"G5"})
    expect("G5 divider drawn twice (pixels)", rules(double_sep=True, separator_nodes=False), {"G5"})
    expect("G5 separators 1 pt apart", rules(sep_x=[80, 82]), set())
    # G5: lines inside a chart are the chart's, not separators; a real uneven separator outside it still fails
    expect("G5 lines only inside a chart", rules(separator_nodes=False, sep_x=[80, 120], chart="over"), set())
    expect("G5 uneven separator outside the chart", rules(separator_nodes=False, sep_x=[80, 120], chart="away"), {"G5"})
    # A table inside the card is skipped the same way: its header and row rules are inset by its own cell padding
    expect("G5 lines only inside a table", rules(separator_nodes=False, sep_x=[80, 120], chart="over", chart_role="table"), set())
    expect("G5 uneven separator outside the table", rules(separator_nodes=False, sep_x=[80, 120], chart="away", chart_role="table"), {"G5"})
    # A viewport cut through the last row (at y=320 of the section 100 to 364): the chrome under it is not the section's.
    # Its borders 4 px apart, the half-drawn row and the rows that are not drawn are not violations; what is visible is checked as before.
    expect("a section cut by the viewport", rules(cut=320), set())
    expect("a section cut by the viewport, separators in the pixels only", rules(cut=320, separator_nodes=False), set())
    expect("G5 a divider drawn twice above the cut still fails", rules(cut=320, double_sep=True), {"G5"})
    expect("G5 a divider drawn twice above the cut still fails (pixels)", rules(cut=320, double_sep=True, separator_nodes=False), {"G5"})
    expect("G6 a visible row off centre still fails above the cut", rules(cut=320, ink_dy=[12, 0, 0]), {"G6"})
    expect("G7 top padding still fails above the cut", rules(cut=320, top_pad=20), {"G7"})
    # G6
    expect("G6 text low in the row", rules(ink_dy=[0, 0, 12]), {"G6"})
    expect("G6 text 1 pt off centre", rules(ink_dy=[0, 0, 1]), set())
    expect("G6 rows of one kind differ", rules(heights=[88, 88, 100]), {"G6"})
    expect("G6 rows of one kind differ, with the same lines", rules(heights=[88, 120, 88], lines=[2, 2, 2]), {"G6"})
    expect("G6 a row with another line count is another kind", rules(heights=[88, 120, 88], lines=[1, 2, 1]), set())
    expect("G6 rows named for another control are another kind",
           rules(platform="macos", heights=[88, 120, 88], row_names=["form-row-switch-1", "form-row-popup-1", "form-row-switch-1"]), set())
    expect("G6 other row names are not kinds",
           rules(heights=[88, 120, 88], row_names=["row-a", "row-b", "row-c"]), {"G6"})
    expect("G6 rows of one name still differ",
           rules(platform="macos", heights=[88, 120, 88], row_names=["form-row-popup-1"] * 3), {"G6"})
    # G7
    expect("G7 section padded at the top", rules(top_pad=20), {"G7"})
    expect("G7 mixed row heights, section flush", rules(heights=[88, 120, 88], lines=[1, 2, 1]), set())
    expect("G7 mixed row heights, padded at the bottom", rules(heights=[88, 120, 88], lines=[1, 2, 1], bottom_pad=20), {"G7"})
    expect("G7 mixed row heights, padded at the top", rules(heights=[88, 120, 88], lines=[1, 2, 1], top_pad=20), {"G7"})
    expect("G7 content pushed right", rules(ink_x=140), {"G7"})
    # G7: a last row that is only a button is where the section ends
    expect("G7 button-only last row, flush", rules(button_last=True), set())
    expect("G7 button-only last row, padded at the bottom", rules(button_last=True, bottom_pad=20), {"G7"})
    expect("G7 button-only last row, pushed outwards", rules(button_last=True, button_x=56), {"G7"})
    # G8
    expect("G8 value in another size", rules(font_right=36.0), {"G8"})
    expect("G8 value on another baseline", rules(base_right=8), {"G8"})
    expect("G8 a title with a sentence under it is not a pair", rules(font_right=20.0, value_dy=40) - {"G6", "G7"}, set())
    expect("G8 compares the first lines when they are given", rules(first_baseline_right=8), {"G8"})
    expect("G8 a wrapped value on the key's first line", rules(base_right=1, first_baseline_right=0), set())
    # G9
    expect("G9 icon centred", rules(icon_dy=0), set())
    expect("G9 icon low", rules(icon_dy=10), {"G9"})
    # A placeholder (a dash) is measured as a capital on its baseline, not by its ink
    expect("a dash-only row, centred", rules(dashes=True), set())
    expect("a dash-only row, icon centred", rules(dashes=True, icon_dy=0), set())
    expect("a dash-only row, low", rules(dashes=True, ink_dy=[12, 0, 0]), {"G6"})
    expect("a dash-only row, icon low", rules(dashes=True, icon_dy=10), {"G9"})
    expect("a two-line title with a dash under it", rules(title_dash=True), set())
    # L1-L3: the macOS-like style's sizes, only for a layout that declares the style
    expect("L1 switch 38 x 22", rules(style="macos-like", switch_px=(76, 44)), set())
    expect("L1 switch too narrow", rules(style="macos-like", switch_px=(60, 44)), {"L1"})
    expect("L1 switch too low", rules(style="macos-like", switch_px=(76, 56)), {"L1"})
    expect("L1 is only for the macOS-like style", rules(switch_px=(60, 44)), set())
    expect("L2 sidebar row too high", rules(style="macos-like", margin=0, radius=0, chrome=True), {"L2"})
    expect("L2 is only for the macOS-like style", rules(margin=0, radius=0, chrome=True), set())
    expect("L3 table row too high", rules(style="macos-like", section_name="nodes"), {"L3"})
    expect("L3 is only for the node table", rules(style="macos-like"), set())
    # G11
    expect("G11 one badge", rules(badges=1), set())
    expect("G11 two badges", rules(badges=2), {"G11"})
    # G12: two texts stacked as a title over a sentence (30 px and 22 px: 15 and 11 pt at scale 2)
    def stack(gap: float, title: str = "Overview", sub: str = "Connected", cut: bool = True) -> set[str]:
        # The title's frame is cut at its capitals and its baseline, as a Tight text is; the second text starts `gap` px under the baseline.
        base = 200.0
        top = base - 0.7 * 30 if cut else base - 36
        nodes = [Node("t", None, "text", "title", title, (80, top, 120, base - top), 30.0, base, None, 1),
                 Node("s", None, "text", "sub", sub, (80, base + gap, 120, 15.0), 22.0, base + gap + 15, None, 1)]
        page = Page(name="stack", platform="windows", page="p", theme="light", scale=2.0, size=(800, 600), form=False,
                    nodes=nodes, image=None, empty="")  # type: ignore
        found, _ = check_page_nodes(page)
        return {v.rule for v in found}

    expect("G12 subtitle drawn into the title's descenders", stack(2, "Proxy", "Manual"), {"G12"})
    expect("G12 subtitle drawn into ideographs under a cut frame", stack(2, "\u6982\u89c8", "\u5df2\u8fde\u63a5"), {"G12"})
    expect("G12 subtitle below the descenders", stack(10, "Proxy", "Manual"), set())
    expect("G12 ideographs stacked with room", stack(12, "\u6982\u89c8", "\u5df2\u8fde\u63a5"), set())
    expect("G12 frames that intersect", stack(-12, "Overview", "Connected"), {"G12"})

    # A text that a viewport cuts: compared by the part that is drawn (`visibleFrame`), the frame and glyphs stay real.
    def clipped(visible_bottom: float) -> set[str]:
        nodes = [Node("t", None, "text", "title", "Result", (80, 190, 120, 20), 22.0, 206.0, None, 1,
                      visible_frame=(80, 190, 120, visible_bottom - 190)),
                 Node("s", None, "text", "status", "Ready", (80, 204, 120, 16), 22.0, 218.0, None, 1)]
        page = Page(name="clipped", platform="linux", page="p", theme="light", scale=1.0, size=(800, 600), form=False,
                    nodes=nodes, image=None, empty="")  # type: ignore
        found, _ = check_page_nodes(page)
        return {v.rule for v in found}

    # The status text's glyphs start at 218 - 0.72 * 22 = 202.2; the title's real glyph box overlaps it down to 206.
    expect("G12 text cut by the viewport above the status bar", clipped(200.0), set())
    expect("G12 text cut by the viewport still 3 px into the status bar", clipped(205.2), {"G12"})

    # An entry row with a value: the small title above, the typed text under it. The dump writes the typed text as
    # the layout it draws (a frame the height of the whole entry would be drawn over the title), and writes one of the
    # two title labels of the row, the one that is drawn (both at one place would be two texts on each other).
    def entry(typed_frame, hidden_title: bool = False) -> set[str]:
        nodes = [Node("a", None, "text", "title", "Suffix", (326, 322, 45, 17), 11.1, 334.9, None, 1),
                 Node("b", None, "text", "value", "mesh.internal", typed_frame, 13.3, None, None, 1)]
        if hidden_title:
            nodes.append(Node("c", None, "text", "title", "Suffix", (326, 322, 46, 17), 13.3, 337.5, None, 1))
        page = Page(name="entry", platform="linux", page="p", theme="light", scale=1.0, size=(800, 600), form=False,
                    nodes=nodes, image=None, empty="")  # type: ignore
        found, _ = check_page_nodes(page)
        return {v.rule for v in found}

    expect("G12 typed text drawn under its title", entry((326, 340, 90, 18)), set())
    expect("G12 typed text given the frame of the whole entry", entry((326, 315, 388, 50)), {"G12"})
    expect("G12 both titles of an entry row dumped", entry((326, 340, 90, 18), hidden_title=True), {"G12"})

    # A page without nodes passes nothing: it needs a declared reason, and a reason is only for a page without nodes.
    def load_error(**options) -> str:
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            fixture(directory, **options)
            try:
                load_page(directory / "page.png", directory / "page.layout.json")
            except LayoutError as error:
                return str(error)
            return ""

    if "has no marked nodes" not in load_error(no_nodes=True):
        failures.append("a page without nodes and without an `empty` reason must be a problem")
    if load_error(no_nodes=True, empty="a panel covers the page"):
        failures.append("a page without nodes but with an `empty` reason must load")
    if "`empty`" not in load_error(empty="hides the page"):
        failures.append("an `empty` reason on a page that has nodes must be a problem")

    # The directory: pairs are required, the report is written, the exit code follows.
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        shots, out = root / "shots", root / "out"
        shots.mkdir()
        fixture(shots, "good")
        if run(shots, out) != 0 or not (out / "geometry-report.json").is_file():
            failures.append("a directory of correct pages must pass and write geometry-report.json")
        fixture(shots, "bad", radius=0)
        if run(shots, out) == 0:
            failures.append("a directory with a violation must fail")
        report = json.loads((out / "geometry-report.json").read_text(encoding="utf-8"))
        if report["summary"].get("G4") != 1:
            failures.append(f"the report's summary is {report['summary']}, expected one G4")
        (shots / "bad.layout.json").unlink()
        if run(shots, out) == 0:
            failures.append("a picture without a layout file must fail")
        (shots / "bad.png").unlink()
        (shots / "lonely.layout.json").write_text("{}", encoding="utf-8")
        if run(shots, out) == 0:
            failures.append("a layout file without a picture must fail")
        (shots / "lonely.layout.json").unlink()
        if run(shots, out) != 0:
            failures.append("the directory must pass again once the stray files are gone")
        empty = root / "empty"
        empty.mkdir()
        if run(empty, out) == 0:
            failures.append("a directory without screenshots must fail")

    for failure in failures:
        print(f"::error title=ui_geometry self-test::{failure}")
    if failures:
        return 1
    print("ui_geometry self-test passed")
    return 0


def main() -> int:
    # The report names rows in the app's language (Chinese on a Windows runner whose console is cp1252).
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Check screenshots against the alignment rules G1-G12.")
    parser.add_argument("directory", nargs="?", type=Path, help="holds <name>.png and <name>.layout.json pairs")
    parser.add_argument("--out", type=Path, help="where geometry-report.json goes (default: the directory)")
    parser.add_argument("--self-test", action="store_true", help="check the checker on synthetic pictures")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if args.directory is None:
        parser.error("a directory is required")
    return run(args.directory, args.out or args.directory)


if __name__ == "__main__":
    sys.exit(main())

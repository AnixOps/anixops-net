"""Moved out of ui_geometry.py unchanged, see the module docstring there."""

from __future__ import annotations

import json
import math
import sys
from collections import defaultdict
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
# The selected sidebar row's highlight has rounded corners of up to this radius; a column closer than this to the row's
# sides is shorter than the row, so calibration does not read the row's edges there.
CORNER_PT = 8.0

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

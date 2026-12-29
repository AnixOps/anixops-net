#!/usr/bin/env python3
"""Static text / background contrast gate for every native client (docs/ui-ux.md, 颜色对比度).

    python3 -I .github/scripts/ui_contrast.py --self-test   # the check's own tests (CI runs these first)
    python3 -I .github/scripts/ui_contrast.py               # the real check

The runtime audits (XCUITest performAccessibilityAudit, axe) measure pixels, and pixels under vibrancy, selection and
translucent materials are unreliable. This gate reads the colour tokens instead and computes the WCAG 2.x contrast
ratio of every declared foreground / background pair, in the light and the dark appearance, from the generated token
file of each platform:

    iOS, iPadOS, macOS, widget   apps/ios/Sources/NetworkCoreAppHost/BrandTokens.swift (+ the AccentColor colour sets)
    Android                      apps/android-native/.../ui/theme/BrandTokens.kt
    Windows                      apps/windows-native/src/AnixOps.Net.App/Theme/BrandTokens.xaml
    Linux                        apps/linux-native/data/brand-light.css, brand-dark.css

Every platform is checked on its own values, so a platform whose generated file drifted fails by itself.

Thresholds (WCAG 2.2 SC 1.4.3 and 1.4.11):
    text      4.5:1   text in a colour that carries meaning, at any size
    inactive  3.0:1   label-3 (`text3`): disabled, placeholder and missing-value text (SC 1.4.3 exempts inactive
                      components; the floor is still 3:1) and the dots, strokes and glyphs drawn in it
    graphic   3.0:1   non-text indicators (chart colours, strokes, glyphs on a tile)

Completeness. Every token the generated files define must be classified in ROLES / BRAND_ROLES below. A token whose
role is text, inactive or graphic must be the foreground of at least one pair in PALETTE_PAIRS / BRAND_PAIRS, and a
background or fill token must be used by at least one pair, so a new token cannot be added without being checked. A
token the table does not know, or a table entry the files do not define, fails. Tokens that are never text and never
carry a state (borders, shadow, the camera backdrop) are `decorative`; that decision is in this file, in review.

System colours. A platform colour the app draws text in without a token (WinUI `TextFillColor*Brush`, the libadwaita
`dim-label` class) is an input only with its documented value hard-coded in SYSTEM below, and a use of one the table
does not declare fails. On the Mac, Apple system label colours (`.secondary`, `.tertiary`) are accepted by decision
(docs/ui-ux.md); their 4.5:1 under Increase Contrast is checked by SystemColourContrastTests in the UI test targets,
with the values the OS resolves. iOS secondary text is the token `text2` (ui_lint.py U24).

Also read, beyond the token files: the Material colour-scheme mapping of the Android theme (every slot resolved to a
token and every on-slot checked on its surfaces), the dark slate gradients that carry text (every one of 11 samples,
interpolated both in gamma-encoded sRGB and in linear light), and the sources, to see where label-3 (`text3`) is drawn as
readable text. Apple system label colours (`.secondary`, `.tertiary`) are outside the text3 scan; see docs/ui-ux.md.

Standard library only.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

SWIFT = "apps/ios/Sources/NetworkCoreAppHost/BrandTokens.swift"
KOTLIN = "apps/android-native/app/src/main/java/io/anixops/net/ui/theme/BrandTokens.kt"
XAML = "apps/windows-native/src/AnixOps.Net.App/Theme/BrandTokens.xaml"
GTK = {"light": "apps/linux-native/data/brand-light.css", "dark": "apps/linux-native/data/brand-dark.css"}
THEMES = ("light", "dark")

TEXT_MIN = 4.5
GRAPHIC_MIN = 3.0
ROLE_MIN = {"text": TEXT_MIN, "inactive": GRAPHIC_MIN, "graphic": GRAPHIC_MIN}

# ---------------------------------------------------------------------------------------------------------------
# Token classification. role: text | inactive | graphic (foregrounds, must be in a pair as the foreground),
# background | fill (must be in a pair as a background), decorative (never text, never a state: no pair needed).
# ---------------------------------------------------------------------------------------------------------------

ROLES = {
    "bg": "background", "surface": "background", "raised": "fill", "soft": "fill",
    "successSoft": "fill", "warningSoft": "fill", "dangerSoft": "fill",
    "primaryFill": "background", "dangerFill": "background",
    "text": "text", "text2": "text", "text3": "inactive", "onPrimary": "text",
    "primary": "text", "info": "text", "success": "text", "warning": "text", "amberText": "text", "danger": "text",
    "chart1": "graphic", "chart2": "graphic", "chart3": "graphic", "chart4": "graphic",
    "border": "decorative", "borderStrong": "decorative", "shadow": "decorative",
    # The hero card is the brand slate pair; its text is checked as Brand.* on slate / slate2 (BRAND_PAIRS), and
    # hero_matches_slate() fails if the hero colours ever leave the slate pair.
    "heroStart": "decorative", "heroEnd": "decorative",
}

BRAND_ROLES = {
    "slate": "background", "slate2": "background",
    "sky": "text", "amber": "text", "line": "text", "lineMuted": "text", "onSlateAccent": "text",
    "lineFaint": "graphic", "indigo": "graphic", "purple": "graphic", "onTile": "graphic",
    "lineFill": "fill", "lineFill2": "fill", "mediaScrim": "fill",
    "tileIndigo": "background", "tileSky": "background", "tilePurple": "background", "tilePink": "background",
    "tileOrange": "background", "tileGreen": "background", "tileGray": "background", "tileTeal": "background",
    "tileRed": "background",
    "lineRule": "decorative", "lineRuleStrong": "decorative", "lineEdge": "decorative",
    "media": "decorative", "qrPaper": "decorative",
}

# Foreground, backgrounds, minimum ratio. `fill@base` is the translucent fill composited over the base; `c:RRGGBB` is
# a literal worst case. Backgrounds are the ones the token's role allows (design: AnixOps Design guidelines/color.md).
_ON_ALL = ["bg", "surface", "raised@bg", "raised@surface", "soft@bg", "soft@surface"]
PALETTE_PAIRS = [
    ("text", _ON_ALL, TEXT_MIN),
    ("text2", _ON_ALL, TEXT_MIN),
    ("text3", ["bg", "surface", "raised@bg", "raised@surface"], GRAPHIC_MIN),
    ("primary", _ON_ALL, TEXT_MIN),
    ("info", _ON_ALL, TEXT_MIN),
    ("success", ["bg", "surface", "successSoft@bg", "successSoft@surface"], TEXT_MIN),
    ("warning", ["bg", "surface", "warningSoft@bg", "warningSoft@surface"], TEXT_MIN),
    ("amberText", ["bg", "surface", "warningSoft@bg", "warningSoft@surface"], TEXT_MIN),
    ("danger", ["bg", "surface", "dangerSoft@bg", "dangerSoft@surface"], TEXT_MIN),
    ("onPrimary", ["primaryFill", "dangerFill"], TEXT_MIN),
    ("chart1", ["bg", "surface"], GRAPHIC_MIN),
    ("chart2", ["bg", "surface"], GRAPHIC_MIN),
    ("chart3", ["bg", "surface"], GRAPHIC_MIN),
    ("chart4", ["bg", "surface"], GRAPHIC_MIN),
]

_TILES = ["tileIndigo", "tileSky", "tilePurple", "tilePink", "tileOrange", "tileGreen", "tileGray", "tileTeal", "tileRed"]
BRAND_PAIRS = [
    ("line", ["slate", "slate2", "lineFill@slate", "lineFill2@slate", "mediaScrim@c:FFFFFF"], TEXT_MIN),
    ("lineMuted", ["slate", "slate2", "lineFill@slate", "lineFill2@slate"], TEXT_MIN),
    ("onSlateAccent", ["slate", "slate2", "lineFill@slate"], TEXT_MIN),
    ("sky", ["slate", "slate2"], TEXT_MIN),
    ("amber", ["slate", "slate2"], TEXT_MIN),
    ("lineFaint", ["slate", "slate2"], GRAPHIC_MIN),
    ("indigo", ["slate", "slate2"], GRAPHIC_MIN),
    ("purple", ["slate", "slate2"], GRAPHIC_MIN),
    ("onTile", _TILES, GRAPHIC_MIN),
]

# ---------------------------------------------------------------------------------------------------------------
# System colours: the app draws text or a glyph in them and no token exists. Values are the documented ones, per
# appearance, as (r, g, b, alpha). A use of a name that is not declared here fails.
# ---------------------------------------------------------------------------------------------------------------

# WinUI 3 (Microsoft.UI.Xaml Common_themeresources_any.xaml): Light / Default dictionaries.
#   TextFillColorPrimary   Light #E4000000  Default #FFFFFFFF
#   TextFillColorSecondary Light #9E000000  Default #C5FFFFFF
#   TextFillColorTertiary  Light #72000000  Default #87FFFFFF
#   SystemFillColorCritical  Light #C42B1C  Default #FF99A4
#   SystemFillColorSuccess   Light #0F7B0F  Default #6CCB5F
#   SystemFillColorCaution   Light #9D5D00  Default #FCE100
# SystemFillColorAttention is not declared (nothing uses it); a use fails until its value is taken from the file above.
# Any other TextFillColor* or System* brush the XAML or C# uses fails until it is declared here.
# Backgrounds: the app's own BrandBg / BrandSurface (the XAML palette of the same theme).
WINUI_TEXT = {
    "SystemFillColorCriticalBrush": {"light": (0xC4, 0x2B, 0x1C, 1.0), "dark": (0xFF, 0x99, 0xA4, 1.0)},
    "SystemFillColorSuccessBrush": {"light": (0x0F, 0x7B, 0x0F, 1.0), "dark": (0x6C, 0xCB, 0x5F, 1.0)},
    "SystemFillColorCautionBrush": {"light": (0x9D, 0x5D, 0x00, 1.0), "dark": (0xFC, 0xE1, 0x00, 1.0)},
    "TextFillColorPrimaryBrush": {"light": (0, 0, 0, 0xE4 / 255), "dark": (255, 255, 255, 1.0)},
    "TextFillColorSecondaryBrush": {"light": (0, 0, 0, 0x9E / 255), "dark": (255, 255, 255, 0xC5 / 255)},
    "TextFillColorTertiaryBrush": {"light": (0, 0, 0, 0x72 / 255), "dark": (255, 255, 255, 0x87 / 255)},
}

# libadwaita 1.x stylesheet: `.dim-label { opacity: 0.55 }` over the window foreground, which is
# rgba(0, 0, 0, 0.8) in light and #ffffff in dark (--window-fg-color); the window is #fafafa / #242424
# (--window-bg-color) and a card is #ffffff / rgba(255, 255, 255, 0.08) (--card-bg-color).
ADWAITA = {
    "light": {"windowBg": (250, 250, 250, 1.0), "cardBg": (255, 255, 255, 1.0)},
    "dark": {"windowBg": (36, 36, 36, 1.0), "cardBg": (255, 255, 255, 0.08)},
}
ADWAITA_TEXT = {
    "dim-label": {"light": (0, 0, 0, 0.8 * 0.55), "dark": (255, 255, 255, 0.55)},
}

# The Android theme: Material's colour-scheme slots, each set to a palette token in Theme.kt. A slot is a background
# (checked as a surface), a foreground (an `on` slot, text at 4.5:1 on the surfaces it is drawn on) or decorative.
THEME_KT = "apps/android-native/app/src/main/java/io/anixops/net/ui/theme/Theme.kt"
_SURFACES = ["surface", "surfaceVariant", "surfaceContainerLowest", "surfaceContainerLow", "surfaceContainer",
             "surfaceContainerHigh", "surfaceContainerHighest"]
SCHEME_BACKGROUNDS = {"primary", "secondary", "primaryContainer", "secondaryContainer", "background", "error",
                      "errorContainer", *_SURFACES}
SCHEME_DECORATIVE = {"outline", "outlineVariant"}
SCHEME_PAIRS = (
    [("onPrimary", "primary"), ("onPrimaryContainer", "primaryContainer"), ("onSecondary", "secondary"),
     ("onSecondaryContainer", "secondaryContainer"), ("onBackground", "background"), ("onError", "error"),
     ("onErrorContainer", "errorContainer")]
    + [(fg, bg) for fg in ("onSurface", "onSurfaceVariant") for bg in _SURFACES]
)

# Dark gradients that carry text. Each stop is a slate token; every foreground is checked on 11 samples of the
# gradient, interpolated in gamma-encoded sRGB (SwiftUI, Skia) and in linear light, at the text threshold. A gradient
# in the sources that starts or ends on a slate colour must be declared here (heroStart / heroEnd are the slate pair).
# Each entry: start, end, foregrounds, max_t. max_t is how far along the gradient the card can be seen: 1.0 is the whole
# gradient; the widget's slate to indigo gradient ends at UnitPoint(1.25, 1.25), so its bottom-trailing corner is at
# t = 0.8 and the pure indigo end is never drawn. No token reaches 4.5:1 on pure indigo (white is 4.47:1), and only
# `line` reaches it on the visible part (lineMuted holds to about t = 0.35), so `line` is the only text colour there.
GRADIENTS = [
    ("slate", "slate2", ["line", "lineMuted", "onSlateAccent", "sky", "amber"], 1.0),
    ("slate", "indigo", ["line"], 0.8),
]
GRADIENT_STOPS = 11
SLATE_STOPS = {"slate": "slate", "slate2": "slate2", "heroStart": "slate", "heroEnd": "slate2"}

# label-3 drawn as text: allowed only for inactive text (the condition names a disabled, excluded or missing state)
# and a missing-value placeholder; readable text uses label-2.
INACTIVE_CONDITION = re.compile(r"\b(?:enabled|isEnabled)\b|\.excludes\(|==\s*nil\b")
PLACEHOLDER_TEXT = re.compile(r'^\s*(?:\w+\s*=\s*)?Text\((?:verbatim:\s*)?"(?:—|)"\)')
PLACEHOLDER_STYLES = {"MeshMissing"}  # Windows style keys; Linux uses the `.mesh-missing` class

# The system backgrounds the Apple label-colour tests resolve (SystemColourContrastTests). A source file under
# apps/ios/Sources that names one of these must find it in the test of its platform, so a background the app starts
# using cannot escape the Increase Contrast check, and one that is not in the list is not silently assumed fine.
MAC_COLOUR_TEST = "apps/ios/UITests/NetworkCoreMac/SystemColourContrastTests.swift"
IOS_COLOUR_TEST = "apps/ios/UITests/NetworkCoreApp/SystemColourContrastTests.swift"
SYSTEM_BACKGROUND_NAMES = {
    MAC_COLOUR_TEST: ["windowBackgroundColor", "controlBackgroundColor", "underPageBackgroundColor",
                      "textBackgroundColor", "alternatingContentBackgroundColors"],
    IOS_COLOUR_TEST: ["systemBackground", "secondarySystemBackground", "tertiarySystemBackground",
                      "systemGroupedBackground", "secondarySystemGroupedBackground",
                      "tertiarySystemGroupedBackground"],
}

WINDOWS_SRC = "apps/windows-native/src"
LINUX_SRC = "apps/linux-native/src"
LINUX_DATA = "apps/linux-native/data/"
APPLE_SRC = "apps/ios/Sources/"
ANDROID_SRC = "apps/android-native/app/src/main/"
GRAPHIC_ATTRIBUTES = ("Fill", "Stroke")

# ---------------------------------------------------------------------------------------------------------------
# Colour maths (WCAG 2.x, sRGB relative luminance).
# ---------------------------------------------------------------------------------------------------------------

Color = tuple  # (r, g, b, alpha), channels 0..255, alpha 0..1


def luminance(rgb) -> float:
    def channel(v: float) -> float:
        v /= 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])


def ratio(a, b) -> float:
    la, lb = luminance(a), luminance(b)
    if la < lb:
        la, lb = lb, la
    return (la + 0.05) / (lb + 0.05)


def composite(fg: Color, base_rgb) -> tuple:
    alpha = fg[3]
    return tuple(fg[i] * alpha + base_rgb[i] * (1 - alpha) for i in range(3))


def lookup(name: str, ns: dict) -> Color:
    if name.startswith("c:"):
        return (int(name[2:4], 16), int(name[4:6], 16), int(name[6:8], 16), 1.0)
    return ns[name]


def resolve_background(spec: str, ns: dict) -> tuple:
    """The opaque colour a background spec stands for: `name`, or `fill@base` (a fill drawn over a base)."""
    if "@" in spec:
        fill, base = spec.split("@", 1)
        return composite(lookup(fill, ns), resolve_background(base, ns))
    colour = lookup(spec, ns)
    if colour[3] < 1:
        raise ValueError(f"{spec} is translucent; write it as a fill over a base (fill@base)")
    return colour[:3]


# ---------------------------------------------------------------------------------------------------------------
# Token file readers. Each returns (palette {theme: {key: Color}}, brand {key: Color}).
# ---------------------------------------------------------------------------------------------------------------

def _hex(value: str) -> tuple:
    return tuple(int(value[i:i + 2], 16) for i in (0, 2, 4))


def parse_swift(text: str) -> tuple[dict, dict]:
    palette = {}
    entry = re.compile(r"(\w+):\s*Color\(hex:\s*0x([0-9A-Fa-f]{6})(?:,\s*opacity:\s*([0-9.]+))?\)")
    for theme in THEMES:
        block = re.search(rf"static let {theme} = BrandPalette\((.*?)\n\s*\)", text, re.S)
        if not block:
            raise ValueError(f"BrandTokens.swift has no `static let {theme} = BrandPalette(` block")
        palette[theme] = {m[1]: (*_hex(m[2]), float(m[3]) if m[3] else 1.0) for m in entry.finditer(block.group(1))}
    brand_block = re.search(r"enum Brand \{(.*?)\n\}", text, re.S)
    if not brand_block:
        raise ValueError("BrandTokens.swift has no `enum Brand {` block")
    brand_entry = re.compile(r"static let (\w+) = Color\(hex:\s*0x([0-9A-Fa-f]{6})(?:,\s*opacity:\s*([0-9.]+))?\)")
    brand = {m[1]: (*_hex(m[2]), float(m[3]) if m[3] else 1.0) for m in brand_entry.finditer(brand_block.group(1))}
    return palette, brand


def _argb(value: str) -> tuple:
    return (*_hex(value[2:]), int(value[:2], 16) / 255)


def parse_kotlin(text: str) -> tuple[dict, dict]:
    palette = {}
    entry = re.compile(r"(\w+)\s*=\s*Color\(0x([0-9A-Fa-f]{8})\)")
    for name, theme in (("Light", "light"), ("Dark", "dark")):
        block = re.search(rf"val {name} = BrandPalette\((.*?)\n\s*\)", text, re.S)
        if not block:
            raise ValueError(f"BrandTokens.kt has no `val {name} = BrandPalette(` block")
        palette[theme] = {m[1]: _argb(m[2]) for m in entry.finditer(block.group(1))}
    brand_block = re.search(r"object Brand \{(.*?)\n\}", text, re.S)
    if not brand_block:
        raise ValueError("BrandTokens.kt has no `object Brand {` block")
    brand = {m[1]: _argb(m[2]) for m in entry.finditer(brand_block.group(1))}
    return palette, brand


def _lower_first(name: str) -> str:
    return name[0].lower() + name[1:]


def parse_xaml(text: str) -> tuple[dict, dict]:
    try:
        i_light, i_dark = text.index('x:Key="Light"'), text.index('x:Key="Default"')
        i_end = text.index("</ResourceDictionary.ThemeDictionaries>")
    except ValueError:
        raise ValueError("BrandTokens.xaml has no Light / Default theme dictionaries") from None
    entry = re.compile(r'<Color x:Key="Brand(\w+?)Color">#([0-9A-Fa-f]{8})</Color>')
    palette = {
        "light": {_lower_first(m[1]): _argb(m[2]) for m in entry.finditer(text[i_light:i_dark])},
        "dark": {_lower_first(m[1]): _argb(m[2]) for m in entry.finditer(text[i_dark:i_end])},
    }
    mark = re.compile(r'<Color x:Key="BrandMark(\w+?)Color">#([0-9A-Fa-f]{8})</Color>')
    brand = {_lower_first(m[1]): _argb(m[2]) for m in mark.finditer(text[i_end:])}
    return palette, brand


def _camel(snake: str) -> str:
    out = ""
    for index, part in enumerate(snake.split("_")):
        out += part if index == 0 else (part if part.isdigit() else part.capitalize())
    return out


def parse_gtk(text: str) -> dict:
    colours = {}
    for m in re.finditer(r"@define-color brand_(\w+)\s+(#[0-9A-Fa-f]{6}|rgba\([^)]*\))\s*;", text):
        value = m[2]
        if value.startswith("#"):
            colours[_camel(m[1])] = (*_hex(value[1:]), 1.0)
        else:
            r, g, b, a = (float(p) for p in value[5:-1].split(","))
            colours[_camel(m[1])] = (r, g, b, a)
    return colours


def parse_accent_colorset(text: str) -> dict:
    """{'light': (r, g, b, 1), 'dark': ...} of an AccentColor colour set."""
    got = {}
    for entry in json.loads(text)["colors"]:
        dark = any(a.get("value") == "dark" for a in entry.get("appearances", []))
        c = entry["color"]["components"]
        got["dark" if dark else "light"] = (*(int(c[k], 16) for k in ("red", "green", "blue")), 1.0)
    return got


# ---------------------------------------------------------------------------------------------------------------
# Checks.
# ---------------------------------------------------------------------------------------------------------------

def check_completeness(roles: dict, pairs: list, label: str) -> list[str]:
    """Every token classified, every foreground token in a pair (at a threshold its role allows), every background
    token used by a pair."""
    errors = []
    foregrounds, backgrounds = {}, set()
    for fg, bgs, minimum in pairs:
        foregrounds[fg] = min(minimum, foregrounds.get(fg, minimum))
        for spec in bgs:
            for part in spec.split("@"):
                if not part.startswith("c:"):
                    backgrounds.add(part)
    for name in sorted(set(foregrounds) | backgrounds):
        if name not in roles:
            errors.append(f"{label}: the pair table names {name}, which ROLES does not classify")
    for name, role in sorted(roles.items()):
        if role in ROLE_MIN:
            if name not in foregrounds:
                errors.append(f"{label}: {role} token {name} is the foreground of no pair; add it to the pair table")
            elif foregrounds[name] < ROLE_MIN[role]:
                errors.append(f"{label}: {name} is a {role} token and needs {ROLE_MIN[role]}:1, the pair table checks "
                              f"it at {foregrounds[name]}:1")
        elif role in ("background", "fill"):
            if name not in backgrounds:
                errors.append(f"{label}: {role} token {name} is used as the background of no pair; add one")
        elif role != "decorative":
            errors.append(f"{label}: {name} has the unknown role {role!r}")
    return errors


def check_names(label: str, defined: set, roles: dict) -> list[str]:
    errors = [f"{label}: token {k} is defined but not classified in ROLES / BRAND_ROLES of ui_contrast.py; classify it "
              "and give it a pair" for k in sorted(defined - roles.keys())]
    errors += [f"{label}: ROLES lists {k}, which this file does not define" for k in sorted(roles.keys() - defined)]
    return errors


def evaluate(label: str, ns: dict, pairs: list, errors: list[str]) -> int:
    count = 0
    for fg, bgs, minimum in pairs:
        for spec in bgs:
            count += 1
            try:
                background = resolve_background(spec, ns)
                foreground = composite(lookup(fg, ns), background)
            except (KeyError, ValueError) as error:
                errors.append(f"{label}: cannot resolve {fg} on {spec}: {error}")
                continue
            got = ratio(foreground, background)
            if got < minimum:
                errors.append(f"{label}: {fg} on {spec} is {got:.2f}:1, below {minimum}:1")
    return count


def hero_matches_slate(label: str, palette: dict, brand: dict) -> list[str]:
    errors = []
    for theme in THEMES:
        for hero, slate in (("heroStart", "slate"), ("heroEnd", "slate2")):
            if hero in palette[theme] and slate in brand and palette[theme][hero][:3] != brand[slate][:3]:
                errors.append(f"{label} {theme}: {hero} is not the brand {slate}; the hero text is checked on {slate}")
    return errors


def check_tokens(sources: dict[str, str]) -> tuple[list[str], int]:
    """`sources` maps the token file paths to their text. Returns (errors, number of pairs evaluated)."""
    errors: list[str] = []
    count = 0
    errors += check_completeness(ROLES, PALETTE_PAIRS, "palette")
    errors += check_completeness(BRAND_ROLES, BRAND_PAIRS, "brand")
    palettes = {}
    for label, path, parser in (("Apple", SWIFT, parse_swift), ("Android", KOTLIN, parse_kotlin),
                                ("Windows", XAML, parse_xaml)):
        try:
            palette, brand = parser(sources[path])
        except (KeyError, ValueError) as error:
            errors.append(f"{label}: cannot read {path}: {error}")
            continue
        palettes[label] = palette
        for theme in THEMES:
            errors += check_names(f"{label} {theme} palette", set(palette[theme]), ROLES)
        errors += check_names(f"{label} brand", set(brand), BRAND_ROLES)
        errors += hero_matches_slate(label, palette, brand)
        for theme in THEMES:
            count += evaluate(f"{label} {theme}", palette[theme], PALETTE_PAIRS, errors)
        count += evaluate(f"{label} brand", brand, BRAND_PAIRS, errors)
    for theme in THEMES:
        try:
            colours = parse_gtk(sources[GTK[theme]])
        except KeyError as error:
            errors.append(f"Linux {theme}: cannot read {GTK[theme]}: {error}")
            continue
        errors += check_names(f"Linux {theme} palette", set(colours), ROLES)
        count += evaluate(f"Linux {theme}", colours, PALETTE_PAIRS, errors)
    return errors, count


def check_accents(assets: dict[str, str], swift_text: str) -> tuple[list[str], int]:
    """The Apple AccentColor colour sets: the Mac target's is a fill under white text, the others are the accent text
    and tint colour on the screen and card colours."""
    errors: list[str] = []
    count = 0
    try:
        palette, _ = parse_swift(swift_text)
    except ValueError as error:
        return [f"Apple accent: cannot read the palette: {error}"], 0
    if not assets:
        errors.append("Apple accent: no AccentColor colour set found under apps/ios")
    for path, text in sorted(assets.items()):
        try:
            got = parse_accent_colorset(text)
        except (ValueError, KeyError, TypeError, IndexError):
            errors.append(f"{path}: the AccentColor colour set cannot be read")
            continue
        for theme in THEMES:
            if theme not in got:
                errors.append(f"{path}: no {theme} entry")
                continue
            ns = dict(palette[theme], accent=got[theme])
            if "NetworkCoreMac" in path:
                # The Mac accent is a fill under white text: the accent is the background here.
                background, foreground = got[theme][:3], palette[theme]["onPrimary"]
                count += 1
                value = ratio(composite(foreground, background), background)
                if value < TEXT_MIN:
                    errors.append(f"{path} {theme}: white text on the accent fill is {value:.2f}:1, below {TEXT_MIN}:1")
            else:
                count += evaluate(f"{path} {theme}", ns, [("accent", ["bg", "surface"], TEXT_MIN)], errors)
    return errors, count


def check_system(files: dict[str, str]) -> tuple[list[str], int]:
    """`files` maps source paths (Windows XAML and C#, Linux Rust) to their text."""
    errors: list[str] = []
    count = 0
    uses: dict[str, dict[str, list]] = {"windows": {}, "linux": {}}
    for path, text in sorted(files.items()):
        if path.startswith(WINDOWS_SRC) and path.endswith((".xaml", ".cs")) and not path.endswith("BrandTokens.xaml"):
            for m in re.finditer(r"(?<![\w.])(?:TextFillColor|System)\w*Brush\b", text):
                before = text[max(0, m.start() - 120):m.start()]
                setter = re.search(r'Property="(\w+)"\s+Value="\{ThemeResource\s+$', before)
                attribute = re.search(r'(\w+)="\{ThemeResource\s+$', before)
                prop = (setter or attribute).group(1) if (setter or attribute) else ""
                role = "graphic" if prop in GRAPHIC_ATTRIBUTES else "text"
                uses["windows"].setdefault(m.group(0), []).append((path, role))
        elif path.startswith(LINUX_SRC) and path.endswith(".rs"):
            for m in re.finditer(r"""["'\s]dim-label["'\s]""", text):
                uses["linux"].setdefault("dim-label", []).append((path, "text"))
    declared = {"windows": WINUI_TEXT, "linux": ADWAITA_TEXT}
    for platform, found in uses.items():
        for name, sites in sorted(found.items()):
            if name not in declared[platform]:
                errors.append(f"{sites[0][0]}: system colour {name} is not declared in SYSTEM of ui_contrast.py; declare "
                              "its documented light and dark value there, or use a brand token")
                continue
            for path, role in sorted(set(sites)):
                minimum = TEXT_MIN if role == "text" else GRAPHIC_MIN
                for theme in THEMES:
                    value = declared[platform][name][theme]
                    if platform == "windows":
                        backgrounds = ["bg", "surface"]
                        ns = dict(WINDOWS_NS[theme])
                    else:
                        backgrounds = ["windowBg", "cardBg@windowBg"]
                        ns = dict(ADWAITA[theme])
                    for spec in backgrounds:
                        count += 1
                        try:
                            background = resolve_background(spec, ns)
                        except (KeyError, ValueError) as error:
                            errors.append(f"{path}: cannot resolve {spec}: {error}")
                            continue
                        got = ratio(composite(value, background), background)
                        if got < minimum:
                            errors.append(
                                f"{path}: system colour {name} ({role}, {theme}) on {spec} is {got:.2f}:1, below "
                                f"{minimum}:1" + ("; use the brand label-2 token (class mesh-quiet)"
                                                  if name == "dim-label" else "; use a brand token"))
    return errors, count


# The Windows backgrounds of the system-colour pairs are the XAML palette; filled in by run() from the real file.
WINDOWS_NS: dict[str, dict] = {"light": {}, "dark": {}}


def check_scheme(theme_kt: str, palette: dict) -> tuple[list[str], int]:
    """The Material colour scheme of the Android theme: every slot is set to a palette token, every slot is classified,
    and every on-slot is checked at 4.5:1 on the surfaces it sits on, in both appearances. A fill token (a container
    that is translucent) is drawn over both screen and card colours."""
    block = re.search(r"base\.copy\((.*?)\n\s*\)", theme_kt, re.S)
    if not block:
        return ["Android scheme: Theme.kt has no `base.copy(` colour scheme"], 0
    errors: list[str] = []
    slots: dict[str, str] = {}
    for line in block.group(1).splitlines():
        m = re.match(r"\s*(\w+)\s*=\s*(.+?),?\s*$", line)
        if not m:
            continue
        value = re.fullmatch(r"palette\.(\w+)", m.group(2))
        if not value:
            errors.append(f"Android scheme: slot {m.group(1)} = {m.group(2)} is not a palette token; the check cannot "
                          "resolve it")
            continue
        slots[m.group(1)] = value.group(1)
    foregrounds = {fg for fg, _ in SCHEME_PAIRS}
    known = SCHEME_BACKGROUNDS | SCHEME_DECORATIVE | foregrounds
    for slot in sorted(set(slots) - known):
        errors.append(f"Android scheme: slot {slot} is not classified in ui_contrast.py (SCHEME_PAIRS); give it a role")
    for slot in sorted(known - set(slots)):
        errors.append(f"Android scheme: ui_contrast.py lists slot {slot}, which Theme.kt does not set")
    count = 0
    for theme in THEMES:
        ns = palette[theme]
        for fg, bg in SCHEME_PAIRS:
            if fg not in slots or bg not in slots:
                continue
            if slots[fg] not in ns or slots[bg] not in ns:
                errors.append(f"Android scheme: {fg} = {slots[fg]} or {bg} = {slots[bg]} is not a palette token")
                continue
            specs = ([f"{slots[bg]}@bg", f"{slots[bg]}@surface"] if ROLES.get(slots[bg]) == "fill" else [slots[bg]])
            for spec in specs:
                count += 1
                try:
                    background = resolve_background(spec, ns)
                except (KeyError, ValueError) as error:
                    errors.append(f"Android scheme {theme}: cannot resolve {bg} ({spec}): {error}")
                    continue
                got = ratio(composite(ns[slots[fg]], background), background)
                if got < TEXT_MIN:
                    errors.append(f"Android scheme {theme}: {fg} ({slots[fg]}) on {bg} ({spec}) is {got:.2f}:1, below "
                                  f"{TEXT_MIN}:1")
    return errors, count


def _to_linear(v: float) -> float:
    v /= 255
    return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4


def _from_linear(v: float) -> float:
    return 255 * (v * 12.92 if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055)


def gradient_samples(start, end, max_t: float = 1.0) -> list[tuple]:
    """GRADIENT_STOPS opaque colours from the start to `max_t` of the gradient, in both interpolation spaces."""
    out = []
    for i in range(GRADIENT_STOPS):
        t = max_t * i / (GRADIENT_STOPS - 1)
        out.append(("gamma", t, tuple(start[k] + (end[k] - start[k]) * t for k in range(3))))
        out.append(("linear", t, tuple(_from_linear(_to_linear(start[k]) + (_to_linear(end[k]) - _to_linear(start[k])) * t)
                                       for k in range(3))))
    return out


def check_gradients(brand: dict, gradients: list, label: str) -> tuple[list[str], int]:
    errors: list[str] = []
    count = 0
    for start, end, foregrounds, max_t in gradients:
        if start not in brand or end not in brand:
            errors.append(f"{label}: gradient {start} to {end} names a colour the brand file does not define")
            continue
        for mode, t, colour in gradient_samples(brand[start][:3], brand[end][:3], max_t):
            for fg in foregrounds:
                count += 1
                if fg not in brand:
                    errors.append(f"{label}: gradient foreground {fg} is not a brand colour")
                    continue
                got = ratio(composite(brand[fg], colour), colour)
                if got < TEXT_MIN:
                    errors.append(f"{label}: {fg} on the {start} to {end} gradient at {t:.1f} ({mode} interpolation) is "
                                  f"{got:.2f}:1, below {TEXT_MIN}:1")
    return errors, count


def check_gradient_uses(files: dict[str, str], gradients: list) -> list[str]:
    """A gradient in the Apple or Android sources that starts or ends on a slate colour carries text on a dark card; it
    must be one of the declared gradients, and one declared with max_t below 1 must end at the point that puts its
    visible end at max_t (Swift: endPoint UnitPoint(x: 1/max_t, y: 1/max_t))."""
    declared = {(a, b): max_t for a, b, _, max_t in gradients}
    errors = []
    patterns = (re.compile(r"LinearGradient\(colors:\s*\[([^\]]*)\](.{0,200})", re.S),
                re.compile(r"linearGradient\(\s*(?:colors\s*=\s*)?listOf\(([^)]*)\)(.{0,200})", re.S))
    for path, text in sorted(files.items()):
        swift = path.startswith(APPLE_SRC) and path.endswith(".swift")
        if not (swift or path.startswith(ANDROID_SRC) and path.endswith(".kt")):
            continue
        for pattern in patterns:
            for m in pattern.finditer(text):
                stops = [part.strip().split(".")[-1] for part in m.group(1).split(",") if part.strip()]
                if not any(stop in SLATE_STOPS for stop in stops):
                    continue
                mapped = [SLATE_STOPS.get(stop, stop) for stop in stops]
                key = (mapped[0], mapped[1]) if len(mapped) == 2 else None
                if key not in declared:
                    errors.append(f"{path}: gradient [{', '.join(stops)}] starts or ends on a slate colour but is not "
                                  "declared in GRADIENTS of ui_contrast.py, so the text on it is not checked at every "
                                  "point; use slate to slate2 or declare it")
                elif declared[key] < 1.0:
                    needle = f"UnitPoint(x: {1 / declared[key]:g}, y: {1 / declared[key]:g})"
                    if not swift or needle not in m.group(2)[:120]:
                        errors.append(f"{path}: gradient [{', '.join(stops)}] is declared visible only to "
                                      f"t = {declared[key]:g}; its endPoint must be `{needle}`")
    return errors


def check_system_backgrounds(files: dict[str, str]) -> list[str]:
    """A system background colour named in the Apple sources must be one SystemColourContrastTests resolves."""
    errors = []
    for test, names in SYSTEM_BACKGROUND_NAMES.items():
        if test not in files:
            errors.append(f"{test}: the label colour test is missing; the Apple system label colours are not checked")
            continue
        for path, text in sorted(files.items()):
            if not (path.startswith(APPLE_SRC) and path.endswith(".swift")):
                continue
            for name in names:
                if re.search(rf"\b{name}\b", text) and not re.search(rf"\b{name}\b", files[test]):
                    errors.append(f"{path}: uses {name}, which {test} does not resolve; add it to the backgrounds "
                                  "the secondary and tertiary label colours are checked on (docs/ui-ux.md)")
    return errors


MAC_SRC = APPLE_SRC + "NetworkCoreMac/"
TERTIARY_USE = re.compile(r"\.tertiary\b|\btertiaryLabel\w*|\.quaternary(?!SystemFill)\w*|\bquaternaryLabel\w*")
TABLE_OPENER = re.compile(r"\bTableColumn\(|\bTable\(|\bList\(")


def _enclosing_openers(lines: list[str], index: int) -> list[str]:
    """The lines whose `{` is still open at the start of line `index` (innermost first)."""
    openers, depth = [], 0
    for j in range(index - 1, -1, -1):
        for ch in reversed(lines[j]):
            if ch == "}":
                depth += 1
            elif ch == "{":
                if depth == 0:
                    openers.append(lines[j])
                else:
                    depth -= 1
    return openers


def check_tertiary_uses(files: dict[str, str]) -> list[str]:
    """Apple tertiary and quaternary label colours are not text colours here (docs/ui-ux.md): on iOS the light
    tertiary label is 4.09-4.46:1 under Increase Contrast; on the Mac the dark tertiary label is 4.31:1 on the second
    alternating row, so no Table or List row content uses it. Use secondary."""
    errors = []
    for path, text in sorted(files.items()):
        if not (path.startswith(APPLE_SRC) and path.endswith(".swift")):
            continue
        mac = path.startswith(MAC_SRC)
        lines = text.split("\n")
        for i, line in enumerate(lines):
            if line.lstrip().startswith("//") or not TERTIARY_USE.search(line):
                continue
            if not mac:
                errors.append(f"{path}:{i + 1}: tertiary/quaternary label colour is below 4.5:1 under Increase Contrast "
                              f"on light backgrounds ({line.strip()[:60]}); use secondary")
            elif any(TABLE_OPENER.search(o) for o in _enclosing_openers(lines, i)) or TABLE_OPENER.search(line):
                errors.append(f"{path}:{i + 1}: tertiary label colour in a Table or List row is 4.31:1 on the dark "
                              f"alternating row under Increase Contrast ({line.strip()[:60]}); use secondary")
    return errors


def _swift_head(lines: list[str], index: int) -> str:
    """The first line of the view expression a modifier line belongs to."""
    while index > 0 and lines[index].lstrip().startswith("."):
        index -= 1
    return lines[index]


def check_text3_uses(files: dict[str, str]) -> list[str]:
    """label-3 may be a shape, an icon or a stroke, inactive text (a disabled, excluded or missing state) and a
    missing-value placeholder. Drawn as readable text it is 3.6:1 and below, so it fails here; use label-2."""
    errors = []
    for path, text in sorted(files.items()):
        lines = text.split("\n")
        if path.startswith(APPLE_SRC) and path.endswith(".swift"):
            for i, line in enumerate(lines):
                if not re.search(r"\bbrand\.text3\b", line) or not line.lstrip().startswith("."):
                    continue
                head = _swift_head(lines, i)
                if not re.match(r"\s*(?:\w+\s*=\s*)?(?:Text|Label)\(", head):
                    continue
                if INACTIVE_CONDITION.search(line) or PLACEHOLDER_TEXT.match(head):
                    continue
                errors.append(f"{path}:{i + 1}: label-3 (text3) is the colour of readable text ({head.strip()[:60]}); "
                              "use text2, or text3 only for a disabled, excluded or missing state")
        elif path.startswith(ANDROID_SRC) and path.endswith(".kt"):
            for i, line in enumerate(lines):
                if re.search(r"\bcolor\s*=.*\btext3\b", line):
                    errors.append(f"{path}:{i + 1}: label-3 (text3) is the colour of text; use text2")
        elif path.startswith(WINDOWS_SRC) and path.endswith(".xaml") and not path.endswith("BrandTokens.xaml"):
            for m in re.finditer(r"\{ThemeResource\s+BrandText3Brush\}", text):
                before = text[max(0, m.start() - 120):m.start()]
                setter = re.search(r'Property="(\w+)"\s+Value="$', before)
                attribute = re.search(r'(\w+)="$', before)
                prop = (setter or attribute).group(1) if (setter or attribute) else ""
                key = re.findall(r'x:Key="(\w+)"', text[:m.start()])
                if prop in GRAPHIC_ATTRIBUTES or (key and key[-1] in PLACEHOLDER_STYLES):
                    continue
                errors.append(f"{path}: label-3 (BrandText3Brush) is the colour of text ({prop or 'unknown property'}); "
                              "use BrandText2Brush, or a placeholder style for a missing value")
        elif path.startswith(LINUX_DATA) and path.endswith(".css") and "/brand-" not in path:
            for i, line in enumerate(lines):
                if "@brand_text_3" not in line:
                    continue
                selector = next((lines[j] for j in range(i, -1, -1) if re.match(r"\s*[.#\w][^{]*\{", lines[j])), "")
                if not re.match(r"\s*\.mesh-missing\b", selector):
                    errors.append(f"{path}:{i + 1}: label-3 (@brand_text_3) outside `.mesh-missing`; use "
                                  "@brand_text_2")
    return errors


def run(sources: dict[str, str], accents: dict[str, str], files: dict[str, str]) -> tuple[list[str], int]:
    errors, count = check_tokens(sources)
    brand = {}
    try:
        palette, _ = parse_xaml(sources[XAML])
        WINDOWS_NS.update({theme: palette[theme] for theme in THEMES})
        android_palette, _ = parse_kotlin(sources[KOTLIN])
        _, brand = parse_swift(sources[SWIFT])
    except (KeyError, ValueError):
        android_palette = None  # reported by check_tokens
    results = [check_accents(accents, sources.get(SWIFT, "")), check_system(files)]
    if android_palette is not None:
        results.append(check_scheme(sources.get(THEME_KT, ""), android_palette))
        results.append(check_gradients(brand, GRADIENTS, "Apple brand"))
    for more, n in results:
        errors, count = errors + more, count + n
    return (errors + check_gradient_uses(files, GRADIENTS) + check_text3_uses(files)
            + check_system_backgrounds(files) + check_tertiary_uses(files)), count


def load_repo(root: Path) -> tuple[dict, dict, dict]:
    sources = {path: (root / path).read_text(encoding="utf-8") for path in [SWIFT, KOTLIN, XAML, THEME_KT, *GTK.values()]}
    accents = {str(p.relative_to(root)): p.read_text(encoding="utf-8")
               for p in sorted((root / "apps/ios").rglob("AccentColor.colorset/Contents.json"))}
    files = {}
    for base, suffixes in ((WINDOWS_SRC, (".xaml", ".cs")), (LINUX_SRC, (".rs",)), (LINUX_DATA, (".css",)),
                           (APPLE_SRC.rstrip("/"), (".swift",)), (ANDROID_SRC.rstrip("/"), (".kt",))):
        for p in sorted((root / base).rglob("*")):
            rel = p.relative_to(root)
            if p.suffix in suffixes and p.is_file() and not {"bin", "obj", "build"} & set(rel.parts):
                files[str(rel)] = p.read_text(encoding="utf-8", errors="replace")
    for test in SYSTEM_BACKGROUND_NAMES:
        files[test] = (root / test).read_text(encoding="utf-8")
    return sources, accents, files


# ---------------------------------------------------------------------------------------------------------------
# Self-test: fixtures rendered in the format of each generated file.
# ---------------------------------------------------------------------------------------------------------------

def _c(rgb: str, alpha: float = 1.0) -> tuple:
    return (*_hex(rgb), alpha)


FIXTURE_PALETTE = {
    "light": {
        "bg": _c("FFFFFF"), "surface": _c("FFFFFF"), "raised": _c("000000", 0.05), "soft": _c("0000FF", 0.05),
        "successSoft": _c("008000", 0.05), "warningSoft": _c("FF8000", 0.05), "dangerSoft": _c("FF0000", 0.05),
        "primaryFill": _c("0000AA"), "dangerFill": _c("880000"), "onPrimary": _c("FFFFFF"),
        "text": _c("000000"), "text2": _c("333333"), "text3": _c("777777"), "primary": _c("0000CC"),
        "info": _c("0000CC"), "success": _c("006600"), "warning": _c("663300"), "amberText": _c("663300"),
        "danger": _c("990000"), "chart1": _c("0000AA"), "chart2": _c("006666"), "chart3": _c("660066"),
        "chart4": _c("AA0000"), "border": _c("000000", 0.1), "borderStrong": _c("000000", 0.3),
        "shadow": _c("000000", 0.1), "heroStart": _c("0F172A"), "heroEnd": _c("1E293B"),
    },
    "dark": {
        "bg": _c("000000"), "surface": _c("111111"), "raised": _c("FFFFFF", 0.1), "soft": _c("8888FF", 0.2),
        "successSoft": _c("00FF00", 0.1), "warningSoft": _c("FFAA00", 0.1), "dangerSoft": _c("FF0000", 0.1),
        "primaryFill": _c("0000AA"), "dangerFill": _c("AA0000"), "onPrimary": _c("FFFFFF"),
        "text": _c("FFFFFF"), "text2": _c("CCCCCC"), "text3": _c("999999"), "primary": _c("9999FF"),
        "info": _c("9999FF"), "success": _c("66FF66"), "warning": _c("FFCC66"), "amberText": _c("FFCC66"),
        "danger": _c("FF9999"), "chart1": _c("9999FF"), "chart2": _c("66CCCC"), "chart3": _c("CC99CC"),
        "chart4": _c("FF9999"), "border": _c("FFFFFF", 0.1), "borderStrong": _c("FFFFFF", 0.3),
        "shadow": _c("000000", 0.4), "heroStart": _c("0F172A"), "heroEnd": _c("1E293B"),
    },
}
FIXTURE_BRAND = {
    "slate": _c("0F172A"), "slate2": _c("1E293B"), "sky": _c("0EA5E9"), "indigo": _c("6366F1"),
    "purple": _c("8B5CF6"), "amber": _c("F59E0B"), "line": _c("F5F5F7"), "lineMuted": _c("A1A1A6"),
    "onSlateAccent": _c("98A2FA"), "lineFaint": _c("8E8E93"), "lineFill": _c("787880", 0.16),
    "lineFill2": _c("787880", 0.24), "lineRule": _c("545458", 0.48), "lineRuleStrong": _c("545458", 0.8),
    "lineEdge": _c("FFFFFF", 0.06), "media": _c("000000"), "mediaScrim": _c("000000", 0.68), "qrPaper": _c("FFFFFF"),
    "onTile": _c("FFFFFF"), "tileIndigo": _c("4F5BE8"), "tileSky": _c("0891B2"), "tilePurple": _c("8B5CF6"),
    "tilePink": _c("DB2777"), "tileOrange": _c("EA580C"), "tileGreen": _c("16A34A"), "tileGray": _c("8E8E93"),
    "tileTeal": _c("0D9488"), "tileRed": _c("D70015"),
}


def _hex6(c) -> str:
    return "".join(f"{round(v):02X}" for v in c[:3])


def _alpha8(c) -> str:
    return f"{round(c[3] * 255):02X}"


def render_swift(palette: dict, brand: dict) -> str:
    def colour(c):
        return f"Color(hex: 0x{_hex6(c)}" + (f", opacity: {c[3]})" if c[3] < 1 else ")")
    out = ["enum Brand {"] + [f"    static let {k} = {colour(v)}" for k, v in brand.items()] + ["}", "",
                                                                                                   "extension BrandPalette {"]
    for theme in THEMES:
        out.append(f"    static let {theme} = BrandPalette(")
        out += [f"        {k}: {colour(v)}," for k, v in palette[theme].items()]
        out.append("    )")
    out.append("}")
    return "\n".join(out) + "\n"


def render_kotlin(palette: dict, brand: dict) -> str:
    def colour(c):
        return f"Color(0x{_alpha8(c)}{_hex6(c)})"
    out = ["object Brand {"] + [f"    val {k} = {colour(v)}" for k, v in brand.items()] + ["}", "", "data class BrandPalette(",
                                                                                          "    val bg: Color,", ") {",
                                                                                          "    companion object {"]
    for name, theme in (("Light", "light"), ("Dark", "dark")):
        out.append(f"        val {name} = BrandPalette(")
        out += [f"            {k} = {colour(v)}," for k, v in palette[theme].items()]
        out.append("        )")
    out += ["    }", "}"]
    return "\n".join(out) + "\n"


def render_xaml(palette: dict, brand: dict) -> str:
    def colour(c):
        return f"#{_alpha8(c)}{_hex6(c)}"
    out = ["<ResourceDictionary>", "    <ResourceDictionary.ThemeDictionaries>"]
    for key, theme in (("Light", "light"), ("Default", "dark")):
        out.append(f'        <ResourceDictionary x:Key="{key}">')
        out += [f'            <Color x:Key="Brand{k[0].upper() + k[1:]}Color">{colour(v)}</Color>'
                for k, v in palette[theme].items()]
        out.append("        </ResourceDictionary>")
    out.append("    </ResourceDictionary.ThemeDictionaries>")
    out += [f'    <Color x:Key="BrandMark{k[0].upper() + k[1:]}Color">{colour(v)}</Color>' for k, v in brand.items()]
    out.append("</ResourceDictionary>")
    return "\n".join(out) + "\n"


def render_gtk(colours: dict) -> str:
    def snake(name: str) -> str:
        return re.sub(r"(?<=[a-z])([A-Z0-9])", lambda m: "_" + m.group(1).lower(), name).lower()

    def colour(c):
        return f"#{_hex6(c)}" if c[3] >= 1 else f"rgba({round(c[0])}, {round(c[1])}, {round(c[2])}, {c[3]})"
    return "".join(f"@define-color brand_{snake(k)} {colour(v)};\n" for k, v in colours.items())


def fixture_sources(palette: dict = FIXTURE_PALETTE, brand: dict = FIXTURE_BRAND) -> dict[str, str]:
    return {
        SWIFT: render_swift(palette, brand), KOTLIN: render_kotlin(palette, brand), XAML: render_xaml(palette, brand),
        GTK["light"]: render_gtk(palette["light"]), GTK["dark"]: render_gtk(palette["dark"]),
    }


def fixture_accents(light: str = "4753E8", dark: str = "98A2FA") -> dict[str, str]:
    def sheet(value: str) -> dict:
        return {"red": "0x" + value[0:2], "green": "0x" + value[2:4], "blue": "0x" + value[4:6]}
    doc = {"colors": [{"color": {"components": sheet(light)}},
                      {"appearances": [{"appearance": "luminosity", "value": "dark"}],
                       "color": {"components": sheet(dark)}}]}
    return {"apps/ios/Sources/NetworkCoreApp/Resources/Assets.xcassets/AccentColor.colorset/Contents.json":
            json.dumps(doc)}


SCHEME_FIXTURE = {
    "primary": "primaryFill", "onPrimary": "onPrimary", "primaryContainer": "soft", "onPrimaryContainer": "primary",
    "secondary": "primaryFill", "onSecondary": "onPrimary", "secondaryContainer": "soft",
    "onSecondaryContainer": "primary", "background": "bg", "onBackground": "text", "surface": "bg", "onSurface": "text",
    "surfaceVariant": "surface", "onSurfaceVariant": "text2", "surfaceContainerLowest": "surface",
    "surfaceContainerLow": "surface", "surfaceContainer": "surface", "surfaceContainerHigh": "surface",
    "surfaceContainerHighest": "surface", "outline": "borderStrong", "outlineVariant": "border",
    "error": "dangerFill", "onError": "onPrimary", "errorContainer": "dangerSoft", "onErrorContainer": "danger",
}


def render_theme(mapping: dict) -> str:
    body = "".join(f"        {slot} = palette.{token},\n" for slot, token in mapping.items())
    return ("private fun colorScheme(palette: BrandPalette, dark: Boolean): ColorScheme {\n"
            "    val base = if (dark) darkColorScheme() else lightColorScheme()\n"
            "    return base.copy(\n" + body + "    )\n}\n")


def self_test() -> int:
    failed = 0
    total = 0

    def expect(name: str, ok: bool) -> None:
        nonlocal failed, total
        total += 1
        if not ok:
            failed += 1
            print(f"  FAIL {name}")

    def mutate(sources: dict, path: str, old: str, new: str) -> dict:
        assert old in sources[path], (path, old)
        return dict(sources, **{path: sources[path].replace(old, new, 1)})

    # Colour maths.
    expect("black on white is 21:1", abs(ratio((0, 0, 0), (255, 255, 255)) - 21.0) < 1e-9)
    expect("#767676 on white passes 4.5", ratio((0x76,) * 3, (255, 255, 255)) >= 4.5)
    expect("#777777 on white fails 4.5", ratio((0x77,) * 3, (255, 255, 255)) < 4.5)
    expect("half black over white is #808080", composite((0, 0, 0, 0.5), (255, 255, 255)) == (127.5, 127.5, 127.5))
    expect("fill over base", resolve_background("raised@bg", {"raised": (0, 0, 0, 0.5), "bg": (255, 255, 255, 1.0)})
           == (127.5, 127.5, 127.5))

    # The tables are consistent with themselves.
    expect("palette pair table is complete", check_completeness(ROLES, PALETTE_PAIRS, "palette") == [])
    expect("brand pair table is complete", check_completeness(BRAND_ROLES, BRAND_PAIRS, "brand") == [])

    # Passing fixture on every platform, with the real parsers reading every key back.
    good = fixture_sources()
    errors, count = check_tokens(good)
    expect("passing fixture has no errors", errors == [])
    expect("passing fixture evaluates pairs on all platforms", count > 100)
    swift_palette, swift_brand = parse_swift(good[SWIFT])
    expect("swift parse round trip", set(swift_palette["light"]) == set(ROLES) and set(swift_brand) == set(BRAND_ROLES))
    kotlin_palette, _ = parse_kotlin(good[KOTLIN])
    expect("kotlin parse round trip", set(kotlin_palette["dark"]) == set(ROLES))
    xaml_palette, xaml_brand = parse_xaml(good[XAML])
    expect("xaml parse round trip", set(xaml_palette["dark"]) == set(ROLES) and set(xaml_brand) == set(BRAND_ROLES))
    expect("gtk parse round trip", set(parse_gtk(good[GTK["light"]])) == set(ROLES))

    # A text token that fails on one platform is reported for that platform only.
    for label, path, old, new in (
        ("swift", SWIFT, "text2: Color(hex: 0x333333)", "text2: Color(hex: 0x8E8E93)"),
        ("kotlin", KOTLIN, "text2 = Color(0xFF333333)", "text2 = Color(0xFF8E8E93)"),
        ("xaml", XAML, '<Color x:Key="BrandText2Color">#FF333333</Color>',
         '<Color x:Key="BrandText2Color">#FF8E8E93</Color>'),
        ("gtk", GTK["light"], "@define-color brand_text_2 #333333;", "@define-color brand_text_2 #8E8E93;"),
    ):
        errors, _ = check_tokens(mutate(good, path, old, new))
        expect(f"low-contrast text2 fails on {label}", any("text2 on" in e for e in errors))
    # A translucent fill that sinks a pair is caught.
    errors, _ = check_tokens(mutate(good, SWIFT, "soft: Color(hex: 0x0000FF, opacity: 0.05)",
                                    "soft: Color(hex: 0x000000, opacity: 0.9)"))
    expect("a heavy soft fill fails the text on it", any("soft@" in e for e in errors))
    # Graphic and inactive thresholds.
    errors, _ = check_tokens(mutate(good, KOTLIN, "chart2 = Color(0xFF006666)", "chart2 = Color(0xFFEEEEEE)"))
    expect("a pale chart colour fails 3:1", any("chart2 on" in e for e in errors))
    errors, _ = check_tokens(mutate(good, SWIFT, "static let onTile = Color(hex: 0xFFFFFF)",
                                    "static let onTile = Color(hex: 0x4F5BE8)"))
    expect("a tile glyph that matches its tile fails", any("onTile on" in e for e in errors))
    # A new or removed token cannot slip through.
    errors, _ = check_tokens(mutate(good, SWIFT, "        text3: Color(hex: 0x777777),\n",
                                    "        text3: Color(hex: 0x777777),\n        text4: Color(hex: 0x777777),\n"))
    expect("an unclassified token fails", any("text4" in e and "not classified" in e for e in errors))
    errors, _ = check_tokens(mutate(good, KOTLIN, "            info = Color(0xFF0000CC),\n", ""))
    expect("a missing token fails", any("info" in e and "does not define" in e for e in errors))
    expect("a text token with no pair fails", len(check_completeness({**ROLES, "x": "text"}, PALETTE_PAIRS, "t")) == 1)
    expect("a fill token with no pair fails", len(check_completeness({**ROLES, "x": "fill"}, PALETTE_PAIRS, "t")) == 1)
    expect("a pair below its role's threshold fails",
           len(check_completeness(ROLES, [("text", ["bg"], 3.0)] + PALETTE_PAIRS[1:], "t")) >= 1)
    expect("a pair naming an unclassified token fails",
           len(check_completeness(ROLES, PALETTE_PAIRS + [("nope", ["bg"], 4.5)], "t")) == 1)
    errors, _ = check_tokens(mutate(good, XAML, '<Color x:Key="BrandHeroStartColor">#FF0F172A</Color>',
                                    '<Color x:Key="BrandHeroStartColor">#FF4F5BE8</Color>'))
    expect("a hero colour off the slate pair fails", any("heroStart" in e for e in errors))
    # Brand constants on slate.
    errors, _ = check_tokens(mutate(good, SWIFT, "static let lineMuted = Color(hex: 0xA1A1A6)",
                                    "static let lineMuted = Color(hex: 0x555566)"))
    expect("dark muted text on slate fails", any("lineMuted on" in e for e in errors))

    # AccentColor colour sets.
    errors, _ = check_accents(fixture_accents(), good[SWIFT])
    expect("the accent fixture passes", errors == [])
    errors, _ = check_accents(fixture_accents(light="98A2FA"), good[SWIFT])
    expect("a pale accent on white fails", any("light" in e and "accent on" in e for e in errors))
    def as_mac(files: dict) -> dict:
        return {k.replace("NetworkCoreApp/", "NetworkCoreMac/"): v for k, v in files.items()}
    errors, _ = check_accents(as_mac(fixture_accents(dark="5B63E6")), good[SWIFT])
    expect("the Mac accent fill under white text passes", errors == [])
    errors, _ = check_accents(as_mac(fixture_accents(dark="98A2FA")), good[SWIFT])
    expect("a pale Mac accent fill under white text fails", any("white text" in e for e in errors))
    errors, _ = check_accents({}, good[SWIFT])
    expect("no accent colour set fails", len(errors) == 1)

    # System colours.
    WINDOWS_NS.update({theme: xaml_palette[theme] for theme in THEMES})
    page = WINDOWS_SRC + "/App/Page.xaml"
    secondary = '<TextBlock Foreground="{ThemeResource TextFillColorSecondaryBrush}" />'
    errors, _ = check_system({page: secondary})
    expect("WinUI secondary text on the fixture backgrounds passes", errors == [])
    errors, _ = check_system({page: '<TextBlock Foreground="{ThemeResource TextFillColorTertiaryBrush}" />'})
    expect("WinUI tertiary as text fails 4.5", any("TextFillColorTertiaryBrush" in e and "4.5" in e for e in errors))
    errors, _ = check_system({page: '<Ellipse Fill="{ThemeResource TextFillColorTertiaryBrush}" />'})
    expect("WinUI tertiary as a graphic passes 3", errors == [])
    errors, _ = check_system({page: '<Setter Property="Fill" Value="{ThemeResource TextFillColorTertiaryBrush}" />'})
    expect("WinUI tertiary in a Fill setter is a graphic", errors == [])
    errors, _ = check_system({page: '<TextBlock Foreground="{ThemeResource TextFillColorDisabledBrush}" />'})
    expect("an undeclared system colour fails", any("not declared" in e for e in errors))
    errors, _ = check_system({LINUX_SRC + "/a.rs": 'label.add_css_class("dim-label");'})
    expect("dim-label fails on Linux", any("dim-label" in e and "mesh-quiet" in e for e in errors))
    errors, _ = check_system({LINUX_SRC + "/a.rs": 'label.add_css_class("mesh-quiet");'})
    expect("a brand class on Linux passes", errors == [])
    errors, _ = check_system({})
    expect("no system uses is fine", errors == [])


    # Windows system brushes beyond the text ones.
    errors, _ = check_system({page: '<TextBlock Foreground="{ThemeResource SystemFillColorCriticalBrush}" />'})
    expect("WinUI critical text passes", errors == [])
    errors, _ = check_system({page: '<Ellipse Fill="{ThemeResource SystemFillColorCautionBrush}" />'})
    expect("WinUI caution fill passes", errors == [])
    errors, _ = check_system({page: '<Ellipse Fill="{ThemeResource SystemFillColorNeutralBrush}" />'})
    expect("an undeclared System brush fails", any("not declared" in e for e in errors))
    errors, _ = check_system({page: '<Border Background="{ThemeResource SystemControlForegroundBaseHighBrush}" />'})
    expect("another System brush fails until declared", any("not declared" in e for e in errors))

    # Android colour scheme.
    android_palette, _ = parse_kotlin(good[KOTLIN])
    theme = render_theme(SCHEME_FIXTURE)
    errors, count = check_scheme(theme, android_palette)
    expect("the scheme fixture passes", errors == [] and count > 20)
    errors, _ = check_scheme(theme.replace("        secondary = palette.primaryFill,\n",
                                           "        secondary = palette.primary,\n"), android_palette)
    expect("white text on the light accent as the secondary slot fails", any("onSecondary" in e for e in errors))
    errors, _ = check_scheme(theme.replace("background = palette.bg,", "background = Color.Red,"), android_palette)
    expect("a slot that is not a palette token fails", any("cannot resolve" in e for e in errors))
    errors, _ = check_scheme(theme.replace("    )\n}", "        tertiary = palette.primary,\n    )\n}"), android_palette)
    expect("an unclassified slot fails", any("tertiary" in e and "not classified" in e for e in errors))
    errors, _ = check_scheme(theme.replace("        outline = palette.borderStrong,\n", ""), android_palette)
    expect("a slot Theme.kt no longer sets fails", any("outline" in e and "does not set" in e for e in errors))
    errors, _ = check_scheme(theme.replace("onSurfaceVariant = palette.text2", "onSurfaceVariant = palette.text3"),
                             android_palette)
    expect("a weak on-surface text fails", any("onSurfaceVariant" in e for e in errors))

    # Gradients.
    expect("a gradient has 11 samples in each space", len(gradient_samples((0, 0, 0), (255, 255, 255))) == 22)
    errors, _ = check_gradients(FIXTURE_BRAND, GRADIENTS, "t")
    expect("slate to slate2 passes at every sample", errors == [])
    errors, _ = check_gradients(FIXTURE_BRAND, [("slate", "indigo", ["lineMuted"], 0.8)], "t")
    expect("muted text fails on the slate to indigo gradient", any("gradient at" in e for e in errors))
    errors, _ = check_gradients(FIXTURE_BRAND, [("slate", "indigo", ["line"], 0.8)], "t")
    expect("line holds on slate to indigo up to t = 0.8", errors == [])
    errors, _ = check_gradients(FIXTURE_BRAND, [("slate", "indigo", ["line"], 1.0)], "t")
    expect("line fails at the pure indigo end", any("gradient at 1.0" in e for e in errors))
    errors, _ = check_gradients(FIXTURE_BRAND, [("slate", "indigo", ["onTile"], 1.0)], "t")
    expect("white fails at the pure indigo end", errors != [])
    swift = APPLE_SRC + "A/W.swift"
    kotlin = ANDROID_SRC + "java/H.kt"
    expect("slate to indigo to the corner fails",
           len(check_gradient_uses({swift: "LinearGradient(colors: [Brand.slate, Brand.indigo], startPoint: .a, "
                                           "endPoint: .bottomTrailing)"}, GRADIENTS)) == 1)
    expect("slate to indigo ending at 1.25 passes",
           check_gradient_uses({swift: "LinearGradient(colors: [Brand.slate, Brand.indigo], startPoint: .topLeading, "
                                       "endPoint: UnitPoint(x: 1.25, y: 1.25))"}, GRADIENTS) == [])
    expect("slate to teal is undeclared",
           len(check_gradient_uses({swift: "LinearGradient(colors: [Brand.slate, Brand.tileTeal], startPoint: .a)"},
                                   GRADIENTS)) == 1)
    expect("slate to slate2 in a source passes",
           check_gradient_uses({swift: "LinearGradient(colors: [Brand.slate, Brand.slate2], startPoint: .a)"},
                               GRADIENTS) == [])
    expect("hero start to end passes",
           check_gradient_uses({swift: "LinearGradient(colors: [heroStart, heroEnd], startPoint: .a)",
                                kotlin: "Brush.linearGradient(listOf(palette.heroStart, palette.heroEnd))"},
                               GRADIENTS) == [])
    expect("a gradient with no slate stop is not text-bearing",
           check_gradient_uses({swift: "LinearGradient(colors: [Brand.sky, Brand.indigo], startPoint: .a)"},
                               GRADIENTS) == [])
    expect("a hero gradient to a token fails",
           len(check_gradient_uses({kotlin: "Brush.linearGradient(listOf(palette.heroStart, palette.primary))"},
                                   GRADIENTS)) == 1)

    # label-3 as readable text.
    text3 = 'Text("x")\n    .font(.caption)\n    .foregroundStyle(brand.text3)\n'
    expect("text3 on a Text fails", len(check_text3_uses({swift: text3})) == 1)
    expect("text3 on a Text in a disabled branch passes",
           check_text3_uses({swift: 'Text(verbatim: a)\n    .foregroundStyle(rule.enabled ? brand.text : brand.text3)\n'})
           == [])
    expect("text3 on an excluded entry passes",
           check_text3_uses({swift: 'Text(verbatim: a)\n    .foregroundStyle(x.excludes(a) ? brand.text3 : brand.text)\n'})
           == [])
    expect("text3 on the missing-value dash passes",
           check_text3_uses({swift: 'Text(verbatim: "—")\n    .foregroundStyle(brand.text3)\n'}) == [])
    expect("text3 on an icon passes",
           check_text3_uses({swift: 'Image(systemName: "circle")\n    .foregroundStyle(brand.text3)\n'}) == [])
    expect("text3 as a shape fill passes", check_text3_uses({swift: "Capsule()\n    .fill(brand.text3)\n"}) == [])
    expect("text3 as a Compose text colour fails",
           len(check_text3_uses({kotlin: "Text(\n    text = x,\n    color = palette.text3,\n)\n"})) == 1)
    expect("text3 as a Compose icon tint passes",
           check_text3_uses({kotlin: "Icon(\n    tint = palette.text3,\n)\n"}) == [])
    other = '<Style x:Key="Other" TargetType="TextBlock">\n  <Setter Property="Foreground" Value="{ThemeResource BrandText3Brush}" />\n</Style>'
    expect("text3 as WinUI text fails", len(check_text3_uses({page: other}) ) == 1)
    expect("text3 in the missing-value style passes",
           check_text3_uses({page: other.replace("Other", "MeshMissing")}) == [])
    expect("text3 as a WinUI fill passes",
           check_text3_uses({page: '<Ellipse Fill="{ThemeResource BrandText3Brush}" />'}) == [])
    css = LINUX_DATA + "mesh.css"
    expect("text3 in a GTK class fails", len(check_text3_uses({css: ".mesh-quiet {\n  color: @brand_text_3;\n}\n"})) == 1)
    expect("text3 in .mesh-missing passes",
           check_text3_uses({css: ".mesh-missing {\n  color: @brand_text_3;\n}\n"}) == [])


    # System backgrounds named in the Apple sources.
    mac_test = "func test() { srgb(.windowBackgroundColor); NSColor.alternatingContentBackgroundColors }"
    ios_test = "systemBackground secondarySystemGroupedBackground"
    base = {MAC_COLOUR_TEST: mac_test, IOS_COLOUR_TEST: ios_test}
    expect("tested system backgrounds pass",
           check_system_backgrounds({**base, swift: "Color(nsColor: .windowBackgroundColor)"}) == [])
    expect("an untested Mac system background fails",
           len(check_system_backgrounds({**base, swift: "Color(nsColor: .underPageBackgroundColor)"})) == 1)
    expect("an untested iOS system background fails",
           len(check_system_backgrounds({**base, swift: "Color(.tertiarySystemBackground)"})) == 1)
    expect("secondarySystemBackground is not systemBackground",
           len(check_system_backgrounds({**base, swift: "Color(.secondarySystemBackground)"})) == 1)
    expect("a missing colour test fails", len(check_system_backgrounds({swift: "x"})) == 2)

    mac_src = MAC_SRC + "P.swift"
    ios_src = APPLE_SRC + "NetworkCoreApp/V.swift"
    expect("tertiary in a Mac TableColumn fails", len(check_tertiary_uses({mac_src:
           "Table(rows) {\n TableColumn(\"a\") { r in\n  Text(r.x)\n   .foregroundStyle(.tertiary)\n }\n}"})) == 1)
    expect("tertiary in a Mac TableColumn closure with an if fails", len(check_tertiary_uses({mac_src:
           "TableColumn(\"a\") { r in\n if r.x {\n  Text(r.x)\n   .foregroundStyle(.tertiary)\n }\n}"})) == 1)
    expect("tertiary in a Mac List row fails", len(check_tertiary_uses({mac_src:
           "List(rows) { r in\n Text(r.x).foregroundStyle(.tertiary)\n}"})) == 1)
    expect("tertiary outside a Mac table passes", check_tertiary_uses({mac_src:
           "Table(rows) {\n TableColumn(\"a\") { r in\n  Text(r.x)\n }\n}\nvar p: some View {\n Text(\"-\")\n  .foregroundStyle(.tertiary)\n}"}) == [])
    expect("secondary in a Mac table passes", check_tertiary_uses({mac_src:
           "TableColumn(\"a\") { r in\n Text(r.x).foregroundStyle(.secondary)\n}"}) == [])
    expect("tertiaryLabelColor in a Mac table fails", len(check_tertiary_uses({mac_src:
           "TableColumn(\"a\") { r in\n Text(r.x).foregroundColor(Color(nsColor: .tertiaryLabelColor))\n}"})) == 1)
    for use in (".foregroundStyle(.tertiary)", "Color(.tertiaryLabel)", "UIColor.tertiaryLabel", ".foregroundStyle(.quaternary)",
                "Color(.quaternaryLabel)"):
        expect(f"iOS {use} fails", len(check_tertiary_uses({ios_src: f"Text(x).{use}"})) == 1)
    expect("iOS tertiarySystemBackground and a comment pass", check_tertiary_uses({ios_src:
           "Color(.tertiarySystemBackground)\n// .tertiary is not used\n.fill(.quaternarySystemFill)"}) == [])
    expect("tertiary outside the Apple sources is not scanned", check_tertiary_uses({"x/V.swift": ".tertiary"}) == [])
    print(f"ui_contrast self-test: {total - failed}/{total} passed")
    return 1 if failed else 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()
    sources, accents, system = load_repo(ROOT)
    errors, count = run(sources, accents, system)
    for error in errors:
        print(f"::error::ui_contrast: {error}")
    if errors:
        print(f"ui_contrast: {len(errors)} contrast failure(s) in {count} pairs; change the token or the colour used "
              "(docs/ui-ux.md, 颜色对比度)")
        return 1
    print(f"ui_contrast: {count} pairs pass on Apple, Android, Windows, Linux (light and dark)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

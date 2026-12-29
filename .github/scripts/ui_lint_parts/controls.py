"""Moved out of ui_lint.py unchanged, see the module docstring there."""

from __future__ import annotations

import json
import re
from pathlib import Path

from .rules import MAC_THEME, Rule, r
from .structure import bracket_after, call_end, containers, line_of, mask_swift, strip_comments


# U9-U12: system controls and text / icon sizes (alignment.md G1, G2, G9, G10)

# A checkbox is for an option submitted with a button, which lives in a dialog, a confirmation or a sheet: the name of
# the file says so. Everywhere else an instant setting is a switch.
FORM_FILE = re.compile(r"dialog|confirmation|sheet", re.I)
CHECKBOX_LINES = {
    ".swift": re.compile(r"\.toggleStyle\(\s*\.checkbox\s*\)"),
    ".kt": re.compile(r"\b(?:Checkbox|TriStateCheckbox)\s*\("),
}
CHECKBOX_MESSAGE = ("U9 native-switch checkbox outside a dialog, confirmation or sheet; a setting that takes effect "
                    "at once is the platform's switch (G1)")

# SettingsSection is the app's own wrapper around Section (AppModeViews.swift): rows in it are rows of a Section.
SWITCH_CONTAINERS = "GroupedForm|Form|List|SettingsSection|Section"
TOGGLE = re.compile(r"(?<![\w.])Toggle\s*\(")
MODIFIER = re.compile(r"\s*\.(\w+)")


def modifier_chain(masked: str, k: int) -> list[tuple[str, str]]:
    """(name, arguments) of the modifiers that follow the view ending at masked[k], in order."""
    chain = []
    while True:
        m = MODIFIER.match(masked, k)
        if not m:
            return chain
        k = m.end()
        opening = bracket_after(masked, k)
        args = ""
        if opening is not None:
            end = call_end(masked, opening)
            args = masked[opening:end]
            k = end
        chain.append((m.group(1), args))


def open_groups(masked: str, at: int) -> list[int]:
    """Positions of the ( and { groups that are still open at masked[at]: the views and calls around it."""
    stack: list[int] = []
    for k in range(at):
        if masked[k] in "({":
            stack.append(k)
        elif masked[k] in ")}" and stack:
            stack.pop()
    return stack


def swift_condition(condition: str, system: str = "macOS") -> bool:
    """Whether `#if condition` holds when the file is compiled for `system` ("macOS" or "iOS"). What it cannot tell (DEBUG, a compiler
    version, a platform it does not know) counts as true, so no code goes unread."""
    expr = re.sub(r"\bos\(\s*(\w+)\s*\)", lambda m: " True " if m.group(1) == system else " False ", condition)
    expr = re.sub(r"\bcanImport\(\s*(\w+)\s*\)", lambda m: " True " if m.group(1) == ("AppKit" if system == "macOS" else "UIKit") else " False ", expr)
    expr = re.sub(r"\b(?:compiler|swift)\([^)]*\)", " True ", expr)
    expr = re.sub(r"\b(?!True\b|False\b)[A-Za-z_]\w*(?:\([^()]*\))?", " True ", expr)
    expr = expr.replace("&&", " and ").replace("||", " or ")
    expr = re.sub(r"!(?!=)", " not ", expr)
    if not re.fullmatch(r"(?:\s|True|False|and|or|not|\(|\))*", expr):
        return True
    try:
        return bool(eval(expr, {"__builtins__": {}}, {}))
    except SyntaxError:
        return True


def macos_view(masked: str) -> str:
    """`swift_condition_view` for macOS."""
    return swift_condition_view(masked, "macOS")


def swift_condition_view(masked: str, system: str) -> str:
    """The masked source as the compiler of `system` sees it: the branches of #if / #elseif / #else that do not apply
    to it, and the directives themselves, are blanked (same length, so lines still match)."""
    out: list[str] = []
    stack: list[tuple[bool, bool]] = []  # (the enclosing branch is active, a branch of this #if was taken)
    active = True
    for line in masked.split("\n"):
        s = line.strip()
        if s.startswith("#if"):
            taken = swift_condition(s[3:], system)
            stack.append((active, taken))
            active = active and taken
        elif s.startswith("#elseif") and stack:
            parent, taken = stack[-1]
            holds = swift_condition(s[7:], system) and not taken
            stack[-1] = (parent, taken or holds)
            active = parent and holds
        elif s.startswith("#else") and stack:
            parent, taken = stack[-1]
            stack[-1] = (parent, True)
            active = parent and not taken
        elif s.startswith("#endif") and stack:
            active = stack.pop()[0]
        else:
            out.append(line if active else " " * len(line))
            continue
        out.append(" " * len(line))
    return "\n".join(out)


def mac_swift_files(root: Path, files: list[str]) -> set[str] | None:
    """Swift files compiled into the NetworkCoreMac target, read from apps/ios/project.yml; None when the target is
    not there, which is a finding, so a rename cannot switch U9 off."""
    spec = root / "apps/ios/project.yml"
    if not spec.exists():
        return None
    m = re.search(r"^  NetworkCoreMac:\n    type: application\n((?:    .*\n|[ \t]*\n)+)", spec.read_text(encoding="utf-8"), re.M)
    if not m:
        return None
    sources = ["apps/ios/" + p for p in re.findall(r"^\s*-\s*path:\s*(\S+)", m.group(1), re.M)]
    swift = [f for f in files if f.endswith(".swift")]
    return {f for f in swift if any(f == s or f.startswith(s + "/") for s in sources)}


def check_toggles(path: str, text: str, macos: bool) -> list[str]:
    """U9 for a Toggle that macOS would draw as a checkbox. A tint on a Toggle is U10 through check_accent."""
    masked = mask_swift(text)
    found: list[str] = []
    if not macos:
        return found
    view = macos_view(masked)
    holders = containers(view, SWITCH_CONTAINERS)
    for m in TOGGLE.finditer(view):
        styles = [args for name, args in modifier_chain(view, call_end(view, m.end() - 1)) if name == "toggleStyle"]
        if styles and any(".switch" in args or ".checkbox" in args for args in styles):
            continue  # a checkbox is judged by the name of the file
        if any(start < m.start() < end for start, end in holders):
            continue
        if any(name == "toggleStyle" and ".switch" in args
               for group in open_groups(view, m.start())
               for name, args in modifier_chain(view, call_end(view, group))):
            continue
        found.append(f"{path}:{line_of(text, m.start())}: U9 native-switch Toggle outside a Form, List or Section "
                     "without .toggleStyle(.switch); macOS draws a checkbox there (G1)")
    return found


XAML_TAG = re.compile(r"<([A-Za-z][\w:.]*)((?:\s+[\w:.]+\s*=\s*(?:\"[^\"]*\"|'[^']*'))*)\s*/?>")
XAML_ATTR = re.compile(r"([\w:.]+)\s*=\s*(?:\"([^\"]*)\"|'([^']*)')")
XAML_STYLE = re.compile(r"<Style\b([^>]*)>(.*?)</Style>", re.S)
XAML_SETTER = re.compile(r"<Setter\b[^>]*?\bProperty\s*=\s*\"(\w+)\"(?:[^>]*?\bValue\s*=\s*\"([^\"]*)\")?")
SYSTEM_CONTROLS = ("ToggleSwitch", "CheckBox", "RadioButton", "Slider")
OWN_LOOK = ("Template", "Foreground", "Background", "BorderBrush")
NUMBER = re.compile(r"\s*\d+(?:\.\d+)?\s*")
ICONS = ("FontIcon", "SymbolIcon")


def check_xaml(path: str, text: str) -> list[str]:
    """U9 for <CheckBox>, U10 for a system control with a look of its own, U11 / U12 for a literal size or family."""
    cleaned = re.sub(r"<!--.*?-->", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
    lines = text.splitlines()
    found: list[tuple[int, str]] = []

    def add(offset: int, message: str) -> None:
        found.append((cleaned.count("\n", 0, offset) + 1, message))

    for tag in XAML_TAG.finditer(cleaned):
        name = tag.group(1).split(":")[-1]
        base, _, prop = name.partition(".")
        if prop and base in SYSTEM_CONTROLS and prop in OWN_LOOK:
            add(tag.start(), f"U10 system-controls {base}.{prop}; the control is drawn by the system unchanged (G2)")
        if name == "CheckBox" and not FORM_FILE.search(Path(path).name):
            add(tag.start(), CHECKBOX_MESSAGE)
        for attr in XAML_ATTR.finditer(tag.group(2)):
            key = attr.group(1)
            value = attr.group(2) if attr.group(2) is not None else attr.group(3)
            at = tag.start(2) + attr.start()
            if name in SYSTEM_CONTROLS and key in OWN_LOOK:
                add(at, f"U10 system-controls {name} sets {key}; the control is drawn by the system unchanged (G2)")
            elif name in ICONS and key in ("FontSize", "Width", "Height") and NUMBER.fullmatch(value):
                add(at, f"U12 icon-size {name} {key}=\"{value}\"; use a BrandType*Size resource of BrandTokens.xaml (G9)")
            elif name not in ICONS and key == "FontSize" and NUMBER.fullmatch(value):
                add(at, f"U11 text-styles FontSize=\"{value}\"; use a text style or a BrandType*Size resource (G10)")
            elif key == "FontFamily" and name not in ICONS and not value.lstrip().startswith("{"):
                add(at, f"U11 text-styles FontFamily=\"{value}\"; use the BrandMonoFontFamily resource (G10)")
    for style in XAML_STYLE.finditer(cleaned):
        target = re.search(r"TargetType\s*=\s*\"(?:\w+:)?(\w+)\"", style.group(1))
        if not target:
            continue
        for setter in XAML_SETTER.finditer(style.group(2)):
            prop, value = setter.group(1), setter.group(2) or ""
            at = style.start(2) + setter.start()
            if target.group(1) in SYSTEM_CONTROLS and prop in OWN_LOOK:
                add(at, f"U10 system-controls style of {target.group(1)} sets {prop}; the control is drawn by the "
                        "system unchanged (G2)")
            elif target.group(1) in ICONS and prop in ("FontSize", "Width", "Height") and NUMBER.fullmatch(value):
                add(at, f"U12 icon-size style of {target.group(1)} sets {prop} to {value}; use a BrandType*Size resource (G9)")
            elif prop == "FontSize" and NUMBER.fullmatch(value):
                add(at, f"U11 text-styles style sets FontSize to {value}; use a BrandType*Size resource (G10)")
            elif prop == "FontFamily" and value and not value.startswith("{"):
                add(at, f"U11 text-styles style sets FontFamily to {value}; use the BrandMonoFontFamily resource (G10)")
    return [f"{path}:{number}: {message}\n    {lines[number - 1].strip()[:160]}" for number, message in sorted(found)]


CSS_CONTROL = re.compile(r"(?<![-\w])(?:switch|check|radio|scale)(?![-\w])")
CSS_LOOK = re.compile(r"(?<![-\w])(?:color|background(?:-[\w-]+)?|border(?:-[\w-]+)?|outline(?:-[\w-]+)?|box-shadow)\s*:")


def css_system_controls(text: str) -> list[tuple[int, str]]:
    """U10 for stylesheets: a rule on switch, check, radio or scale that sets a colour, a background or a border."""
    found = []
    for match in re.finditer(r"([^{}]+)\{([^{}]*)\}", text):
        selector, body = match.group(1), match.group(2)
        look = CSS_LOOK.search(body)
        if look and CSS_CONTROL.search(selector):
            line = text.count("\n", 0, match.start(2) + look.start()) + 1
            found.append((line, selector.strip().splitlines()[-1].strip()))
    return found


GTK_CHECK = re.compile(r"\bCheckButton::(?:new|with_label|with_mnemonic|builder)\b")


def gtk_checkboxes(text: str) -> list[int]:
    """Lines where a GTK CheckButton that is not a radio (no group) is made."""
    lines = []
    in_block = False
    cleaned = []
    for raw in text.splitlines():
        code, in_block = strip_comments(raw, ".rs", in_block)
        cleaned.append(code)
    body = "\n".join(cleaned)
    for m in GTK_CHECK.finditer(body):
        end = body.find(";", m.end())
        statement = body[m.start():end if end >= 0 else len(body)]
        if not re.search(r"\bgroup\(|\bset_group\(", statement):
            lines.append(body.count("\n", 0, m.start()) + 1)
    return lines


def check_controls(path: str, text: str) -> list[str]:
    """The file-level parts of U9-U12 that one line cannot decide, by file type."""
    suffix = Path(path).suffix
    lines = text.splitlines()
    found: list[tuple[int, str]] = []
    form_file = bool(FORM_FILE.search(Path(path).name))
    if suffix in CHECKBOX_LINES and not form_file:
        in_block = False
        for number, raw in enumerate(lines, 1):
            code, in_block = strip_comments(raw, suffix, in_block)
            if CHECKBOX_LINES[suffix].search(code):
                found.append((number, CHECKBOX_MESSAGE))
    elif suffix == ".rs" and not form_file:
        found.extend((number, CHECKBOX_MESSAGE) for number in gtk_checkboxes(text))
    elif suffix == ".css":
        cleaned = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
        found.extend((number, f"U10 system-controls {selector}: a colour, background or border on a system control; "
                              "GTK draws it from the theme (G2)") for number, selector in css_system_controls(cleaned))
    elif suffix == ".xaml":
        checked = check_xaml(path, text)
        if path in MAC_THEME:
            # The look's own dictionaries are where a system control gets its template and its colours (U19-U22 check them).
            checked = [f for f in checked if " U10 system-controls " not in f.split("\n", 1)[0]]
        return checked
    return [f"{path}:{number}: {message}\n    {lines[number - 1].strip()[:160]}" for number, message in sorted(found)]


# The one place each platform sets its accent colour, by exact path. Everything else takes the accent from the
# theme (G2); a tint on a container reaches every switch and button inside it.
# Each entry is (path, BrandTokens token). The Mac accent is drawn mostly as a fill under white text (default button,
# sidebar selection, switches), so it takes primaryFill; iOS uses it as a text and icon tint, so it takes primary.
ACCENT_ASSETS = (
    ("apps/ios/Sources/NetworkCoreApp/Resources/Assets.xcassets/AccentColor.colorset/Contents.json", "primary"),
    ("apps/ios/Sources/NetworkCoreMac/Resources/Assets.xcassets/AccentColor.colorset/Contents.json", "primaryFill"),
    ("apps/ios/Sources/NetworkCoreWidget/Assets.xcassets/AccentColor.colorset/Contents.json", "primary"),
)
ACCENT_THEME = (
    "apps/android-native/app/src/main/java/io/anixops/net/ui/theme/Theme.kt",
    "apps/windows-native/src/AnixOps.Net.App/Theme/BrandTokens.xaml",
    "apps/windows-native/src/AnixOps.Net.App/Theme/MacStyle.xaml",
    "apps/linux-native/data/brand-light.css",
    "apps/linux-native/data/brand-dark.css",
)

# The Apple app roots: each holds exactly one `tintColor =`, the brand colour on the UIKit window (BrandWindowTint).
# Only iOS: it has no system accent colour, so the scene root sets the brand one; a SwiftUI `.tint(` would recolour
# the switches, a window tintColor does not (a UISwitch's on-colour ignores it). The Mac follows the accent the
# user picks in System Settings; the AccentColor asset is the brand colour shown under the default (multicolour).
ACCENT_ROOTS = (
    "apps/ios/Sources/NetworkCoreAppHost/NetworkCoreAppMain.swift",
)
ACCENT_SWIFT = r("U10", r"(?<!\.regular)\.tint\(|\.accentColor\(",
                 "accent colour set on a view; a tint reaches every switch inside it. The brand accent is the window "
                 "tintColor set once in the iOS app root (NetworkCoreAppMain.swift; the Mac takes the system accent and "
                 "the AccentColor asset), and every view takes it (G2)")
ACCENT_TINTCOLOR = r("U10", r"\btintColor\s*=(?!=)",
                     "UIKit tintColor =; the brand accent is set once, on the window in the iOS app root "
                     "(NetworkCoreAppMain.swift), and every view takes it (G2)")
ACCENT_KOTLIN = (
    r("U10", r"\bMaterialTheme\(|\b(?:light|dark)ColorScheme\(|\bdynamic(?:Light|Dark)ColorScheme\(|\bcolorScheme\.copy\(",
      "accent colour set outside the app theme; AnixTheme in ui/theme/Theme.kt is the one place that builds the colour scheme (G2)"),
    r("U10", r"\b(?:Button|IconButton|Checkbox|RadioButton|Slider|SegmentedButton|FloatingActionButton)Defaults\.\w*[cC]olors\(|"
             r"\bButtonDefaults\.\w*ButtonColors\(",
      "custom control colours; the Material control takes the theme unchanged (G2)"),
)
ACCENT_XAML_KEY = re.compile(r"(?:SystemAccentColor\w*|AccentFill\w*|AccentText\w*|ToggleSwitch\w*|AccentButton\w*)")
ACCENT_CSS = r("U10", r"@define-color\s+accent\w*|(?<![-\w])accent(?:_bg|_fg)?_color\s*:|(?<![-\w])accent-color\s*:|"
                      r"\.accent(?![-\w])",
               "accent colour set outside the theme stylesheet; brand-light.css and brand-dark.css are the one place (G2)")
ACCENT_RUST = r("U10", r"@define-color\s+accent\w*|\.accent(?![-\w])|\badd_css_class\(\s*\"accent\"\s*\)",
                "accent colour set outside the theme stylesheet; brand-light.css and brand-dark.css are the one place (G2)")
ACCENT_CSHARP = r("U10", r"\bResources\[\s*\"(?:SystemAccentColor|AccentFill|AccentText|ToggleSwitch|AccentButton)\w*\"\s*\]\s*=",
                  "accent resource set in code; BrandTokens.xaml is the one theme dictionary (G2)")


def check_accent(path: str, text: str) -> list[str]:
    """U10 for an accent colour set below the app theme, on every platform. The theme definitions in ACCENT_THEME
    are the one place each platform sets it and are not read. The iOS app root in ACCENT_ROOTS may hold one
    UIKit `tintColor =` (the window tint); a second one there, or any in another file, is flagged. `.tint(` and
    `.accentColor(` are flagged everywhere, the root included."""
    if path in ACCENT_THEME:
        return []
    suffix = Path(path).suffix
    lines = text.splitlines()
    found: list[tuple[int, str]] = []
    rules: tuple[Rule, ...] = {".swift": (ACCENT_SWIFT, ACCENT_TINTCOLOR), ".kt": ACCENT_KOTLIN, ".rs": (ACCENT_RUST,),
                               ".cs": (ACCENT_CSHARP,), ".css": (ACCENT_CSS,)}.get(suffix, ())
    if suffix == ".xaml":
        cleaned = re.sub(r"<!--.*?-->", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
        for tag in XAML_TAG.finditer(cleaned):
            for attr in XAML_ATTR.finditer(tag.group(2)):
                value = attr.group(2) if attr.group(2) is not None else attr.group(3)
                if attr.group(1) in ("x:Key", "Key") and ACCENT_XAML_KEY.fullmatch(value.strip()):
                    line = cleaned.count("\n", 0, tag.start(2) + attr.start()) + 1
                    found.append((line, f"U10 system-controls accent resource {value.strip()}; BrandTokens.xaml is the one "
                                        "theme dictionary, a page or container takes the accent unchanged (G2)"))
    elif suffix == ".css":
        cleaned = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
        for number, raw in enumerate(cleaned.splitlines(), 1):
            for rule in rules:
                if rule.pattern.search(raw):
                    found.append((number, f"{rule.rule} system-controls {rule.message}"))
                    break
    elif rules:
        in_block = False
        for number, raw in enumerate(lines, 1):
            code, in_block = strip_comments(raw, suffix, in_block)
            for rule in rules:
                if rule.pattern.search(code):
                    found.append((number, f"{rule.rule} system-controls {rule.message}"))
                    break
    if path in ACCENT_ROOTS:
        own = sorted(n for n, m in found if "UIKit tintColor" in m)
        if own:
            found = [f for f in found if f[0] != own[0]]
    return [f"{path}:{number}: {message}\n    {lines[number - 1].strip()[:160]}" for number, message in sorted(found)]


def contrast_with_white(hex6: str) -> float:
    """WCAG contrast ratio of white against the sRGB colour RRGGBB."""
    def channel(i: int) -> float:
        v = int(hex6[i:i + 2], 16) / 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    luminance = 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
    return 1.05 / (luminance + 0.05)


def accent_assets(root: Path, files: list[str]) -> list[str]:
    """The Apple side of the one accent definition: each app target has the AccentColor colour set, in the light and
    dark colour of its brand token (primary, or primaryFill on the Mac, where it is a fill under white text), and
    project.yml names it as the accent of the target."""
    found = []
    tokens = (root / "apps/ios/Sources/NetworkCoreAppHost/BrandTokens.swift").read_text(encoding="utf-8")
    for path, token in ACCENT_ASSETS:
        primary = re.findall(rf"\b{token}:\s*Color\(hex:\s*0x([0-9A-Fa-f]{{6}})\)", tokens)
        if path not in files:
            found.append(f"{path}:1: U10 system-controls the AccentColor colour set is missing; every app target takes "
                         "its accent from it (G2)")
            continue
        try:
            entries = json.loads((root / path).read_text(encoding="utf-8"))["colors"]
            got = {}
            for entry in entries:
                dark = any(a.get("value") == "dark" for a in entry.get("appearances", []))
                c = entry["color"]["components"]
                got["dark" if dark else "light"] = "".join(c[k][2:].upper() for k in ("red", "green", "blue"))
        except (ValueError, KeyError, TypeError, IndexError):
            found.append(f"{path}:1: U10 system-controls the AccentColor colour set cannot be read; give it a light and "
                         "a dark entry with 0xNN components")
            continue
        if len(primary) >= 2 and got != {"light": primary[0].upper(), "dark": primary[1].upper()}:
            found.append(f"{path}:1: U10 system-controls AccentColor is {got}, the brand {token} in BrandTokens.swift is "
                         f"light {primary[0].upper()} dark {primary[1].upper()}; the two are one colour (G2)")
        if token == "primaryFill":
            for mode, value in got.items():
                ratio = contrast_with_white(value)
                if ratio < 4.5:
                    found.append(f"{path}:1: U10 system-controls white text on the Mac accent fill ({mode} {value}) is "
                                 f"{ratio:.2f}:1, below 4.5:1 (C-contrast)")
    spec = (root / "apps/ios/project.yml").read_text(encoding="utf-8")
    count = len(re.findall(r"^\s+ASSETCATALOG_COMPILER_GLOBAL_ACCENT_COLOR_NAME:\s*AccentColor\s*$", spec, re.M))
    if count < len(ACCENT_ASSETS):
        found.append(f"apps/ios/project.yml:1: U10 system-controls ASSETCATALOG_COMPILER_GLOBAL_ACCENT_COLOR_NAME: "
                     f"AccentColor is set for {count} targets, expected {len(ACCENT_ASSETS)} (app, Mac app, widget) (G2)")
    return found

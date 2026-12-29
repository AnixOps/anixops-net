"""Moved out of ui_lint.py unchanged, see the module docstring there."""

from __future__ import annotations

import importlib.util
import re
import subprocess
import sys
from pathlib import Path

from .ios_text import check_ios_secondary
from .rules import (
    CSS_COLOUR,
    DEFAULT_LOOKS,
    LITERAL_RADIUS,
    MAC_GUTTER,
    MAC_ROW_HEIGHT,
    MAC_STYLES,
    MAC_THEME,
    Scope,
    WIN_APP,
)
from .controls import (
    NUMBER,
    TOGGLE,
    XAML_ATTR,
    XAML_SETTER,
    XAML_STYLE,
    XAML_TAG,
    check_toggles,
    mac_swift_files,
    macos_view,
    modifier_chain,
)
from .structure import (
    SETTINGS_PAGES,
    call_end,
    check_lists,
    check_settings,
    css_disabled_fades,
    line_of,
    mask_swift,
    pushed_pages,
    strip_comments,
)


MAC_SOURCES = "apps/ios/Sources/NetworkCoreMac/"
MAC_SETTINGS_VIEW = MAC_SOURCES + "MacSettingsView.swift"


def check_mac_settings(texts: dict[str, str]) -> list[str]:
    """U13: the macOS app has a `Settings {` scene, and MacSettingsView.swift has no segmented picker and no numeric
    maxWidth cap. `texts` is every Swift source of the Mac app by path."""
    masked = {path: mask_swift(text) for path, text in texts.items() if path.startswith(MAC_SOURCES)}
    found = []
    if not any(re.search(r"(?<![\w.])Settings\s*\{", code) for code in masked.values()):
        found.append(f"{MAC_SOURCES}NetworkCoreMacApp.swift:1: U13 mac-settings: no `Settings {{ }}` scene in the macOS app; "
                     "settings are a window of their own opened with ⌘, (X6)")
    code = masked.get(MAC_SETTINGS_VIEW)
    if code is None:
        found.append(f"{MAC_SETTINGS_VIEW}:1: U13 mac-settings: file not found; update MAC_SETTINGS_VIEW in ui_lint.py")
        return found
    original = texts[MAC_SETTINGS_VIEW].splitlines()
    for pattern, message in (
        (r"\.pickerStyle\(\s*\.segmented\s*\)", "a segmented picker in the Settings window; one of many is a "
                                                   "pop-up button, `.pickerStyle(.menu)` (X6)"),
        (r"\.frame\(\s*maxWidth\s*:\s*\d", "a numeric `.frame(maxWidth:)` cap; the window has a fixed width and "
                                              "forms fill it (X2, X6)"),
        (r"\.buttonStyle\(\s*\.brand(?:Primary|Secondary)\w*\s*\)", "a brand-styled button in the Settings window; "
                                                                      "buttons there are system buttons, `.bordered` (G2)"),
    ):
        for m in re.finditer(pattern, code):
            number = code.count("\n", 0, m.start()) + 1
            found.append(f"{MAC_SETTINGS_VIEW}:{number}: U13 mac-settings: {message}\n    {original[number - 1].strip()[:160]}")
    return found


MAC_CAP = re.compile(r"\.frame\(\s*maxWidth\s*:\s*(\d+(?:\.\d+)?)")
EMPTY_STATE_MAX = 520


def check_mac_width(texts: dict[str, str]) -> list[str]:
    """U14: no numeric `.frame(maxWidth:)` in the macOS sources, except an empty-state text block of at most 520 whose
    line ends in `// empty-state`. `texts` is every Swift source by path."""
    found = []
    for path, text in texts.items():
        if not path.startswith(MAC_SOURCES):
            continue
        lines = text.splitlines()
        for m in MAC_CAP.finditer(mask_swift(text)):
            number = line_of(text, m.start())
            line = lines[number - 1]
            if float(m.group(1)) <= EMPTY_STATE_MAX and re.search(r"//\s*empty-state\s*$", line):
                continue
            found.append(f"{path}:{number}: U14 mac-width: a numeric `.frame(maxWidth:)` cap; content fills the window "
                         f"(X2). An empty-state text block of {EMPTY_STATE_MAX} or less is marked `// empty-state`\n"
                         f"    {line.strip()[:160]}")
    return found


PUSH = re.compile(r"(?<![\w.])NavigationLink\s*[({]|\.navigationDestination\s*\(")


def check_mac_push(texts: dict[str, str]) -> list[str]:
    """U15: no `NavigationLink` and no `navigationDestination` in the macOS sources (the sidebar selects by tag)."""
    found = []
    for path, text in texts.items():
        if not path.startswith(MAC_SOURCES):
            continue
        lines = text.splitlines()
        for m in PUSH.finditer(mask_swift(text)):
            number = line_of(text, m.start())
            found.append(f"{path}:{number}: U15 mac-push: the main window never pushes a page; select in the sidebar "
                         f"and show the detail in the inspector (X4)\n    {lines[number - 1].strip()[:160]}")
    return found

FORM_START = re.compile(r"(?<![\w.])(?:Grouped)?Form\b\s*(?=[({])")
FORM_OVERRIDE = {"contentMargins", "padding", "safeAreaPadding"}


def _balanced(text: str, start: int) -> int:
    """The index after the bracket group that opens at `start` (`(`, `{` or `[`), or -1 when it never closes."""
    pairs = {"(": ")", "{": "}", "[": "]"}
    stack = []
    for index in range(start, len(text)):
        char = text[index]
        if char in pairs:
            stack.append(pairs[char])
        elif stack and char == stack[-1]:
            stack.pop()
            if not stack:
                return index + 1
    return -1


def check_mac_form_inset(texts: dict[str, str]) -> list[str]:
    """U17: no `.contentMargins(`, `.padding(` or `.safeAreaPadding(` in the modifier chain right after a `Form { }` or
    `GroupedForm(...) { }` in the macOS sources. The chain is the run of `.name(...)` / `.name { }` modifiers after the
    form's closing brace."""
    found = []
    for path, text in texts.items():
        if not path.startswith(MAC_SOURCES):
            continue
        lines = text.splitlines()
        code = mask_swift(text)
        for m in FORM_START.finditer(code):
            pos = m.end()
            if code[pos] == "(":
                pos = _balanced(code, pos)
                if pos < 0:
                    continue
                while code[pos:pos + 1].isspace():
                    pos += 1
            if code[pos:pos + 1] != "{":
                continue
            pos = _balanced(code, pos)
            while pos > 0:
                chain = re.compile(r"\s*\.(\w+)").match(code, pos)
                if not chain:
                    break
                number = line_of(text, chain.start(1))
                if chain.group(1) in FORM_OVERRIDE:
                    found.append(f"{path}:{number}: U17 mac-form-inset: `.{chain.group(1)}` on a grouped form; the system "
                                 f"insets the form from its column, do not override it (G3)\n    {lines[number - 1].strip()[:160]}")
                pos = chain.end()
                while code[pos:pos + 1].isspace():
                    pos += 1
                if code[pos:pos + 1] in ("(", "{"):
                    pos = _balanced(code, pos)
                    # a trailing closure after the arguments
                    tail = re.compile(r"\s*\{").match(code, pos) if pos > 0 else None
                    if tail:
                        pos = _balanced(code, tail.end() - 1)
    return found


def check_mac_labels_hidden(texts: dict[str, str], mac: set[str] | None = None) -> list[str]:
    """U18: no `.labelsHidden()` in the modifier chain of a `Toggle`, in the Swift files the macOS app compiles (`mac`; the
    files under NetworkCoreMac when it is not given), as the macOS compiler sees them."""
    found = []
    for path, text in texts.items():
        if path not in mac if mac is not None else not path.startswith(MAC_SOURCES):
            continue
        lines = text.splitlines()
        view = macos_view(mask_swift(text))
        for m in TOGGLE.finditer(view):
            chain = modifier_chain(view, call_end(view, m.end() - 1))
            if any(name == "labelsHidden" for name, _ in chain):
                number = line_of(text, m.start())
                found.append(f"{path}:{number}: U18 mac-labels-hidden Toggle with `.labelsHidden()`; the accessibility audit "
                             "reports a Parent/Child mismatch with no element for it. Use `Toggle(\"\", isOn:)` with "
                             f"`.accessibilityLabel(...)`\n    {lines[number - 1].strip()[:160]}")
    return found


SWIPE = re.compile(r"\.swipeActions\b")
APP_HOST = "apps/ios/Sources/NetworkCoreAppHost/"


def check_mac_swipe(texts: dict[str, str]) -> list[str]:
    """U16: `.swipeActions` only where the macOS compiler does not see it (`#if os(iOS)`, `#if !os(macOS)`)."""
    found = []
    for path, text in texts.items():
        if not path.startswith(APP_HOST):
            continue
        lines = text.splitlines()
        for m in SWIPE.finditer(macos_view(mask_swift(text))):
            number = line_of(text, m.start())
            found.append(f"{path}:{number}: U16 mac-swipe: `.swipeActions` is compiled for macOS; wrap it in "
                         f"`#if os(iOS)` and give the Mac a `.contextMenu` (X9)\n    {lines[number - 1].strip()[:160]}")
    return found


def tracked(root: Path) -> list[str]:
    out = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], check=True, capture_output=True).stdout
    return [p for p in out.decode("utf-8").split("\0") if p]


def check_file(path: str, text: str, scope: Scope) -> list[str]:
    suffix = Path(path).suffix
    findings = []
    in_block = False
    for number, raw in enumerate(text.splitlines(), 1):
        code, in_block = strip_comments(raw, suffix, in_block)
        for rule in scope.rules:
            if rule.pattern.search(code):
                findings.append(f"{path}:{number}: {rule.rule} {rule.message}\n    {raw.strip()[:160]}")
                break
    if suffix == ".css":
        cleaned = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
        for number, selector in css_disabled_fades(cleaned):
            findings.append(f"{path}:{number}: U3 disabled state drawn by fading ({selector}); "
                            "use fill-1 behind label-3 text")
    return findings


def check_structure(root: Path, files: list[str]) -> list[str]:
    """U4 on the settings pages, U5 and U6 on every Apple Swift file."""
    swift = [p for p in files if p.startswith("apps/ios/Sources/") and p.endswith(".swift")]
    texts = {p: (root / p).read_text(encoding="utf-8") for p in swift}
    pages: set[str] = set()
    for text in texts.values():
        pages |= pushed_pages(mask_swift(text))
    findings = []
    for path, name in SETTINGS_PAGES:
        if path not in texts:
            findings.append(f"{path}:1: U4 settings-budget: file not found; update SETTINGS_PAGES in ui_lint.py")
            continue
        findings.extend(check_settings(path, texts[path], name))
    for path, text in texts.items():
        findings.extend(check_lists(path, text, pages))
    mac = mac_swift_files(root, files)
    if mac is None:
        findings.append("apps/ios/project.yml:1: U9 native-switch: the NetworkCoreMac target is not there; "
                        "update mac_swift_files in ui_lint.py")
        mac = set()
    for path, text in texts.items():
        findings.extend(check_toggles(path, text, path in mac))
    findings.extend(check_mac_settings(texts))
    findings.extend(check_mac_push(texts))
    findings.extend(check_mac_width(texts))
    findings.extend(check_mac_swipe(texts))
    findings.extend(check_mac_form_inset(texts))
    findings.extend(check_mac_labels_hidden(texts, mac))
    findings.extend(check_ios_secondary(texts))
    return findings




def left_inset(value: str | None) -> float:
    """The left inset a Margin or Padding attribute gives: its first number, MAC_GUTTER for a resource, 0 for none."""
    if value is None:
        return 0.0
    if value.lstrip().startswith("{"):
        return float(MAC_GUTTER)
    first = re.match(r"\s*(-?\d+(?:\.\d+)?)", value)
    return float(first.group(1)) if first else 0.0


CONTENT_ASSIGN = re.compile(r"\b(?:On|Off)Content\s*=\s*([^,;}\n]+)")


def check_mac_style(root: Path, files: list[str]) -> list[str]:
    """U19-U22: the macOS-like look of the Windows client is in place and nothing outside it draws a system control."""
    found: list[str] = []

    def read(path: str) -> str | None:
        return (root / path).read_text(encoding="utf-8") if path in files else None

    app = read(WIN_APP + "App.xaml")
    if app is None:
        return found
    tokens, mac = app.find("Theme/BrandTokens.xaml"), app.find("Theme/MacStyle.xaml")
    if tokens < 0 or mac < 0 or mac < tokens:
        found.append(WIN_APP + "App.xaml:1: U19 mac-style App.xaml must merge Theme/BrandTokens.xaml and then Theme/MacStyle.xaml")
    brand = read(WIN_APP + "Theme/BrandTokens.xaml") or ""
    if 'x:Key="HighContrast"' not in brand or "MacAccentBrush" not in brand:
        found.append(WIN_APP + "Theme/BrandTokens.xaml:1: U19 mac-style the Mac* brushes and their HighContrast dictionary are "
                     "generated here (design_tokens.py); the file is stale or the look was removed")
    for path in MAC_THEME:
        text = read(path)
        if text is None:
            found.append(f"{path}:1: U19 mac-style the file of the look is missing")
            continue
        if 'x:Key="HighContrast"' not in text:
            found.append(f"{path}:1: U19 mac-style no HighContrast theme dictionary: the look must give way to the system's colours")
        for key in MAC_STYLES.get(path, ()):
            if f'x:Key="{key}"' not in text:
                found.append(f"{path}:1: U19 mac-style the style {key} is missing")
    look = read(WIN_APP + "Theme/MacStyle.xaml") or ""
    if not re.search(r'<Style\s+TargetType="ToggleSwitch"\s+BasedOn="\{StaticResource MacSwitchStyle\}"', look):
        found.append(WIN_APP + "Theme/MacStyle.xaml:1: U19 mac-style no implicit ToggleSwitch style based on MacSwitchStyle: "
                     "a switch without a Style would be drawn with the system's On / Off text")
    switch = re.search(r'<Style x:Key="MacSwitchStyle".*?</Style>', look, re.S)
    if switch and re.search(r'x:Name="(?:On|Off)ContentPresenter"', switch.group(0)):
        found.append(WIN_APP + "Theme/MacStyle.xaml:1: U20 mac-switch the switch template shows On / Off content")

    for path in files:
        if (not path.startswith(WIN_APP) or not path.endswith((".xaml", ".cs")) or path in MAC_THEME
                or path.endswith("BrandTokens.xaml")):
            continue
        text = read(path)
        if text is None:
            continue
        lines = text.splitlines()

        def at(offset: int, message: str) -> None:
            number = text.count("\n", 0, offset) + 1
            found.append(f"{path}:{number}: {message}\n    {lines[number - 1].strip()[:160]}")

        if path.endswith(".xaml"):
            cleaned = re.sub(r"<!--.*?-->", lambda m: " " * len(m.group(0)), text, flags=re.S)
            for tag in XAML_TAG.finditer(cleaned):
                name = tag.group(1).split(":")[-1]
                attrs = {a.group(1): (a.group(2) if a.group(2) is not None else a.group(3))
                         for a in XAML_ATTR.finditer(tag.group(2))}
                if name == "ToggleSwitch":
                    for key in ("OnContent", "OffContent"):
                        if attrs.get(key, "").strip():
                            at(tag.start(), f"U20 mac-switch ToggleSwitch sets {key}; the switch has no On / Off words, "
                                            "its name is the Header or AutomationProperties.Name")
                    style = attrs.get("Style")
                    if style is not None and "MacSwitchStyle" not in style:
                        at(tag.start(), "U20 mac-switch ToggleSwitch with a style other than MacSwitchStyle")
                if name == "ControlTemplate":
                    at(tag.start(), "U21 mac-templates ControlTemplate outside Theme/Mac*.xaml; a system control is restyled in "
                                    "the look's dictionaries only")
                if attrs.get("CornerRadius") is not None and LITERAL_RADIUS.search(f'CornerRadius="{attrs["CornerRadius"]}"'):
                    at(tag.start(), "U22 mac-tokens literal CornerRadius; use a Mac*Radius resource of BrandTokens.xaml")
                if attrs.get("ui:UiGeometry.Role") == "page-content":
                    # The side gutter of the content: a resource counts as the token (MacGutter), a number as itself.
                    gutter = sum(left_inset(attrs.get(key)) for key in ("Margin", "Padding"))
                    if gutter < MAC_GUTTER:
                        at(tag.start(), f"U22 mac-tokens the page content is inset {gutter:g} px from the side, less than the "
                                        f"gutter of {MAC_GUTTER} px; use MacPageMargin or MacToolbarPadding of BrandTokens.xaml")
            for style in XAML_STYLE.finditer(cleaned):
                if "ListViewItem" not in style.group(1):
                    continue
                for setter in XAML_SETTER.finditer(style.group(2)):
                    if (setter.group(1) in ("MinHeight", "Height") and NUMBER.fullmatch(setter.group(2) or "")
                            and float(setter.group(2)) < MAC_ROW_HEIGHT):
                        at(style.start(2) + setter.start(), f"U22 mac-tokens a table row lower than {MAC_ROW_HEIGHT} px; "
                                                            "use MacTableRowStyle (MacTableRowHeight)")
            for m in DEFAULT_LOOKS.finditer(cleaned):
                at(m.start(), "U21 mac-templates the system's default look of a control; use the look's style or the implicit one")
        elif path.endswith(".cs"):
            code = "\n".join(strip_comments(raw, ".cs", False)[0] for raw in lines)
            for m in CONTENT_ASSIGN.finditer(code):
                value = m.group(1).strip()
                if value not in ("string.Empty", '""', "String.Empty"):
                    at(m.start(), "U20 mac-switch OnContent / OffContent set to words; the switch has no On / Off words")
            for m in re.finditer(r"\.Template\s*=(?!=)|\bControlTemplate\b|\bXamlReader\b", code):
                at(m.start(), "U21 mac-templates a template made in code; a system control is restyled in Theme/Mac*.xaml only")
            for m in DEFAULT_LOOKS.finditer(code):
                at(m.start(), "U21 mac-templates the system's default look of a control; use the look's style or the implicit one")
    return found


TIGHT_STYLE = re.compile(r"<Style\b([^>]*?)(?:/>|>(.*?)</Style>)", re.S)


def check_tight_wrap(root: Path, files: list[str]) -> list[str]:
    """U23: a Windows TextBlock that wraps must not use TextLineBounds="Tight" (set on it or by its style)."""
    found: list[str] = []
    xamls = {p: (root / p).read_text(encoding="utf-8") for p in files if p.startswith(WIN_APP) and p.endswith(".xaml")}
    cleaned = {p: re.sub(r"<!--.*?-->", lambda m: re.sub(r"[^\n]", " ", m.group(0)), t, flags=re.S) for p, t in xamls.items()}
    styles: dict[str, tuple[str | None, dict[str, str]]] = {}
    for text in cleaned.values():
        for style in TIGHT_STYLE.finditer(text):
            head = {a.group(1): (a.group(2) if a.group(2) is not None else a.group(3)) for a in XAML_ATTR.finditer(style.group(1))}
            if "x:Key" in head:
                based = re.search(r"StaticResource\s+(\w+)", head.get("BasedOn", ""))
                setters = {s.group(1): s.group(2) or "" for s in XAML_SETTER.finditer((style.group(2) or ""))}
                styles[head["x:Key"]] = (based.group(1) if based else None, setters)

    def resolved(key: str | None) -> dict[str, str]:
        chain: list[dict[str, str]] = []
        seen: set[str] = set()
        while key and key in styles and key not in seen:
            seen.add(key)
            chain.append(styles[key][1])
            key = styles[key][0]
        out: dict[str, str] = {}
        for setters in reversed(chain):
            out.update(setters)
        return out

    def wraps(props: dict[str, str]) -> bool:
        lines = props.get("MaxLines", "")
        return props.get("TextWrapping", "NoWrap") in ("Wrap", "WrapWholeWords") or (NUMBER.fullmatch(lines) is not None and float(lines) > 1)

    for path, text in cleaned.items():
        lines = xamls[path].splitlines()

        def at(offset: int, message: str) -> None:
            number = text.count("\n", 0, offset) + 1
            found.append(f"{path}:{number}: {message}\n    {lines[number - 1].strip()[:160]}")

        for style in TIGHT_STYLE.finditer(text):
            setters = {s.group(1): s.group(2) or "" for s in XAML_SETTER.finditer((style.group(2) or ""))}
            head = style.group(1)
            if "TextBlock" in head and setters.get("TextLineBounds") == "Tight" and wraps(setters):
                at(style.start(), "U23 tight-wrap a style that sets TextLineBounds Tight and wraps; the lines of a wrapped text are drawn "
                                  "over each other. Use Full, or one line with TextTrimming")
        for tag in XAML_TAG.finditer(text):
            if tag.group(1).split(":")[-1] != "TextBlock":
                continue
            attrs = {a.group(1): (a.group(2) if a.group(2) is not None else a.group(3)) for a in XAML_ATTR.finditer(tag.group(2))}
            ref = re.search(r"StaticResource\s+(\w+)", attrs.get("Style", ""))
            props = {**resolved(ref.group(1) if ref else None), **{k: v for k, v in attrs.items() if k in ("TextLineBounds", "TextWrapping", "MaxLines")}}
            if props.get("TextLineBounds") == "Tight" and wraps(props):
                at(tag.start(), "U23 tight-wrap a TextBlock that wraps with TextLineBounds Tight (its own or its style's): Tight cuts each "
                                "line box at the baseline, so the second line is drawn over the first. Use TextLineBounds=\"Full\", "
                                "or one line with TextTrimming")
    return found


# UL1 / UL2: the macOS-like style of the native Linux window. The one table of numbers is LINUX_METRICS in
# design_tokens.py, which generates the style into the two theme stylesheets; this reads the generated files back.
LINUX_THEMES = ("apps/linux-native/data/brand-light.css", "apps/linux-native/data/brand-dark.css")
LINUX_STYLE_MARK = "macOS-like control style"
LINUX_THEME_LOADER = "apps/linux-native/src/window.rs"


def design_tokens_module():
    """design_tokens.py (standard library only), loaded for its LINUX_METRICS and LINUX_REQUIRED_SELECTORS."""
    spec = importlib.util.spec_from_file_location("design_tokens", Path(__file__).resolve().parents[1] / "design_tokens.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def css_rules(text: str) -> dict[str, str]:
    """Selector -> the declarations of every rule that names it (a rule with several selectors counts for each)."""
    cleaned = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    rules: dict[str, str] = {}
    for match in re.finditer(r"([^{}]+)\{([^{}]*)\}", cleaned):
        for selector in match.group(1).split(","):
            key = " ".join(selector.split())
            if key:
                rules[key] = rules.get(key, "") + match.group(2)
    return rules


def css_px(body: str, prop: str) -> int | None:
    found = re.search(rf"(?<![-\w]){re.escape(prop)}\s*:\s*(-?\d+)px", body)
    return int(found.group(1)) if found else None


def css_padding(body: str) -> tuple[int, int]:
    """(vertical, horizontal) padding of a rule, from `padding: V` or `padding: V H`."""
    found = re.search(r"(?<![-\w])padding\s*:\s*(\d+)(?:px)?(?:\s+(\d+)(?:px)?)?\s*[;}]", body)
    if not found:
        return 0, 0
    vertical = int(found.group(1))
    return vertical, int(found.group(2)) if found.group(2) is not None else vertical


def css_outer(body: str, axis: str) -> int | None:
    """The size a box is drawn at: its min-height / min-width plus padding and border on both sides. A border on
    one side only (the hairline above the status bar) counts once, and only for the height."""
    inner = css_px(body, "min-height" if axis == "y" else "min-width")
    if inner is None:
        return None
    pad = css_padding(body)[0 if axis == "y" else 1]
    both = re.search(r"(?<![-\w])border\s*:\s*(\d+)px", body)
    one = re.search(r"(?<![-\w])border-(?:top|bottom)\s*:\s*(\d+)px", body)
    border = 2 * int(both.group(1)) if both else (int(one.group(1)) if one and axis == "y" else 0)
    return inner + 2 * pad + border


def check_linux_theme(path: str, text: str, metrics: dict, required: tuple[str, ...]) -> list[str]:
    """UL1 for one generated theme stylesheet."""
    if LINUX_STYLE_MARK not in text:
        return [f"{path}:1: UL1 linux-theme the macOS-like control style is not in the stylesheet; "
                "run python3 .github/scripts/design_tokens.py (LINUX_METRICS, gtk_style)"]
    rules = css_rules(text)
    found: list[str] = []

    def bad(message: str) -> None:
        found.append(f"{path}:1: UL1 linux-theme {message}")

    for selector in required:
        if selector not in rules:
            bad(f"no rule for `{selector}`")
    m = metrics

    def expect(selector: str, axis: str, wanted: int, what: str) -> None:
        body = rules.get(selector)
        if body is None:
            return
        got = css_outer(body, axis)
        if got != wanted:
            bad(f"{what}: `{selector}` is {got} px {'high' if axis == 'y' else 'wide'}, expected {wanted} (LINUX_METRICS)")

    def radius(selector: str, wanted: int, what: str) -> None:
        body = rules.get(selector)
        if body is not None and css_px(body, "border-radius") != wanted:
            bad(f"{what}: `{selector}` has radius {css_px(body, 'border-radius')}, expected {wanted}")

    expect("switch", "x", m["switch_width"], "switch")
    expect("switch", "y", m["switch_height"], "switch")
    radius("switch", m["switch_height"] // 2, "switch")
    slider = rules.get("switch slider", "")
    if css_px(slider, "min-width") != m["switch_knob"] or css_px(slider, "min-height") != m["switch_knob"]:
        bad(f"switch: the knob is not {m['switch_knob']} px")
    if "@brand_on_primary" not in slider:
        bad("switch: the knob is not white (@brand_on_primary)")
    if "@accent_bg_color" not in rules.get("switch:checked", ""):
        bad("switch: the on state is not the accent (@accent_bg_color)")
    expect("button", "y", m["button_height"], "push button")
    radius("button", m["button_radius"], "push button")
    if "@accent_bg_color" not in rules.get("button.suggested-action", ""):
        bad("push button: the main action is not the accent (@accent_bg_color)")
    expect("entry", "y", m["entry_height"], "text field")
    expect("searchentry", "y", m["search_height"], "search field")
    radius("searchentry", m["search_radius"], "search field")
    expect(".navigation-sidebar > row", "y", m["sidebar_row_height"], "sidebar row")
    radius(".navigation-sidebar > row", m["sidebar_row_radius"], "sidebar row")
    if "@accent_bg_color" not in rules.get(".navigation-sidebar > row:selected", ""):
        bad("sidebar row: the chosen row is not an accent pill (@accent_bg_color)")
    expect("listview.anx-table > row", "y", m["table_row_height"], "table row")
    radius("listview.anx-table > row", m["table_row_radius"], "table row")
    if "@accent_bg_color" not in rules.get("listview.anx-table > row:selected", ""):
        bad("table row: the chosen row is not an accent pill (@accent_bg_color)")
    body = rules.get(".boxed-list > row")
    if body is not None and css_px(body, "min-height") != m["form_row_height"]:
        bad(f"grouped section row: `.boxed-list > row` is not at least {m['form_row_height']} px high")
    radius(".boxed-list", m["form_radius"], "grouped section")
    expect("headerbar", "y", m["header_height"], "header bar")
    if css_px(rules.get("windowtitle .title", ""), "font-size") != m["title_size"]:
        bad(f"header bar: the title is not {m['title_size']} px")
    if css_px(rules.get("windowtitle .subtitle", ""), "font-size") != m["subtitle_size"]:
        bad(f"header bar: the subtitle is not {m['subtitle_size']} px")
    expect(".anx-statusbar", "y", m["status_bar_height"], "status bar")
    expect(".anx-connect", "y", m["connect_area_height"], "connection area")
    style = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group(0).count("\n"), text[text.index(LINUX_STYLE_MARK):], flags=re.S)
    for number, line in enumerate(style.splitlines(), 1):
        if re.search(CSS_COLOUR, line):
            bad(f"a colour is written in the style (line {number} after its start); use a palette name (@brand_*, @accent_*)")
            break
    return found


LINUX_PROVIDER = re.compile(r"\bCssProvider\b|\.load_from_(?:string|data|path|resource)\(|\bstyle_context_add_provider")
LINUX_SWITCH_SIZE = re.compile(r"\b\w*[sS]witch\w*\s*\.\s*set_(?:size|width|height)_request\(")


def check_linux_sources(path: str, text: str) -> list[str]:
    """UL2 for one Rust source of the Linux window."""
    if not (path.startswith("apps/linux-native/src/") and path.endswith(".rs")):
        return []
    found = []
    in_block = False
    for number, raw in enumerate(text.splitlines(), 1):
        code, in_block = strip_comments(raw, ".rs", in_block)
        if path != LINUX_THEME_LOADER and LINUX_PROVIDER.search(code):
            found.append(f"{path}:{number}: UL2 linux-visuals a style provider outside window.rs; the look comes from "
                         f"the generated theme (brand-*.css, design_tokens.py)\n    {raw.strip()[:160]}")
        if LINUX_SWITCH_SIZE.search(code):
            found.append(f"{path}:{number}: UL2 linux-visuals a size set on a switch in code; the theme sizes the switch "
                         f"(38 x 22, LINUX_METRICS)\n    {raw.strip()[:160]}")
    return found


def check_linux(root: Path, files: list[str]) -> list[str]:
    tokens = design_tokens_module()
    findings: list[str] = []
    for path in LINUX_THEMES:
        if path not in files:
            findings.append(f"{path}:1: UL1 linux-theme the theme stylesheet is missing")
            continue
        findings.extend(check_linux_theme(path, (root / path).read_text(encoding="utf-8"), tokens.LINUX_METRICS,
                                          tokens.LINUX_REQUIRED_SELECTORS))
    for path in files:
        if path.startswith("apps/linux-native/src/") and path.endswith(".rs"):
            findings.extend(check_linux_sources(path, (root / path).read_text(encoding="utf-8")))
    return findings

#!/usr/bin/env python3
"""Fail when interface code picks its own colours instead of AnixOps Design tokens (docs/ui-ux.md, "自动检查").

    python3 .github/scripts/ui_lint.py            # check every platform's interface sources
    python3 .github/scripts/ui_lint.py --self-test

Colours reach the interface only through the generated token files (.github/scripts/design_tokens.py): the
Swift `brand.*` / `Brand.*` palette, BrandTokens.kt, BrandTokens.xaml and the GTK
brand-*.css. Every pair of those tokens is checked for contrast in AnixOps Design (guidelines/color.md), so a
colour written anywhere else is a colour nobody checked, in one theme at least. Six rules, the first three about
colour on every platform, the next three about the structure of the SwiftUI screens (Apple has no cheap runtime
harness, so what the other platforms measure by running the page is read from the source here), two about the words
in every platform's string tables, and four about the system controls and the text and icon sizes (alignment.md
G1, G2, G9, G10), read from the source on every platform:

  U1 colour-literal   a colour written in the code: hex, rgb(), Color(red:), Color.orange, Color(0xFF...), "#AARRGGBB"
  U2 derived-colour   a token made lighter or mixed: `.opacity()` on a colour, color-mix(), .copy(alpha = ...).
                      The tints the interface needs exist as tokens: accent-soft, success-soft, warning-soft,
                      danger-soft, fill-1/2/3, label-2/3, separator.
  U3 disabled-opacity a disabled control drawn by fading it. Faded accent reads as a grey-blue block in dark mode
                      and the text drops below 3:1. Disabled is fill-1 behind label-3 text (actions.md H10).
  U4 settings-budget  the first screen of SettingsView (iOS), the `Form` only, has more
                      than 8 sections or 16 rows (density.md N25). Advanced and privacy items live on sub-pages.
                      A section view the composite table below does not know fails, so none is left uncounted.
  U5 fold-user-lists  a ForEach over a list the user adds (plugins, scripts, Wi-Fi rules, rules, hosts, mappings,
                      redirects) inside a Form / List / Section shows every row. Fold it with .prefix(n) or a
                      shown / visible slice, or put it on a pushed page that is the list (N26).
  U6 master-switch    a Toggle in the same Section as such a ForEach: the master switch is a row among the items
                      instead of its own section above them (N27). A Toggle inside the ForEach rows is per item.
  U7 formal-copy      a string a user sees, in any of the three languages, uses second person, a colloquial word or
                      particle, a contraction, a filler or an exclamation mark (voice-and-tone.md W1-W3). The word
                      list is formal-copy.json, a byte-identical copy of AnixOps Design guidelines/formal-copy.json.
  U8 no-explanation   such a string explains instead of stating: an explanatory connective (because, so that,
                      这样, 以便 ... W5) or more than two sentences (W6). Cut the reason and the mechanism (W4).

  U9 native-switch    a setting that takes effect at once drawn as anything but the platform's switch: a SwiftUI `Toggle`
                      compiled into the macOS app that is not in a Form / List / Section / GroupedForm and has no
                      `.toggleStyle(.switch)` on itself or an ancestor (macOS draws a checkbox there); a checkbox
                      (`.toggleStyle(.checkbox)`, Compose `Checkbox`, XAML `<CheckBox>`, GTK `CheckButton` that is not a
                      radio) in a file whose name has no Dialog, Confirmation or Sheet in it (G1: a checkbox is for
                      an option submitted with a button).
  U10 system-controls a switch, checkbox, radio or slider that is not drawn by the system: a custom `ToggleStyle`,
                      `.tint(` on a `Toggle`, `SwitchDefaults.colors(`, a XAML ToggleSwitch / CheckBox / RadioButton /
                      Slider with its own Template, Foreground, Background or BorderBrush, a GTK CSS rule on switch /
                      check / radio / scale with a colour, a background or a border (G2). Also an accent colour set
                      below the app theme, on any view of any platform: SwiftUI `.tint(` and `.accentColor(`,
                      Compose `MaterialTheme(` / `colorScheme.copy(` / `lightColorScheme(` outside Theme.kt and the
                      `*Defaults.*Colors(` of a control, XAML `SystemAccentColor*`, `ToggleSwitch*` and `AccentButton*`
                      resources outside Theme/BrandTokens.xaml, GTK `accent_*` colours and `.accent` outside
                      brand-light.css / brand-dark.css. The brand accent is set once per platform (ACCENT_THEME below);
                      on Apple that is the AccentColor colour set, plus on iOS one UIKit `tintColor =` on the window in
                      the app root (ACCENT_ROOTS; switches stay the system green, so `.tint(` is flagged even there,
                      and `tintColor =` in any other Swift file); the Mac follows the system accent.
  U11 text-styles     a point size or font family written in the code: Swift `.system(size:` and `Font.custom(`,
                      Compose `N.sp`, `fontSize =`, `FontFamily(` and `FontFamily.Monospace` and the like, XAML and C# literal `FontSize` and
                      `FontFamily`, GTK CSS `font-size` and `font-family` (G10). Text takes the platform's text styles
                      and the type tokens (BrandFont, BrandType, BrandTypeBodySize ..., BrandMonoFontFamily); the
                      token files are the only place a size or a family is written.
  U12 icon-size       a XAML `FontIcon` / `SymbolIcon` with a literal FontSize, Width or Height (G9): the icon takes the
                      size of the type token of the text next to it (BrandTypeBodySize, BrandTypeCaptionSize ...).
  UL1 linux-theme     the macOS-like style of the native Linux window (docs/ui-ux.md, "Linux 原生：macOS 式样") is missing or
                      has the wrong size in apps/linux-native/data/brand-light.css or brand-dark.css: a rule of
                      LINUX_REQUIRED_SELECTORS (design_tokens.py) is absent, the capsule switch is not 38 x 22 with an
                      18 px white knob and the accent when on, a push button is not 24 high, the sidebar row not 28, the
                      table row not 26, the boxed list not radius 10 with rows of at least 34, the header bar not 52 with
                      a 15 / 11 title and subtitle, the search field not a 28 high capsule, the status bar not 24, or a
                      colour is written in it instead of a palette name. The numbers are LINUX_METRICS in design_tokens.py.
  UL2 linux-visuals   the Linux window's visuals come from the generated theme only: a `CssProvider` or `load_from_string`
                      / `load_from_data` outside window.rs (the one place the theme is loaded), or a size set on a
                      switch in code (`switch.set_size_request(`), which the theme sizes (docs/ui-ux.md, Linux).
  U13 mac-settings    the macOS Settings is not its own window (macos-structure.md X6, X2): no `Settings {` scene in
                      apps/ios/Sources/NetworkCoreMac, a `.pickerStyle(.segmented)` in MacSettingsView.swift (one of many
                      is a pop-up button), a `.frame(maxWidth: <number>)` there (the window is fixed in width, the
                      content is never capped and centred), or a `.buttonStyle(.brandPrimary / .brandSecondary)` there (G2: a
                      button in the Settings window is a system button). A `.tint(` there is U10.

  U14 mac-width       a numeric `.frame(maxWidth:)` in the macOS main window (macos-structure.md X2): content is never capped and
                      centred. Only an empty-state text block may be capped, at 520 or less, and says so with a trailing
                      `// empty-state` comment. Checked by `check_mac_width`.
  U15 mac-push        `NavigationLink` or `navigationDestination` in the macOS sources (X4): the main window never pushes
                      a page; the sidebar selects by tag, detail lives in the inspector.
  U16 mac-swipe       `.swipeActions` that the macOS compiler sees in apps/ios/Sources/NetworkCoreAppHost (X9): it belongs
                      inside `#if os(iOS)` with a `.contextMenu` for the Mac. Checked by `check_mac_swipe`.
  U17 mac-form-inset  `.contentMargins(`, `.padding(` or `.safeAreaPadding(` applied directly to a `Form` or `GroupedForm` in
                      apps/ios/Sources/NetworkCoreMac: the system lays a grouped form out and insets it from its column, so
                      the inset is not overridden by hand (alignment.md G3). Checked by `check_mac_form_inset`.
  U18 mac-labels-hidden  `.labelsHidden()` in the modifier chain of a `Toggle` in the Swift files the macOS app compiles: the
                      accessibility audit reports a "Parent/Child mismatch" with no element for every switch drawn with its
                      label hidden (reproduced in a bare SwiftUI app, issue #377). Write `Toggle("", isOn:)` with
                      `.accessibilityLabel(...)` instead. Checked by `check_mac_labels_hidden`.

  U19 mac-style       the macOS-like look of the Windows client (docs/ui-ux.md, "Windows / Linux 的 macOS 风格"; user decision
                      2026-12-06) is in place: App.xaml merges Theme/BrandTokens.xaml and then Theme/MacStyle.xaml; MacStyle.xaml,
                      MacSidebar.xaml and MacTable.xaml each have a HighContrast theme dictionary, and BrandTokens.xaml has the
                      Mac* brushes of it; MacStyle.xaml defines the styles of MAC_STYLES (the capsule switch, the push, accent
                      and tool buttons, the text box, search box, pop-up button, segmented control, form, toolbar, status bar,
                      inspector, text styles) and an implicit ToggleSwitch style, and MacTable.xaml the table row.
  U20 mac-switch      a Windows switch with words or a look of its own: a XAML ToggleSwitch with a non-empty OnContent / OffContent
                      or a Style other than MacSwitchStyle, a C# OnContent / OffContent that is not string.Empty or "", and a
                      MacSwitchStyle template that has an OnContentPresenter or OffContentPresenter (no default "On" / "Off"
                      text; the state is announced by the system). This replaces the platform-default switch look for Windows only:
                      U9 and U10 stay as they are on Apple, Android and Linux.
  U21 mac-templates   a ControlTemplate or `.Template =` of a system control outside Theme/Mac*.xaml, or the system's own default
                      style of a control the look restyles (DefaultToggleSwitchStyle, DefaultTextBoxStyle, DefaultComboBoxStyle,
                      DefaultAutoSuggestBoxStyle, DefaultRadioButtonsStyle): a page uses the look's style, or the implicit one.
  U22 mac-tokens      a literal radius, a low row or a narrow gutter in a Windows page: `CornerRadius="N"` (N other than 0), a literal
                      MinHeight or Height under 26 in the style of a ListViewItem, an element with the geometry role page-content
                      inset from the side by less than 24 (Margin plus Padding; a resource counts as the token). Radii, row
                      heights and gutters are Mac* resources of BrandTokens.xaml.
  U23 tight-wrap      a Windows TextBlock that wraps and is laid out with `TextLineBounds="Tight"`: TextWrapping Wrap or
                      WrapWholeWords, or MaxLines above 1, with Tight set on the element or by its style (BasedOn followed). Tight
                      cuts each line box at the baseline, so the second line of a wrapped text is drawn over the first (the
                      subscription row of PR 509); the screenshot checks compare different elements and miss it. A style
                      that sets both is reported too. Use Full, or one line with TextTrimming. Checked by `check_tight_wrap`.

U7 and U8 read the string tables, not the code: Localizable.xcstrings and InfoPlist.xcstrings (Apple), i18n-en.ts and
i18n-zh-hant.ts with their Chinese keys (desktop), values*/strings.xml (Android) and client-strings catalogue.json
(Windows and Linux native). Placeholders (%@, %1$s, {name}) are removed before the words are matched.

There is no allow list and no inline marker: a string that needs an exception is rewritten; a colour the tokens do not have is added to AnixOps Design and
apps/ios/Design/tokens.json first, then used by name.

Standard library only.
"""

from __future__ import annotations

import importlib.util
import json
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

HUES = r"(?:red|green|blue|orange|yellow|purple|pink|teal|mint|cyan|indigo|brown|gray|grey|white|black)"
KOTLIN_HUES = r"(?:Red|Green|Blue|Yellow|Cyan|Magenta|Gray|LightGray|DarkGray|White|Black)"
DISABLED_WORDS = r"(?:isEnabled|enabled|disabled|isDisabled|canSubmit|canImport|canSave)"


@dataclass(frozen=True)
class Rule:
    rule: str
    pattern: re.Pattern[str]
    message: str


@dataclass(frozen=True)
class Scope:
    """One platform's interface sources: which files, which generated token files to skip, which rules."""

    name: str
    roots: tuple[str, ...]
    suffixes: tuple[str, ...]
    skip: tuple[str, ...]
    rules: tuple[Rule, ...]


def r(rule: str, pattern: str, message: str) -> Rule:
    return Rule(rule, re.compile(pattern), message)


SWIFT = (
    r("U1", r"\b(?:Color|UIColor|NSColor)\(\s*(?:red|white|hue|\.sRGB|\.displayP3|calibratedRed|srgbRed|displayP3Red|calibratedWhite|hex)\b|#colorLiteral",
      "colour literal; use a brand.* token"),
    r("U1", rf"\b(?:Color|UIColor|NSColor)\.(?:{HUES}|system\w+|light\w+|dark\w+)\b",
      "system colour; use a brand.* token (Color.clear and .primary/.secondary styles are fine)"),
    r("U1", rf"(?:foregroundStyle|foregroundColor|tint|fill|stroke|strokeBorder|background|color:|shadow\(color:)\s*\(?\s*\.{HUES}\b",
      "system colour; use a brand.* token"),
    r("U2", rf"(?:\b(?:[bB]rand|Color)\.\w+|\.{HUES}|\b\w*(?:[cC]olor|[tT]int)\w*\)?)\.opacity\(",
      "colour made lighter with .opacity(); use a tint token (soft, fill-1/2/3, text2/text3, border)"),
    r("U2", r"\([^()]*\b(?:brand|Brand|tint|color|Color)\b[^()]*\)\.opacity\(",
      "colour made lighter with .opacity(); use a tint token (soft, fill-1/2/3, text2/text3, border)"),
    r("U3", rf"\.opacity\(\s*!?\s*(?:[\w.]+\.)?{DISABLED_WORDS}\s*\?",
      "disabled state drawn by fading; use raised (fill-1) behind text3 (label-3)"),
    r("U10", r"\b(?:struct|class|enum)\s+\w+\s*:[^{]*\bToggleStyle\b|\bSwitchToggleStyle\(\s*tint\b",
      "custom switch style; the system switch is drawn unchanged (G2)"),
    r("U11", r"\.system\(\s*size\s*:",
      "point size written in code; use a text style (.body, .footnote ...) or BrandFont.*, or resize the symbol with its tile (G10)"),
    r("U11", r"\bFont\.custom\(|\.font\(\s*\.custom\(", "custom font; use the system font through a text style or BrandFont.* (G10)"),
)

CSS_COLOUR = r"#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?)\(|(?<![-\w])(?:white|black)\b(?![-\w])"
CSS = (
    r("U1", CSS_COLOUR, "colour literal; use a token variable from the generated GTK styles"),
    r("U2", r"\bcolor-mix\(|\balpha\(|\bmix\(", "derived colour; use a tint token (fill-1/2/3, *-soft, label-2/3, separator)"),
    r("U11", r"(?<![-\w])font(?:-size|-family)?\s*:", "font size or family written in a stylesheet; the text styles of the toolkit are the only source (G10)"),
)
KOTLIN = (
    r("U1", rf"\bColor\(\s*0x|\bColor\.(?:{KOTLIN_HUES})\b|\bColor\(\s*(?:red|0\.\d|\d+\s*,)", "colour literal; use a BrandTokens / MaterialTheme colour"),
    r("U2", r"\.copy\(\s*alpha\s*=", "colour made lighter with copy(alpha); use a tint token"),
    r("U3", rf"\balpha\([^)]*\b{DISABLED_WORDS}\b|\balpha\s*=\s*if\s*\(\s*!?\s*{DISABLED_WORDS}",
      "disabled state drawn by fading; use the theme's disabled colours"),
    r("U10", r"\bSwitchDefaults\.colors\(", "custom switch colours; the Material switch takes the theme unchanged (G2)"),
    r("U11", r"\b\d+(?:\.\d+)?\.sp\b|\bfontSize\s*=|\bFontFamily\(|\bFontFamily\.(?:Monospace|Serif|SansSerif|Cursive)\b",
      "text size or font family written in code; use MaterialTheme.typography / BrandType, and BrandType.mono for identifiers (G10)"),
)
XAML = (
    r("U1", r"""=\s*"#[0-9A-Fa-f]{3,8}"|>\s*#[0-9A-Fa-f]{6,8}\s*<|\bColor\s*=\s*"(?:White|Black|Red|Gray|Transparent)\"""",
      "colour literal; use a BrandTokens.xaml resource"),
    r("U3", r"""Property="Opacity"[^>]*Value="0?\.\d""", "disabled state drawn by fading; use the disabled brushes"),
)
CSHARP = (
    r("U1", r"\bColor\.FromArgb\(|\bColors\.\w+|\bColorHelper\.FromArgb\(", "colour literal; use a BrandTokens.xaml resource"),
    r("U12", r"\bnew\s+(?:FontIcon|SymbolIcon)\b[^;]*\b(?:FontSize|Width|Height)\s*=\s*\d",
      "icon size written as a number; use a BrandType*Size resource of BrandTokens.xaml (G9)"),
    r("U11", r"\bFontSize\s*=\s*\d|\bnew\s+FontFamily\(\s*\"",
      "text size or font family written in code; use the BrandType*Size and BrandMonoFontFamily resources of BrandTokens.xaml (G10)"),
)
RUST_GTK = (
    r("U1", r"\bgdk::RGBA::(?:new|parse)\(|\bRGBA::(?:new|parse)\(", "colour literal; use a style class from brand-*.css"),
    r("U1", r"""["']\s*#[0-9a-fA-F]{3,8}\b""", "colour literal; use a style class from brand-*.css"),
    r("U11", r"font-size\s*:|font-family\s*:", "font size or family written in CSS text; the text styles of GTK are the only source (G10)"),
)

SCOPES = (
    Scope("Apple", ("apps/ios/Sources",), (".swift",),
          ("apps/ios/Sources/NetworkCoreAppHost/BrandTokens.swift",), SWIFT),
    Scope("Android", ("apps/android-native/app/src/main",), (".kt",),
          ("apps/android-native/app/src/main/java/io/anixops/net/ui/theme/BrandTokens.kt",), KOTLIN),
    Scope("Windows native", ("apps/windows-native/src",), (".xaml",),
          ("apps/windows-native/src/AnixOps.Net.App/Theme/BrandTokens.xaml",), XAML),
    Scope("Windows native code", ("apps/windows-native/src",), (".cs",), (), CSHARP),
    Scope("Linux native", ("apps/linux-native/data",), (".css",), ("apps/linux-native/data/brand-",), CSS),
    Scope("Linux native code", ("apps/linux-native/src",), (".rs",), (), RUST_GTK),
)

DISABLED_SELECTOR = re.compile(r":disabled|\[disabled\]|\[data-disabled\]|\[aria-disabled")
FADE = re.compile(r"(?<![-\w])opacity\s*:\s*(0?\.\d+|0\.\d+)\s*[;}]")


def strip_comments(line: str, suffix: str, in_block: bool) -> tuple[str, bool]:
    """Drop comments so prose about colours (`/* #fff is not used */`) is not a finding."""
    out = []
    i = 0
    while i < len(line):
        if in_block:
            end = line.find("*/", i)
            if end < 0:
                return "".join(out), True
            i = end + 2
            in_block = False
            continue
        if line.startswith("/*", i):
            in_block = True
            i += 2
            continue
        if suffix != ".css" and line.startswith("//", i):
            break
        if suffix == ".xaml" and line.startswith("<!--", i):
            break
        out.append(line[i])
        i += 1
    return "".join(out), in_block


def css_disabled_fades(text: str) -> list[tuple[int, str]]:
    """U3 for stylesheets: a rule whose selector is a disabled state and whose body fades the element."""
    found = []
    for match in re.finditer(r"([^{}]+)\{([^{}]*)\}", text):
        selector, body = match.group(1), match.group(2)
        if not DISABLED_SELECTOR.search(selector):
            continue
        fade = FADE.search(body + ";")
        if fade and float(fade.group(1)) < 1:
            line = text.count("\n", 0, match.start(2) + fade.start()) + 1
            found.append((line, selector.strip().splitlines()[-1].strip()))
    return found


# ---------------------------------------------------------------------------------------------------------------
# SwiftUI structure rules (U4-U6). The source is masked first (comments and string contents blanked, same length,
# so offsets and line numbers still match), then read by brace matching; no Swift parser is needed for this.

SETTINGS_SECTION_BUDGET = 8
SETTINGS_ROW_BUDGET = 16

# (file, struct) of every settings first screen. A missing file or struct is a finding, so a rename cannot switch
# the check off.
SETTINGS_PAGES = (
    ("apps/ios/Sources/NetworkCoreAppHost/SettingsView.swift", "SettingsView"),
)

# Views a settings Form may use as a whole section, as (sections, rows) in their worst case on the first screen,
# read from the views themselves. OnDemandSections says "Sections" but draws a single Section. A view ending in
# Section / Sections that is not here fails U4: read it, add it, so new sections are never left uncounted.
SETTINGS_COMPOSITES = {
    "AppModeSection": (1, 1),     # AppModeViews.swift: the mode picker
    "OnDemandSections": (1, 2),   # OnDemandSettingsView.swift: auto reconnect switch, Wi-Fi rules link
    "AutomationSections": (1, 2), # AutomationSections.swift: connect on launch, update subscriptions (the Mac adds auto recover on its own tab)
    "AboutSection": (1, 4),       # DeveloperView.swift: version, 用户协议, 隐私政策, 开发者模式 once unlocked
    "MacUpdateSection": (1, 3),   # MacPages.swift: auto-check switch, check row, download / install button
}

# A row is one of these used directly in the Form or in a Section of it. What sits inside one (a Label in a
# NavigationLink, a Link in a LabeledContent) belongs to that row.
SETTINGS_ROW_VIEWS = ("Toggle", "Picker", "NavigationLink", "Button", "Link", "LabeledContent", "Label", "TextField")

# What counts as a list the user adds (U5 / U6): any identifier in the collection expression that is one of these
# words. The one place to extend when a new kind of user list appears.
USER_LIST_WORD = re.compile(r"plugins?|scripts?|scriptReferences|wifi|rules?|hosts?|mappings?|redirects?", re.I)
# A slice that shows only the first rows: .prefix(n), or a name that says so (visible(...), shown, shownNodes(...)).
# The fold row ("显示全部 N 个" / "收起") is the author's job; the lint only knows the list is not shown whole.
FOLDED_NAME = re.compile(r"(?:visible|shown|folded|collapsed|capped|limited)\w*")

PAIRS = {"(": ")", "{": "}", "[": "]"}


def mask_swift(text: str) -> str:
    """Blank comments and string contents (keeping quotes and newlines) so braces in them never count."""
    out = list(text)
    n = len(text)
    i = 0
    stack: list[list] = []  # ["str", triple] or ["interp", paren depth]
    comment = 0

    def blank(a: int, b: int) -> None:
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        top = stack[-1] if stack else None
        if comment:
            if text.startswith("/*", i):
                comment += 1
                blank(i, i + 2)
                i += 2
            elif text.startswith("*/", i):
                comment -= 1
                blank(i, i + 2)
                i += 2
            else:
                blank(i, i + 1)
                i += 1
        elif top and top[0] == "str":
            if text.startswith("\\(", i):
                stack.append(["interp", 1])
                blank(i, i + 2)
                i += 2
            elif text[i] == "\\":
                blank(i, i + 2)
                i += 2
            elif (top[1] and text.startswith('"""', i)) or (not top[1] and text[i] == '"'):
                i += 3 if top[1] else 1
                stack.pop()
            else:
                blank(i, i + 1)
                i += 1
        elif text.startswith("//", i):
            end = text.find("\n", i)
            end = n if end < 0 else end
            blank(i, end)
            i = end
        elif text.startswith("/*", i):
            comment = 1
            blank(i, i + 2)
            i += 2
        elif text.startswith('"""', i):
            stack.append(["str", True])
            i += 3
        elif text[i] == '"':
            stack.append(["str", False])
            i += 1
        elif top and top[0] == "interp" and text[i] in "()":
            top[1] += 1 if text[i] == "(" else -1
            if top[1] == 0:
                stack.pop()
                blank(i, i + 1)
            i += 1
        else:
            i += 1
    return "".join(out)


def close_of(masked: str, i: int) -> int:
    """Index just after the bracket group opening at masked[i]; the end of the text when it never closes."""
    opener = masked[i]
    closer = PAIRS[opener]
    depth = 0
    for k in range(i, len(masked)):
        if masked[k] == opener:
            depth += 1
        elif masked[k] == closer:
            depth -= 1
            if depth == 0:
                return k + 1
    return len(masked)


TRAILING_CLOSURE = re.compile(r"\s*(?:\w+\s*:\s*)?(?=\{)")


def call_end(masked: str, i: int) -> int:
    """End of a call whose arguments or first closure open at masked[i]: the (...) group, then every trailing
    closure, `label: { ... }` ones included (Section { } header: { } footer: { }, NavigationLink { } label: { })."""
    k = close_of(masked, i) if masked[i] == "(" else i
    while True:
        if masked[k:k + 1] == "{" and k == i:
            k = close_of(masked, k)
            continue
        m = TRAILING_CLOSURE.match(masked, k)
        if not m:
            return k
        k = close_of(masked, m.end())


def bracket_after(masked: str, pos: int) -> int | None:
    """Index of the ( or { that follows masked[pos:] after blanks, if any."""
    m = re.compile(r"[ \t]*(?=[({])").match(masked, pos)
    return m.end() if m else None


def line_of(text: str, pos: int) -> int:
    return text.count("\n", 0, pos) + 1


def struct_body(masked: str, name: str) -> tuple[int, int] | None:
    """Span of `var body: some View { ... }` inside `struct name`."""
    m = re.search(rf"\bstruct\s+{re.escape(name)}\b[^{{]*\{{", masked)
    if not m:
        return None
    end = close_of(masked, m.end() - 1)
    b = re.compile(r"\bvar\s+body\s*:\s*some\s+View\s*\{").search(masked, m.end(), end)
    if not b:
        return None
    return b.end() - 1, close_of(masked, b.end() - 1)


def settings_budget(masked: str, name: str) -> tuple[int, int, list[str]] | None:
    """(sections, rows, section views missing from SETTINGS_COMPOSITES) of the first `Form` in `struct name`."""
    body = struct_body(masked, name)
    if not body:
        return None
    form = re.compile(r"(?<![\w.])Form\s*\{").search(masked, body[0], body[1])
    if not form:
        return None
    start = form.end() - 1
    end = close_of(masked, start)
    token = re.compile(
        r"(?<![\w.])(?:(Section)(?=\s*[({])|(\w*Sections?)\b|(" + "|".join(SETTINGS_ROW_VIEWS) + r")(?=\s*[({]))"
    )
    sections = rows = 0
    unknown: list[str] = []
    k = start + 1
    while True:
        m = token.search(masked, k, end)
        if not m:
            break
        k = m.end()
        if m.group(1):
            sections += 1  # its rows are counted as the scan goes on inside it
            continue
        if m.group(2):
            known = SETTINGS_COMPOSITES.get(m.group(2))
            if known:
                sections += known[0]
                rows += known[1]
            else:
                unknown.append(m.group(2))
        else:
            rows += 1
        opening = bracket_after(masked, k)
        if opening is not None:
            k = call_end(masked, opening)
    return sections, rows, unknown


def check_settings(path: str, text: str, name: str) -> list[str]:
    result = settings_budget(mask_swift(text), name)
    if result is None:
        return [f"{path}:1: U4 settings-budget: no `Form` found in the body of {name}; update SETTINGS_PAGES in ui_lint.py"]
    sections, rows, unknown = result
    found = []
    for view in dict.fromkeys(unknown):
        found.append(f"{path}:1: U4 settings-budget: {name} uses {view}, which is not in SETTINGS_COMPOSITES; read it, "
                     "count its sections and rows, and add it to the table in ui_lint.py")
    if sections > SETTINGS_SECTION_BUDGET:
        found.append(f"{path}:1: U4 settings-budget: {name} first screen has {sections} sections, over "
                     f"{SETTINGS_SECTION_BUDGET}; move the rarely used ones to a sub-page (N25)")
    if rows > SETTINGS_ROW_BUDGET:
        found.append(f"{path}:1: U4 settings-budget: {name} first screen has {rows} rows, over "
                     f"{SETTINGS_ROW_BUDGET}; move the rarely used ones to a sub-page (N25)")
    return found


def pushed_pages(masked: str) -> set[str]:
    """Names of views built inside the destination of a NavigationLink or a navigationDestination."""
    names: set[str] = set()
    for m in re.finditer(r"(?<![\w.])NavigationLink\b|\.navigationDestination\b", masked):
        opening = bracket_after(masked, m.end())
        if opening is None:
            continue
        dest = None
        if masked[opening] == "(":
            args_end = close_of(masked, opening)
            args = masked[opening:args_end]
            following = bracket_after(masked, args_end)
            trailing = following if following is not None and masked[following] == "{" else None
            if "destination:" in args:
                dest = (opening, args_end)
            elif trailing is not None and (m.group(0).startswith(".") or not re.search(r"\bvalue\s*:", args)):
                dest = (trailing, close_of(masked, trailing))
        else:
            dest = (opening, close_of(masked, opening))
        if dest:
            names.update(re.findall(r"(?<![\w.])([A-Z]\w*)\s*\(", masked[dest[0]:dest[1]]))
    return names


def is_list_page(masked: str, name: str) -> bool:
    """A page that is the list: the root of its body is a List, a Form or a GroupedForm (the Form wrapper)."""
    body = struct_body(masked, name)
    return bool(body and re.compile(r"\s*(?:List|Form|GroupedForm)\s*[({]").match(masked, body[0] + 1))


def user_list_foreach(masked: str) -> list[tuple[int, int, str]]:
    """(start, end, collection expression) of every ForEach over a list the user adds."""
    found = []
    for m in re.finditer(r"(?<![\w.])ForEach\s*\(", masked):
        opening = m.end() - 1
        close = close_of(masked, opening)
        depth = 0
        arg_end = close - 1
        for k in range(opening + 1, close - 1):
            c = masked[k]
            if c in "([{":
                depth += 1
            elif c in ")]}":
                depth -= 1
            elif c == "," and depth == 0:
                arg_end = k
                break
        expr = masked[opening + 1:arg_end].strip()
        if any(USER_LIST_WORD.fullmatch(w) for w in re.findall(r"[A-Za-z_]\w*", expr)):
            found.append((m.start(), call_end(masked, opening), expr))
    return found


def containers(masked: str, names: str) -> list[tuple[int, int]]:
    spans = []
    for m in re.finditer(rf"(?<![\w.])(?:{names})(?=\s*[({{])", masked):
        opening = bracket_after(masked, m.end())
        if opening is not None:
            spans.append((m.start(), call_end(masked, opening)))
    return spans


def check_lists(path: str, text: str, pages: set[str]) -> list[str]:
    """U5 and U6 for one Swift file; `pages` is every view in the tree that a NavigationLink pushes."""
    masked = mask_swift(text)
    lists = user_list_foreach(masked)
    if not lists:
        return []
    structs = [(m.start(), close_of(masked, m.end() - 1), m.group(1))
               for m in re.finditer(r"\bstruct\s+(\w+)\b[^{]*\{", masked)]
    holders = containers(masked, "Form|List|Section")
    sections = containers(masked, "Section")
    every_foreach = [(m.start(), call_end(masked, m.end() - 1)) for m in re.finditer(r"(?<![\w.])ForEach\s*\(", masked)]
    found = []
    for start, _, expr in lists:
        words = re.findall(r"[A-Za-z_]\w*", expr)
        folded = ".prefix(" in expr or any(FOLDED_NAME.fullmatch(w) for w in words)
        owner = min((s for s in structs if s[0] < start < s[1]), key=lambda s: s[1] - s[0], default=None)
        page = owner is not None and owner[2] in pages and is_list_page(masked, owner[2])
        if any(s[0] < start < s[1] for s in holders) and not folded and not page:
            found.append(f"{path}:{line_of(text, start)}: U5 fold-user-lists: ForEach over `{expr}` shows every row; "
                         "fold it with .prefix(n) or a shown / visible slice plus 显示全部, or move it to a pushed "
                         "page that is the list (N26)")
        mine = [s for s in sections if s[0] < start < s[1]]
        if mine:
            section = min(mine, key=lambda s: s[1] - s[0])
            for t in re.finditer(r"(?<![\w.])Toggle\s*[({]", masked[section[0]:section[1]]):
                at = section[0] + t.start()
                if not any(a < at < b for a, b in every_foreach):  # a switch inside the rows is per item
                    found.append(f"{path}:{line_of(text, at)}: U6 master-switch-section: a Toggle in the same Section "
                                 f"as the list `{expr}`; give the switch its own section above the list (N27)")
    return found


# --- U7 / U8: the words in the string tables (AnixOps Design voice-and-tone.md, W1-W7) ---------------------------

COPY_RULES_FILE = Path(__file__).resolve().parent / "formal-copy.json"
PLACEHOLDER = re.compile(r"%(?:\d+\$)?(?:ll|l|h)?[@dusfxXc%]|\{[A-Za-z_][\w.]*\}|\\[nt'\"@?]")
SENTENCE_END = re.compile(r"[。！？]+|(?<=[\w)\]'\"’”%])[.!?]+(?=\s|$)")


@dataclass(frozen=True)
class CopyEntry:
    path: str
    key: str
    lang: str  # "zh" (Simplified or Traditional) or "en"
    text: str


def copy_rules() -> list[tuple[str, str, re.Pattern[str], str]]:
    import json

    data = json.loads(COPY_RULES_FILE.read_text(encoding="utf-8"))
    out = []
    for rule in data["rules"]:
        lint = "U8" if rule["id"] in ("W4", "W5", "W6") else "U7"
        out.append((lint, rule["lang"], re.compile(rule["pattern"]), f'{rule["id"]} {rule["use"]}'))
    return out


def max_sentences() -> int:
    import json

    return int(json.loads(COPY_RULES_FILE.read_text(encoding="utf-8"))["max_sentences"])


def sentences(text: str) -> int:
    parts = [p for p in SENTENCE_END.split(text) if p.strip(" \n\t\"'”’）)】」…")]
    return len(parts)


def xcstrings_entries(path: str, text: str) -> list[CopyEntry]:
    import json

    out = []
    for key, entry in json.loads(text).get("strings", {}).items():
        if entry.get("shouldTranslate") is False:
            continue
        locs = entry.get("localizations", {})
        if "zh-Hans" not in locs and re.search(r"[一-鿿]", key):
            out.append(CopyEntry(path, key, "zh", key))
        for lang, loc in locs.items():

            def values(node: object) -> list[str]:
                if isinstance(node, dict):
                    if "stringUnit" in node:
                        return [node["stringUnit"].get("value", "")]
                    return [v for child in node.values() for v in values(child)]
                return []

            for value in values(loc):
                out.append(CopyEntry(path, key, "en" if lang == "en" else "zh", value))
    return out


def android_entries(path: str, text: str) -> list[CopyEntry]:
    import xml.etree.ElementTree as ET

    lang = "zh" if "/values-zh" in path else "en"
    out = []
    for node in ET.fromstring(text):
        if node.get("translatable") == "false":
            continue
        if node.tag == "string":
            out.append(CopyEntry(path, node.get("name", ""), lang, "".join(node.itertext())))
        elif node.tag in ("plurals", "string-array"):
            for item in node:
                out.append(CopyEntry(path, node.get("name", ""), lang, "".join(item.itertext())))
    return out


def catalogue_entries(path: str, text: str) -> list[CopyEntry]:
    import json

    out = []
    for key, langs in json.loads(text).items():
        for lang, value in langs.items():
            out.append(CopyEntry(path, key, "en" if lang == "en" else "zh", value))
    return out


def copy_entries(root: Path, files: list[str]) -> list[CopyEntry]:
    out: list[CopyEntry] = []
    for path in files:
        if path.startswith("apps/ios/Sources/") and path.endswith(".xcstrings"):
            out.extend(xcstrings_entries(path, (root / path).read_text(encoding="utf-8")))
        elif re.fullmatch(r"apps/android-native/app/src/main/res/values(?:-zh(?:-r\w+)?)?/strings\.xml", path):
            out.extend(android_entries(path, (root / path).read_text(encoding="utf-8")))
        elif path == "crates/client-strings/catalogue.json":
            out.extend(catalogue_entries(path, (root / path).read_text(encoding="utf-8")))
    return out


def check_copy(entries: list[CopyEntry]) -> list[str]:
    rules = copy_rules()
    limit = max_sentences()
    findings = []
    seen: set[tuple[str, str, str]] = set()
    for entry in entries:
        text = PLACEHOLDER.sub(" ", entry.text)
        if (entry.path, entry.lang, text) in seen:
            continue
        seen.add((entry.path, entry.lang, text))
        problems = [message for lint, lang, pattern, message in rules
                    if lang in (entry.lang, "any") and pattern.search(text)]
        lints = ["U8" if message.startswith(("W4", "W5", "W6")) else "U7" for message in problems]
        if sentences(text) > limit:
            problems.append(f"W6 more than {limit} sentences; keep what the control does and cut the explanation (W4)")
            lints.append("U8")
        if problems:
            findings.append(f"{entry.path}: {lints[0]} [{entry.key[:60]}] {'; '.join(problems)}\n    {entry.text[:160]}")
    return findings


# ---------------------------------------------------------------------------------------------------------------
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


def swift_condition(condition: str) -> bool:
    """Whether `#if condition` holds when the file is compiled for macOS. What it cannot tell (DEBUG, a compiler
    version, a platform it does not know) counts as true, so no code goes unread."""
    expr = re.sub(r"\bos\(\s*(\w+)\s*\)", lambda m: " True " if m.group(1) == "macOS" else " False ", condition)
    expr = re.sub(r"\bcanImport\(\s*(\w+)\s*\)", lambda m: " True " if m.group(1) == "AppKit" else " False ", expr)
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
    """The masked source as the macOS compiler sees it: the branches of #if / #elseif / #else that do not apply to
    macOS, and the directives themselves, are blanked (same length, so lines still match)."""
    out: list[str] = []
    stack: list[tuple[bool, bool]] = []  # (the enclosing branch is active, a branch of this #if was taken)
    active = True
    for line in masked.split("\n"):
        s = line.strip()
        if s.startswith("#if"):
            taken = swift_condition(s[3:])
            stack.append((active, taken))
            active = active and taken
        elif s.startswith("#elseif") and stack:
            parent, taken = stack[-1]
            holds = swift_condition(s[7:]) and not taken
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
    return findings


WIN_APP = "apps/windows-native/src/AnixOps.Net.App/"
MAC_THEME = (WIN_APP + "Theme/MacStyle.xaml", WIN_APP + "Theme/MacSidebar.xaml", WIN_APP + "Theme/MacTable.xaml")
MAC_STYLES = {
    WIN_APP + "Theme/MacStyle.xaml": (
        "MacSwitchStyle", "MacPushButtonStyle", "MacAccentButtonStyle", "MacToolButtonStyle", "MacTextBoxStyle",
        "MacSearchBoxStyle", "MacPopUpButtonStyle", "MacSegmentedStyle", "MacFormStyle", "MacToolbarStyle",
        "MacStatusBarStyle", "MacInspectorStyle", "MacHairlineStyle", "MacToolbarTitleStyle", "MacSecondaryTextStyle",
        "MacBodyTextStyle", "MacRowTextStyle", "MacColumnHeaderTextStyle"),
    WIN_APP + "Theme/MacTable.xaml": ("MacTableRowStyle",),
}
DEFAULT_LOOKS = re.compile(r"\b(?:DefaultToggleSwitchStyle|DefaultTextBoxStyle|DefaultComboBoxStyle|"
                           r"DefaultAutoSuggestBoxStyle|DefaultRadioButtonsStyle)\b")
LITERAL_RADIUS = re.compile(r"""\bCornerRadius\s*=\s*"\s*(?!0\s*")\d""")
MAC_GUTTER = 24  # MacGutter of design_tokens.py (layout.md: 24 on a desktop)
MAC_ROW_HEIGHT = 26  # MacTableRowHeight of design_tokens.py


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
    spec = importlib.util.spec_from_file_location("design_tokens", Path(__file__).with_name("design_tokens.py"))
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


def run(root: Path) -> int:
    findings: list[str] = []
    files = tracked(root)
    for scope in SCOPES:
        for path in files:
            if not path.startswith(scope.roots) or not path.endswith(scope.suffixes):
                continue
            if any(path.startswith(s) for s in scope.skip):
                continue
            if "/test/" in path or "/androidTest/" in path:
                continue
            text = (root / path).read_text(encoding="utf-8")
            findings.extend(check_file(path, text, scope))
            findings.extend(check_controls(path, text))
            findings.extend(check_accent(path, text))
    findings.extend(accent_assets(root, files))
    findings.extend(check_linux(root, files))
    findings.extend(check_structure(root, files))
    findings.extend(check_mac_style(root, files))
    findings.extend(check_tight_wrap(root, files))
    findings.extend(check_copy(copy_entries(root, files)))
    for finding in findings:
        print(finding)
    if findings:
        print(f"\n{len(findings)} finding(s). Rules and fixes: docs/ui-ux.md, section 自动检查.", file=sys.stderr)
        return 1
    print("ui_lint: no findings")
    return 0


def settings_form(sections: int = 1, rows: int = 1, extra: str = "") -> str:
    """A SettingsView whose first Form has `sections` empty sections and `rows` Toggle rows in the first one."""
    body = "Section {\n" + "Toggle(\"a\", isOn: $a)\n" * rows + "}\n" + "Section { }\n" * (sections - 1)
    return f"struct SettingsView: View {{\n var body: some View {{\n NavigationStack {{\n Form {{\n{body}{extra}\n}}\n}}\n}}\n}}\n"


def self_test() -> int:
    swift = next(s for s in SCOPES if s.name == "Apple")
    css = next(s for s in SCOPES if s.name == "Linux native")
    kotlin = next(s for s in SCOPES if s.name == "Android")
    cases = [
        (swift, "a.swift", "static let red = Color(red: 0.9, green: 0.2, blue: 0.3)", "U1"),
        (swift, "a.swift", ".foregroundStyle(Color.orange)", "U1"),
        (swift, "a.swift", ".foregroundStyle(.orange)", "U1"),
        (swift, "a.swift", ".background(brand.primary.opacity(0.14))", "U2"),
        (swift, "a.swift", ".background(Color.white.opacity(0.08), in: Capsule())", "U1"),
        (swift, "a.swift", ".opacity(isEnabled ? 1 : 0.4)", "U3"),
        (swift, "a.swift", ".opacity(rule.enabled ? 1 : 0.45)", "U3"),
        (swift, "a.swift", ".opacity(isEnabled && configuration.isPressed ? 0.82 : 1)", None),
        (swift, "a.swift", ".background((tint ?? brand.primary).opacity(0.12), in: Circle())", "U2"),
        (swift, "a.swift", ".foregroundStyle(.secondary)", None),
        (swift, "a.swift", ".background(Color.clear)", None),
        (swift, "a.swift", ".background(brand.soft, in: Capsule())", None),
        (swift, "a.swift", "// Color(red: 1, green: 0, blue: 0) was too loud", None),
        (swift, "a.swift", ".opacity(0.6) // fading a whole view while it moves is not a colour", None),
        (css, "a.css", ".x { color: #fff; }", "U1"),
        (css, "a.css", ".x { background: rgb(0 0 0 / 5%); }", "U1"),
        (css, "a.css", ".x { background: color-mix(in srgb, var(--a) 5%, var(--b)); }", "U2"),
        (css, "a.css", "button:disabled { cursor: default; opacity: .45; }", "U3"),
        (css, "a.css", ".row.selected .row-label { opacity: 1; }", None),
        (css, "a.css", "label.toggle-row input { position: absolute; opacity: 0; }", None),
        (css, "a.css", ".x { color: var(--label-3); } /* not #fff */", None),
        (css, "a.css", ".x { white-space: nowrap; }", None),
        (kotlin, "a.kt", "val c = Color(0xFF5B63E6)", "U1"),
        (kotlin, "a.kt", "tint = MaterialTheme.colorScheme.primary.copy(alpha = 0.4f)", "U2"),
        (kotlin, "a.kt", "color = MaterialTheme.colorScheme.onSurfaceVariant", None),
    ]
    csharp = next(s for s in SCOPES if s.name == "Windows native code")
    rust = next(s for s in SCOPES if s.name == "Linux native code")
    cases += [
        (swift, "a.swift", "struct Pill: ToggleStyle {", "U10"),
        (swift, "a.swift", "struct Pill: View, ToggleStyle {", "U10"),
        (swift, "a.swift", ".toggleStyle(SwitchToggleStyle(tint: brand.primary))", "U10"),
        (swift, "a.swift", "struct Row: View {", None),
        (swift, "a.swift", ".font(.system(size: 9, weight: .semibold))", "U11"),
        (swift, "a.swift", "let f = Font.custom(\"Menlo\", size: 12)", "U11"),
        (swift, "a.swift", ".font(.system(.caption, design: .monospaced))", None),
        (swift, "a.swift", ".font(.footnote.monospaced())", None),
        (css, "a.css", ".x { font-size: 12px; }", "U11"),
        (css, "a.css", ".x { font-family: monospace; }", "U11"),
        (css, "a.css", ".x { font-weight: 600; }", None),
        (kotlin, "a.kt", "Text(x, fontSize = 14.sp)", "U11"),
        (kotlin, "a.kt", "val s = 12.sp", "U11"),
        (kotlin, "a.kt", "val f = FontFamily(Font(R.font.x))", "U11"),
        (kotlin, "a.kt", "Text(x, fontFamily = FontFamily.Monospace)", "U11"),
        (kotlin, "a.kt", "Text(x, fontFamily = FontFamily.Serif)", "U11"),
        (kotlin, "a.kt", "style = s.copy(fontFamily = FontFamily.SansSerif)", "U11"),
        (kotlin, "a.kt", "if (a) FontFamily.Cursive else null", "U11"),
        (kotlin, "a.kt", "Text(x, fontFamily = BrandType.mono)", None),
        (kotlin, "a.kt", "fontFamily = if (a) BrandType.mono else FontFamily.Default", None),
        (kotlin, "a.kt", "colors = SwitchDefaults.colors(checkedTrackColor = c)", "U10"),
        (csharp, "a.cs", "new TextBlock { FontFamily = new FontFamily(\"Consolas\") }", "U11"),
        (csharp, "a.cs", "new FontIcon { FontSize = 12, Glyph = g }", "U12"),
        (csharp, "a.cs", "text.FontSize = 14;", "U11"),
        (csharp, "a.cs", "text.FontSize = TypeSize(\"Body\");", None),
        (rust, "a.rs", "provider.load_from_string(\"label { font-size: 12px; }\");", "U11"),
    ]
    failed = 0
    for scope, path, line, expected in cases:
        got = check_file(path, line, scope)
        rule = got[0].split(": ", 2)[1].split(" ")[0] if got else None
        if rule != expected:
            failed += 1
            print(f"self-test: {line!r} gave {rule}, expected {expected}")
    structure = [
        ("U4", settings_form(sections=9), True),
        ("U4", settings_form(sections=8), False),
        ("U4", settings_form(rows=17), True),
        ("U4", settings_form(rows=16), False),
        ("U4", settings_form(extra="NewThingSection(tunnel: tunnel)"), True),
        ("U4", settings_form(extra="AppModeSection(tunnel: tunnel)"), False),
        # Braces and brackets in strings and comments are not structure.
        ("U4", settings_form(extra='Text("}} { \\(a ? "}" : "{") ")\n// Section {\nSection { Toggle("a", isOn: $a) }'), False),
        # Rows inside a row belong to it; rows in the sub-page function are not the first screen.
        ("U4", settings_form(rows=16, extra='NavigationLink { Toggle("x", isOn: $x) } label: { Label("y", systemImage: "z") }'),
         True),
    ]
    for rule, source, expect in structure:
        got = [f for f in check_settings("S.swift", source, "SettingsView") if " U4 " in f]
        if bool(got) != expect:
            failed += 1
            print(f"self-test: U4 settings page gave {got or 'no finding'}, expected {'a finding' if expect else 'none'}")
    lists = [
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(model.library.plugins) { p in Text(p) } } } } }", set(), True),
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(model.scriptReferences, id: \\.path) { r in Text(r) } } } } }", set(), True),
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach($settings.wifi) { $r in Text(r) } } } } }", set(), True),
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(model.plugins.prefix(5)) { p in Text(p) } } } } }", set(), False),
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(visible(model.plugins, showsAll: a)) { p in Text(p) } } } } }", set(), False),
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(shown) { p in Text(p) } } } } }", set(), False),
        # The page that is the list, pushed by a NavigationLink: every row shows. Not pushed, or not a List root: fold.
        ("U5", "struct RulesPage: View { var body: some View { List { Section { ForEach(rules.rules) { r in Text(r) } } } } }", {"RulesPage"}, False),
        ("U5", "struct RulesPage: View { var body: some View { List { Section { ForEach(rules.rules) { r in Text(r) } } } } }", set(), True),
        ("U5", "struct RulesPage: View { var body: some View { GroupedForm { Section { ForEach(rules.rules) { r in Text(r) } } } } }", {"RulesPage"}, False),
        ("U5", "struct RulesPage: View { var body: some View { GroupedForm { Section { ForEach(rules.rules) { r in Text(r) } } } } }", set(), True),
        ("U5", "struct RulesPage: View { var body: some View { VStack { Section { ForEach(rules.rules) { r in Text(r) } } } } }", {"RulesPage"}, True),
        # Not a user list, or not in a Form / List / Section.
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(Appearance.choices) { p in Text(p) } } } } }", set(), False),
        ("U5", "struct P: View { var body: some View { VStack { ForEach(hosts) { h in Text(h) } } } }", set(), False),
        ("U5", "struct P: View { var body: some View { Form { Section { ForEach(LocalRules.Policy.allCases) { p in Text(p) } } } } }", set(), False),
        ("U6", "struct P: View { var body: some View { List { Section { Toggle(\"all\", isOn: $on)\nForEach(rules.prefix(5)) { r in Text(r) } } } } }", set(), True),
        ("U6", "struct P: View { var body: some View { List { Section { Toggle(\"all\", isOn: $on) }\nSection { ForEach(rules.prefix(5)) { r in Text(r) } } } } }", set(), False),
        ("U6", "struct P: View { var body: some View { List { Section { ForEach(rules.prefix(5)) { r in Toggle(r.name, isOn: $r.on) } } } } }", set(), False),
        ("U6", "struct P: View { var body: some View { List { Section { Toggle(\"x\", isOn: $on)\nForEach(Mode.allCases) { r in Text(r) } } } } }", set(), False),
    ]
    for rule, source, pages, expect in lists:
        got = [f for f in check_lists("P.swift", source, pages) if f" {rule} " in f]
        if bool(got) != expect:
            failed += 1
            print(f"self-test: {rule} {source[:90]!r} gave {got or 'no finding'}, expected {'a finding' if expect else 'none'}")
    pushes = [
        ("NavigationLink { RulesPage(a: 1) } label: { Text(\"r\") }", {"RulesPage"}),
        ("NavigationLink(destination: RulesPage()) { Text(\"r\") }", {"RulesPage"}),
        ("NavigationLink(\"r\") { RulesPage() }", {"RulesPage"}),
        (".navigationDestination(item: $x) { page in RulesPage(page) }", {"RulesPage"}),
        ("NavigationLink(value: Page.rules) { Label(\"r\", systemImage: \"x\") }", set()),
        ("NavigationLink { Text(\"d\") } label: { RulesRow() }", set()),
    ]
    for source, expect in pushes:
        if pushed_pages(mask_swift(source)) - {"Text", "Label"} != expect:
            failed += 1
            print(f"self-test: pushed_pages({source!r}) gave {pushed_pages(mask_swift(source))}, expected {expect}")
    copy = [
        ("zh", "只打开你信任的来源。", "U7"),
        ("zh", "暂无插件", None),
        ("zh", "还没有插件", "U7"),
        ("zh", "粘贴网址导入试试吧", "U7"),
        ("zh", "连接断开了", "U7"),
        ("zh", "别关闭窗口", "U7"),
        ("zh", "按类别分组，识别失败时分别显示别名", None),
        ("zh", "统一下载", None),
        ("zh", "开启后生成根证书，这样才能解密 HTTPS。", "U8"),
        ("zh", "第一句。第二句。第三句。", "U8"),
        ("zh", "第一句。第二句。", None),
        ("zh", "已导入 %lld 个节点", None),
        ("en", "Turn on only plugins you trust.", "U7"),
        ("en", "Couldn't import the plugin.", "U7"),
        ("en", "Import failed: the certificate has expired.", None),
        ("en", "Done!", "U7"),
        ("en", "Matches 1.1.1.1 and example.com; host != null is not a sentence end.", None),
        ("en", "Opens YouTube", None),
        ("en", "The proxy stays on so that requests keep working.", "U8"),
        ("en", "One. Two. Three.", "U8"),
        ("en", "Wildcards * and ? are supported. The prefix - excludes a domain.", None),
        ("en", "Show all {count} plugins", None),
    ]
    for lang, text, expected in copy:
        got = check_copy([CopyEntry("t.json", "k", lang, text)])
        rule = got[0].split(": ", 2)[1].split(" ")[0] if got else None
        if rule != expected:
            failed += 1
            print(f"self-test: copy {text!r} gave {rule}, expected {expected}")
    tables = [
        ('{"strings": {"只打开你信任的来源": {"localizations": {"en": {"stringUnit": {"state": "translated", "value": "Trusted only"}}}}}}',
         xcstrings_entries, 2),
        ('<resources><string name="a">A</string><plurals name="b"><item quantity="one">B</item></plurals>'
         '<string name="c" translatable="false">C</string></resources>', android_entries, 2),
        ('{"a": {"zh": "甲", "zh-Hant": "甲", "en": "A"}}', catalogue_entries, 3),
    ]
    for source, reader, count in tables:
        entries = reader("apps/android-native/app/src/main/res/values/strings.xml" if reader is android_entries else "t", source)
        if len(entries) != count:
            failed += 1
            print(f"self-test: {reader.__name__} read {len(entries)} entries, expected {count}")
    controls = [
        ("MacPage.swift", ".toggleStyle(.checkbox)", "U9"),
        ("MacAgentConfirmation.swift", ".toggleStyle(.checkbox)", None),
        ("MacPage.swift", "// .toggleStyle(.checkbox) was the old look", None),
        ("MacPage.swift", ".toggleStyle(.switch)", None),
        ("Screen.kt", "Checkbox(checked = c, onCheckedChange = f)", "U9"),
        ("Screen.kt", "TriStateCheckbox(state = s, onClick = f)", "U9"),
        ("CheckupDialog.kt", "Checkbox(checked = c, onCheckedChange = f)", None),
        ("Screen.kt", "// Checkbox(checked = c)", None),
        ("Screen.kt", "RadioButton(selected = s, onClick = f)", None),
        ("page.rs", "let c = gtk::CheckButton::builder().label(\"a\").build();", "U9"),
        ("page.rs", "let c = gtk::CheckButton::with_label(\"a\");", "U9"),
        ("node_dialog.rs", "let c = gtk::CheckButton::builder().label(\"a\").build();", None),
        ("page.rs", "let r = gtk::CheckButton::builder().group(&first).build();", None),
        ("page.rs", "if widget.is::<gtk::CheckButton>() {", None),
        ("a.css", "switch slider { background: red; }", "U10"),
        ("a.css", "scale trough { border-color: @x; }", "U10"),
        ("a.css", "check { color: @x; }", "U10"),
        ("a.css", "switch { min-width: 40px; }", None),
        ("a.css", ".brand-switch-row { color: @x; }", None),
        ("a.css", "/* switch { color: red; } */", None),
        ("Page.xaml", "<FontIcon FontSize=\"16\" Glyph=\"&#xE70F;\" />", "U12"),
        ("Page.xaml", "<FontIcon\n    Glyph=\"x\"\n    Width=\"20\" />", "U12"),
        ("Page.xaml", "<SymbolIcon Symbol=\"Add\" Height=\"20\" />", "U12"),
        ("Page.xaml", "<FontIcon FontSize=\"{StaticResource BrandTypeBodySize}\" Glyph=\"x\" />", None),
        ("Page.xaml", "<TextBlock FontSize=\"14\" />", "U11"),
        ("Page.xaml", "<TextBlock FontFamily=\"Consolas\" />", "U11"),
        ("Page.xaml", "<TextBlock FontFamily=\"{StaticResource BrandMonoFontFamily}\" />", None),
        ("Page.xaml", "<FontIcon FontFamily=\"Segoe Fluent Icons\" Glyph=\"x\" />", None),
        ("Page.xaml", "<Style TargetType=\"TextBlock\"><Setter Property=\"FontSize\" Value=\"13\" /></Style>", "U11"),
        ("Page.xaml", "<ToggleSwitch Foreground=\"{ThemeResource X}\" />", "U10"),
        ("Page.xaml", "<ToggleSwitch><ToggleSwitch.Template></ToggleSwitch.Template></ToggleSwitch>", "U10"),
        ("Page.xaml", "<Slider Background=\"{ThemeResource X}\" />", "U10"),
        ("Page.xaml", "<Style TargetType=\"CheckBox\"><Setter Property=\"Foreground\" Value=\"Red\" /></Style>", "U10"),
        ("Page.xaml", "<ToggleSwitch x:Name=\"A\" Toggled=\"B\" />", None),
        ("Page.xaml", "<Button Foreground=\"{ThemeResource X}\" />", None),
        ("Page.xaml", "<CheckBox x:Name=\"A\" />", "U9"),
        ("NodeDialog.xaml", "<CheckBox x:Name=\"A\" />", None),
        ("Page.xaml", "<!-- <CheckBox /> -->", None),
        ("Page.xaml", "<RadioButton GroupName=\"A\" />", None),
    ]
    for path, source, expected in controls:
        got = check_controls(path, source)
        rule = got[0].split(": ", 2)[1].split(" ")[0] if got else None
        if rule != expected:
            failed += 1
            print(f"self-test: {path} {source!r} gave {rule}, expected {expected}")
    view = "struct R: View {{ var body: some View {{\n{}\n}} }}"
    toggles = [
        (view.format('HStack { Toggle("a", isOn: $a) }'), True, "U9"),
        (view.format('Toggle("a", isOn: $a)\n.labelsHidden()'), True, "U9"),
        (view.format('Toggle("a", isOn: $a)\n.labelsHidden()\n.toggleStyle(.switch)'), True, None),
        (view.format('Toggle(isOn: $a) { Text("a") }\n.toggleStyle(.switch)'), True, None),
        (view.format('Form { Section { Toggle("a", isOn: $a) } }'), True, None),
        (view.format('Section("x") { Toggle("a", isOn: $a) }'), True, None),
        (view.format('GroupedForm { Toggle("a", isOn: $a) }'), True, None),
        (view.format('List { HStack { Toggle("a", isOn: $a) } }'), True, None),
        (view.format('VStack { Toggle("a", isOn: $a) }\n.toggleStyle(.switch)'), True, None),
        (view.format('VStack { HStack { Toggle("a", isOn: $a) } }\n.padding()\n.toggleStyle(.switch)'), True, None),
        (view.format('VStack { Toggle("a", isOn: $a) }\n.padding()'), True, "U9"),
        (view.format('VStack { Toggle("a", isOn: $a).toggleStyle(.checkbox) }'), True, None),
        (view.format('HStack { Toggle("a", isOn: $a) }'), False, None),
        (view.format('#if os(macOS)\nToggle("a", isOn: $a).toggleStyle(.switch)\n#else\nToggle("a", isOn: $a)\n#endif'), True, None),
        (view.format('#if os(macOS)\nToggle("a", isOn: $a)\n#else\nToggle("a", isOn: $a).toggleStyle(.switch)\n#endif'), True, "U9"),
        (view.format('#if os(iOS)\nToggle("a", isOn: $a)\n#endif'), True, None),
        (view.format('#if !os(macOS)\nToggle("a", isOn: $a)\n#elseif DEBUG\nText("a")\n#endif'), True, None),
        (view.format('ControlWidgetToggle("a", isOn: on, action: x) { on in Text("a") }'), True, None),
        (view.format('Text("Toggle(\\"a\\")") // Toggle("a", isOn: $a)'), True, None),
        (view.format('SettingsSection(header: "a") { Toggle("a", isOn: $a) } footer: { }'), True, None),
    ]
    for source, macos, expected in toggles:
        got = check_toggles("T.swift", source, macos)
        rule = got[0].split(": ", 2)[1].split(" ")[0] if got else None
        if rule != expected:
            failed += 1
            print(f"self-test: {source[27:110]!r} (macOS {macos}) gave {rule}, expected {expected}")
    accents = [
        # SwiftUI: a tint on any view, a container above all, reaches every switch and button inside it.
        ("a.swift", 'TabView { }\n.tint(brand.primary)', "U10"),
        ("a.swift", 'Form { Section { Toggle("a", isOn: $a) } }\n.tint(brand.primary)', "U10"),
        ("a.swift", 'NavigationSplitView { } detail: { }\n    .tint(Color.accentColor)', "U10"),
        ("a.swift", 'ContentView()\n.accentColor(brand.primary)', "U10"),
        ("a.swift", 'Section { Toggle("a", isOn: $a).tint(brand.success) }', "U10"),
        ("a.swift", 'RootView().brandSheet().tint(palette.primary)', "U10"),
        ("a.swift", 'Button("a") { }.tint(.gray)', "U10"),
        ("a.swift", 'glassEffect(Glass.regular.tint($0).interactive(), in: shape)', None),
        ("a.swift", 'case .info: return .accentColor', None),
        ("a.swift", '.foregroundStyle(.tint)', None),
        ("a.swift", '// .tint(brand.primary) was the old accent', None),
        ("a.swift", 'Text("tint(red)")', None),
        # Compose: the colour scheme is built once, in Theme.kt.
        ("Screen.kt", 'MaterialTheme(colorScheme = scheme.copy(primary = c)) { Page() }', "U10"),
        ("Screen.kt", 'MaterialTheme(colorScheme = MaterialTheme.colorScheme.copy(primary = c)) { Page() }', "U10"),
        ("Screen.kt", 'val s = MaterialTheme.colorScheme.copy(primary = brand)', "U10"),
        ("Screen.kt", 'val s = lightColorScheme(primary = brand)', "U10"),
        ("Screen.kt", 'val s = dynamicDarkColorScheme(context)', "U10"),
        ("Screen.kt", 'colors = ButtonDefaults.buttonColors(containerColor = c)', "U10"),
        ("Screen.kt", 'colors = ButtonDefaults.outlinedButtonColors(contentColor = c)', "U10"),
        ("Screen.kt", 'colors = IconButtonDefaults.iconButtonColors(contentColor = c)', "U10"),
        ("Screen.kt", 'colors = CheckboxDefaults.colors(checkedColor = c)', "U10"),
        ("Screen.kt", 'colors = SliderDefaults.colors(thumbColor = c)', "U10"),
        ("Screen.kt", 'color = MaterialTheme.colorScheme.primary', None),
        ("Screen.kt", 'shape = SegmentedButtonDefaults.itemShape(index, count)', None),
        ("Screen.kt", 'Button(onClick = f) { Text(x) }', None),
        ("apps/android-native/app/src/main/java/io/anixops/net/ui/theme/Theme.kt",
         'MaterialTheme(colorScheme = colorScheme(palette, dark)) { }\nval s = base.copy(primary = palette.primaryFill)\n'
         'val base = if (dark) darkColorScheme() else lightColorScheme()', None),
        # XAML: SystemAccentColor*, ToggleSwitch*, AccentButton* resources belong to BrandTokens.xaml.
        ("Page.xaml", '<Page.Resources><Color x:Key="SystemAccentColor">#FF0000</Color></Page.Resources>', "U10"),
        ("Page.xaml", '<Grid.Resources><SolidColorBrush x:Key="SystemAccentColorLight2" Color="{ThemeResource X}" /></Grid.Resources>', "U10"),
        ("Page.xaml", '<StackPanel.Resources><SolidColorBrush x:Key="ToggleSwitchFillOn" Color="{ThemeResource X}" /></StackPanel.Resources>', "U10"),
        ("Page.xaml", '<ResourceDictionary x:Key="Default"><SolidColorBrush x:Key="ToggleSwitchContainerBackground" /></ResourceDictionary>', "U10"),
        ("Page.xaml", '<Page.Resources><SolidColorBrush x:Key="AccentButtonBackground" Color="{ThemeResource X}" /></Page.Resources>', "U10"),
        ("Page.xaml", '<Page.Resources><SolidColorBrush x:Key="AccentFillColorDefaultBrush" Color="{ThemeResource X}" /></Page.Resources>', "U10"),
        ("Page.xaml", '<Button Style="{StaticResource AccentButtonStyle}" />', None),
        ("Page.xaml", '<TextBlock Foreground="{ThemeResource SystemAccentColor}" />', None),
        ("Page.xaml", '<!-- <Color x:Key="SystemAccentColor">#FF0000</Color> -->', None),
        ("Page.xaml", '<SolidColorBrush x:Key="BrandCardBrush" Color="{ThemeResource X}" />', None),
        ("apps/windows-native/src/AnixOps.Net.App/Theme/BrandTokens.xaml",
         '<Color x:Key="SystemAccentColor">#FF4753E8</Color><SolidColorBrush x:Key="ToggleSwitchFillOn" Color="Red" />', None),
        ("Page.xaml.cs", 'Application.Current.Resources["SystemAccentColor"] = c;', "U10"),
        ("Page.xaml.cs", 'Application.Current.Resources["AccentButtonBackground"] = b;', "U10"),
        ("Page.xaml.cs", 'ConfirmButton.Style = (Style)Application.Current.Resources["AccentButtonStyle"];', None),
        # GTK: libadwaita's accent colours are defined in the two theme stylesheets.
        (ACCENT_ROOTS[0], "window?.tintColor = UIColor(brand)", None),
        (ACCENT_ROOTS[0], "window?.tintColor = a\nwindow?.tintColor = b", "U10"),
        (ACCENT_ROOTS[0], "content.tint(brand.primary)", "U10"),
        ("apps/ios/Sources/NetworkCoreApp/Other.swift", "window?.tintColor = UIColor(brand)", "U10"),
        ("a.swift", "if view.tintColor == .red { }", None),
        # The Mac follows the system accent: its app root may not tint.
        ("apps/ios/Sources/NetworkCoreMac/NetworkCoreMacApp.swift", "content.tint(brand.primary)", "U10"),
        (ACCENT_ROOTS[0], "window?.tintColor = a\nview.accentColor(b)", "U10"),
        ("apps/ios/Sources/NetworkCoreAppHost/Other.swift", "content.tint(brand.primary)", "U10"),
        ("a.css", "@define-color accent_color #ff0000;", "U10"),
        ("a.css", "@define-color accent_bg_color @brand_primary_fill;", "U10"),
        ("a.css", "window { accent-color: red; }", "U10"),
        ("a.css", ".accent { color: @brand_primary; }", "U10"),
        ("a.css", "button.accent:hover { background: @x; }", "U10"),
        ("a.css", ".brand-accent-row { color: @x; }", None),
        ("a.css", "/* @define-color accent_color #ff0000; */", None),
        ("a.css", "button.suggested-action { min-width: 80px; }", None),
        ("apps/linux-native/data/brand-light.css", "@define-color accent_color #4753E8;\n@define-color accent_bg_color #4F5BE8;", None),
        ("apps/linux-native/data/brand-dark.css", "@define-color accent_color #8994F8;", None),
        ("page.rs", 'provider.load_from_string("@define-color accent_bg_color #f00;");', "U10"),
        ("page.rs", 'provider.load_from_string(".accent { color: red; }");', "U10"),
        ("page.rs", 'label.add_css_class("accent");', "U10"),
        ("page.rs", 'button.add_css_class("suggested-action");', None),
        ("page.rs", 'label.add_css_class("brand-accent");', None),
    ]
    for path, source, expected in accents:
        got = check_accent(path, source)
        rule = got[0].split(": ", 2)[1].split(" ")[0] if got else None
        if rule != expected:
            failed += 1
            print(f"self-test: {path} {source!r} gave {rule}, expected {expected}")
    view = MAC_SETTINGS_VIEW
    app = MAC_SOURCES + "NetworkCoreMacApp.swift"
    scene = "struct A: App { var body: some Scene { Settings { MacSettingsView() } } }"
    settings_cases = [
        ({app: scene, view: "struct V: View { var body: some View { Form { } } }"}, False),
        ({app: "struct A: App { var body: some Scene { Window(\"a\", id: \"m\") { } } }",
          view: "struct V: View { }"}, True),
        # A `Settings` that is only a word in a comment or a string is not a scene.
        ({app: "// Settings { }\nlet s = \"Settings { }\"", view: "struct V: View { }"}, True),
        ({app: scene, view: "Picker(\"x\", selection: $a) { }\n.pickerStyle(.segmented)"}, True),
        ({app: scene, view: "Picker(\"x\", selection: $a) { }\n.pickerStyle(.menu)"}, False),
        ({app: scene, view: "Form { }\n.frame(maxWidth: 720)"}, True),
        ({app: scene, view: "Form { }\n.frame(maxWidth: .infinity)"}, False),
        ({app: scene, view: "TabView { }\n.frame(width: 620)"}, False),
        ({app: scene, view: "// .pickerStyle(.segmented) is not allowed here"}, False),
        ({app: scene, view: "Button(\"a\") { }\n.buttonStyle(.brandSecondary)"}, True),
        ({app: scene, view: "Button(\"a\") { }\n.buttonStyle(.brandPrimaryCompact)"}, True),
        ({app: scene, view: "Button(\"a\") { }\n.buttonStyle(.bordered)"}, False),
        ({app: scene}, True),
    ]
    for texts, expect in settings_cases:
        got = check_mac_settings(texts)
        if bool(got) != expect:
            failed += 1
            print(f"self-test: U13 {list(texts.values())[-1][:60]!r} gave {got or 'no finding'}, "
                  f"expected {'a finding' if expect else 'none'}")
    app_file = MAC_SOURCES + "MacProxies.swift"
    host_file = APP_HOST + "Rows.swift"
    mac_cases = [
        (check_mac_width, {app_file: "Form { }\n.frame(maxWidth: 720)"}, True),
        (check_mac_width, {app_file: "Form { }\n.frame(maxWidth: .infinity)"}, False),
        (check_mac_width, {app_file: "Text(\"a\")\n.frame(maxWidth: 520) // empty-state"}, False),
        (check_mac_width, {app_file: "Text(\"a\")\n.frame(maxWidth: 521) // empty-state"}, True),
        (check_mac_width, {app_file: "Text(\"a\")\n.frame(maxWidth: 480)"}, True),
        (check_mac_width, {app_file: "// .frame(maxWidth: 720) was here"}, False),
        (check_mac_width, {host_file: "Form { }\n.frame(maxWidth: 720)"}, False),
        (check_mac_push, {app_file: "NavigationLink { A() } label: { Text(\"a\") }"}, True),
        (check_mac_push, {app_file: "NavigationLink(\"a\") { A() }"}, True),
        (check_mac_push, {app_file: "Page()\n.navigationDestination(for: Int.self) { _ in }"}, True),
        (check_mac_push, {app_file: "// NavigationLink { } is not used here\nlet s = \"NavigationLink(\""}, False),
        (check_mac_push, {host_file: "NavigationLink { A() } label: { }"}, False),
        (check_mac_swipe, {host_file: "Row()\n.swipeActions { Button(\"a\") { } }"}, True),
        (check_mac_swipe, {host_file: "Row()\n#if os(iOS)\n.swipeActions { Button(\"a\") { } }\n#endif"}, False),
        (check_mac_swipe, {host_file: "Row()\n#if !os(macOS)\n.swipeActions { }\n#endif"}, False),
        (check_mac_swipe, {host_file: "Row()\n#if os(macOS)\n.contextMenu { }\n#else\n.swipeActions { }\n#endif"}, False),
        (check_mac_swipe, {host_file: "Row()\n#if os(macOS)\n.swipeActions { }\n#endif"}, True),
        (check_mac_swipe, {app_file: "Row()\n.swipeActions { }"}, False),
        (check_mac_form_inset, {app_file: "Form { A() }\n.formStyle(.grouped)\n.padding(20)"}, True),
        (check_mac_form_inset, {app_file: "GroupedForm(maxWidth: .infinity) { A() }\n.contentMargins(.horizontal, 8)"}, True),
        (check_mac_form_inset, {app_file: "GroupedForm { A() }\n.frame(maxWidth: .infinity)\n.safeAreaPadding(8)"}, True),
        (check_mac_form_inset, {app_file: "Form { A().padding(8) }\n.formStyle(.grouped)"}, False),
        (check_mac_form_inset, {app_file: "Form { A() }\n.formStyle(.grouped)\n.navigationTitle(\"a\")\nB().padding(8)"}, False),
        (check_mac_form_inset, {app_file: "VStack { Form { A() }.formStyle(.grouped) }\n.padding(8)"}, False),
        (check_mac_form_inset, {app_file: "Form { A() }\n.onChange(of: x) { y() }\n.padding(.top)"}, True),
        (check_mac_form_inset, {host_file: "Form { A() }\n.padding(8)"}, False),
        (check_mac_labels_hidden, {app_file: "Toggle(\"a\", isOn: $a)\n.toggleStyle(.switch)\n.labelsHidden()"}, True),
        (check_mac_labels_hidden, {app_file: "Toggle(isOn: $a) { Text(\"a\") }\n.labelsHidden()\n.toggleStyle(.switch)"}, True),
        (check_mac_labels_hidden, {app_file: "LabeledContent(\"a\") {\nToggle(\"a\", isOn: $a).labelsHidden()\n}"}, True),
        (check_mac_labels_hidden, {app_file: "Toggle(\"\", isOn: $a)\n.accessibilityLabel(\"a\")\n.toggleStyle(.switch)"}, False),
        (check_mac_labels_hidden, {app_file: "Picker(\"a\", selection: $a) { }\n.pickerStyle(.segmented)\n.labelsHidden()"}, False),
        (check_mac_labels_hidden, {app_file: "Toggle(\"a\", isOn: $a)\n.toggleStyle(.switch)\n// .labelsHidden() would hide it"}, False),
        (check_mac_labels_hidden, {app_file: "#if os(iOS)\nToggle(\"a\", isOn: $a).labelsHidden()\n#endif"}, False),
        (check_mac_labels_hidden, {host_file: "Toggle(\"a\", isOn: $a).labelsHidden()"}, False),
    ]
    for check, texts, expect in mac_cases:
        got = check(texts)
        if bool(got) != expect:
            failed += 1
            print(f"self-test: {check.__name__} {list(texts.values())[0][:60]!r} gave {got or 'no finding'}, "
                  f"expected {'a finding' if expect else 'none'}")
    # U19-U22: the macOS-like look of the Windows client, on a minimal tree of its files.
    look_keys = "".join(f'<Style x:Key="{key}" TargetType="Border" />' for key in MAC_STYLES[WIN_APP + "Theme/MacStyle.xaml"])
    good_look = {
        WIN_APP + "App.xaml": '<Source="Theme/BrandTokens.xaml" /><Source="Theme/MacStyle.xaml" />',
        WIN_APP + "Theme/BrandTokens.xaml": '<ResourceDictionary x:Key="HighContrast"><SolidColorBrush x:Key="MacAccentBrush" />',
        WIN_APP + "Theme/MacStyle.xaml": '<ResourceDictionary x:Key="HighContrast" />' + look_keys
        + '<Style TargetType="ToggleSwitch" BasedOn="{StaticResource MacSwitchStyle}" />',
        WIN_APP + "Theme/MacSidebar.xaml": '<ResourceDictionary x:Key="HighContrast" />',
        WIN_APP + "Theme/MacTable.xaml": '<ResourceDictionary x:Key="HighContrast" /><Style x:Key="MacTableRowStyle" />',
    }
    page = WIN_APP + "Pages/Page.xaml"
    mac_style_cases = [
        ({}, None),
        ({page: "<ToggleSwitch />"}, None),
        ({page: '<ToggleSwitch OnContent="On" />'}, "U20"),
        ({page: '<ToggleSwitch OffContent="Off" />'}, "U20"),
        ({page: '<ToggleSwitch OnContent="" OffContent="" Style="{StaticResource MacSwitchStyle}" />'}, None),
        ({page: '<ToggleSwitch Style="{StaticResource DefaultToggleSwitchStyle}" />'}, "U20"),
        ({page: "<Page.Resources><ControlTemplate TargetType=\"Button\"></ControlTemplate></Page.Resources>"}, "U21"),
        ({page: '<Button Style="{StaticResource DefaultTextBoxStyle}" />'}, "U21"),
        ({WIN_APP + "Pages/Dialog.cs": "var s = new ToggleSwitch { OnContent = strings[\"x\"] };"}, "U20"),
        ({WIN_APP + "Pages/Dialog.cs": "var s = new ToggleSwitch { OnContent = string.Empty, OffContent = string.Empty };"}, None),
        ({WIN_APP + "Pages/Dialog.cs": "button.Template = template;"}, "U21"),
        ({page: '<Border CornerRadius="10" />'}, "U22"),
        ({page: '<Border CornerRadius="0" />'}, None),
        ({page: '<Border CornerRadius="{StaticResource MacFormRadius}" />'}, None),
        ({page: '<Grid Margin="16,8" ui:UiGeometry.Role="page-content" />'}, "U22"),
        ({page: '<Grid Margin="32,8" ui:UiGeometry.Role="page-content" />'}, None),
        ({page: '<Grid Margin="{StaticResource MacPageMargin}" ui:UiGeometry.Role="page-content" />'}, None),
        ({page: '<Grid Padding="{StaticResource MacToolbarPadding}" ui:UiGeometry.Role="page-content" />'}, None),
        ({page: '<Style TargetType="ListViewItem"><Setter Property="MinHeight" Value="20" /></Style>'}, "U22"),
        ({page: '<Style TargetType="ListViewItem"><Setter Property="MinHeight" Value="32" /></Style>'}, None),
        ({WIN_APP + "App.xaml": '<Source="Theme/MacStyle.xaml" /><Source="Theme/BrandTokens.xaml" />'}, "U19"),
        ({WIN_APP + "Theme/MacStyle.xaml": '<ResourceDictionary x:Key="HighContrast" />' + look_keys}, "U19"),
        ({WIN_APP + "Theme/MacSidebar.xaml": "<ResourceDictionary />"}, "U19"),
        ({WIN_APP + "Theme/MacTable.xaml": '<ResourceDictionary x:Key="HighContrast" />'}, "U19"),
        ({WIN_APP + "Theme/MacStyle.xaml": good_look[WIN_APP + "Theme/MacStyle.xaml"]
          + '<Style x:Key="MacSwitchStyle"><ContentPresenter x:Name="OnContentPresenter" /></Style>'}, "U20"),
    ]
    for override, expect in mac_style_cases:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            tree = {**good_look, **override}
            for path, text in tree.items():
                (base / path).parent.mkdir(parents=True, exist_ok=True)
                (base / path).write_text(text, encoding="utf-8")
            got = check_mac_style(base, list(tree))
            rule = got[0].split(": ", 1)[1].split(" ")[0] if got else None
            if rule != expect:
                failed += 1
                print(f"self-test: mac style {list(override.values())[:1]!r} gave {rule}, expected {expect}")
    # U23: a wrapping TextBlock with Tight line bounds, on its own or through its style.
    tight_cases = [
        ('<TextBlock Text="a" TextLineBounds="Tight" />', False),
        ('<TextBlock Text="a" TextLineBounds="Tight" TextWrapping="Wrap" />', True),
        ('<TextBlock Text="a" TextLineBounds="Tight" TextWrapping="WrapWholeWords" />', True),
        ('<TextBlock Text="a" TextLineBounds="Tight" MaxLines="2" />', True),
        ('<TextBlock Text="a" TextLineBounds="Tight" MaxLines="1" />', False),
        ('<TextBlock Text="a" TextLineBounds="Full" TextWrapping="Wrap" />', False),
        ('<TextBlock Text="a" TextWrapping="Wrap" />', False),
        ('<Grid.Resources><Style x:Key="T" TargetType="TextBlock"><Setter Property="TextLineBounds" Value="Tight" /></Style></Grid.Resources>'
         '<TextBlock Style="{StaticResource T}" TextWrapping="Wrap" />', True),
        ('<Grid.Resources><Style x:Key="T" TargetType="TextBlock"><Setter Property="TextLineBounds" Value="Tight" /></Style>'
         '<Style x:Key="U" BasedOn="{StaticResource T}" TargetType="TextBlock" /></Grid.Resources>'
         '<TextBlock Style="{StaticResource U}" TextWrapping="Wrap" />', True),
        ('<Grid.Resources><Style x:Key="T" TargetType="TextBlock"><Setter Property="TextLineBounds" Value="Tight" /></Style></Grid.Resources>'
         '<TextBlock Style="{StaticResource T}" TextLineBounds="Full" TextWrapping="Wrap" />', False),
        ('<Style x:Key="T" TargetType="TextBlock"><Setter Property="TextLineBounds" Value="Tight" />'
         '<Setter Property="TextWrapping" Value="Wrap" /></Style>', True),
    ]
    for text, expect in tight_cases:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            (base / page).parent.mkdir(parents=True, exist_ok=True)
            (base / page).write_text(text, encoding="utf-8")
            if bool(check_tight_wrap(base, [page])) != expect:
                failed += 1
                print(f"self-test: tight-wrap {text[:70]!r} expected {'a finding' if expect else 'none'}")
    conditions = [("os(macOS)", True), ("os(iOS)", False), ("!os(macOS)", False), ("os(iOS) || os(macOS)", True),
                  ("canImport(UIKit)", False), ("canImport(AppKit)", True), ("DEBUG", True), ("DEBUG && os(iOS)", False),
                  ("compiler(>=6.2)", True), ("targetEnvironment(simulator)", True)]
    for condition, expected in conditions:
        if swift_condition(condition) != expected:
            failed += 1
            print(f"self-test: #if {condition} gave {not expected}, expected {expected}")
    # AccentColor colour sets: app and widget take primary, the Mac takes primaryFill, and white on it needs 4.5:1.
    def accent_json(light: str, dark: str) -> str:
        def comp(h: str) -> dict:
            return {"color-space": "srgb", "components": {"alpha": "1.000", "red": "0x" + h[0:2], "green": "0x" + h[2:4],
                                                          "blue": "0x" + h[4:6]}}
        return json.dumps({"colors": [
            {"color": comp(light), "idiom": "universal"},
            {"appearances": [{"appearance": "luminosity", "value": "dark"}], "color": comp(dark), "idiom": "universal"}]})
    tokens_swift = ("static let light = Palette(primary: Color(hex: 0x4753E8), primaryFill: Color(hex: 0x4F5BE8))\n"
                    "static let dark = Palette(primary: Color(hex: 0x98A2FA), primaryFill: Color(hex: 0x5B63E6))\n")
    app_path, mac_path, widget_path = (path for path, _ in ACCENT_ASSETS)
    good = {app_path: ("4753E8", "98A2FA"), mac_path: ("4F5BE8", "5B63E6"), widget_path: ("4753E8", "98A2FA")}
    accent_cases = [
        (good, "", "ok"),
        ({**good, mac_path: ("4753E8", "98A2FA")}, "", "U10"),
        ({**good, app_path: ("4F5BE8", "5B63E6")}, "", "U10"),
        ({**good, mac_path: ("4F5BE8", "5B63E7")}, "", "U10"),
        ({**good, mac_path: ("98A2FA", "98A2FA")}, "    98A2FA\n", "contrast"),
    ]
    for assets, extra, expect in accent_cases:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            (base / "apps/ios").mkdir(parents=True)
            (base / "apps/ios/project.yml").write_text(
                "".join("    ASSETCATALOG_COMPILER_GLOBAL_ACCENT_COLOR_NAME: AccentColor\n" for _ in assets), encoding="utf-8")
            brand = base / "apps/ios/Sources/NetworkCoreAppHost/BrandTokens.swift"
            brand.parent.mkdir(parents=True)
            brand.write_text(tokens_swift.replace("0x4F5BE8", "0x98A2FA") if expect == "contrast" else tokens_swift,
                             encoding="utf-8")
            for path, (light, dark) in assets.items():
                (base / path).parent.mkdir(parents=True, exist_ok=True)
                (base / path).write_text(accent_json(light, dark), encoding="utf-8")
            got = accent_assets(base, list(assets))
        ok = (not got) if expect == "ok" else (
            any("C-contrast" in f for f in got) if expect == "contrast" else bool(got))
        if not ok:
            failed += 1
            print(f"self-test: accent {expect} gave {got or 'no finding'}")
    # UL1 / UL2: the Linux style, on the real generator's output and on broken copies of it.
    tokens = design_tokens_module()
    good_theme = tokens.gtk_style("light")
    linux_cases = [
        (good_theme, "ok"),
        (tokens.gtk_style("dark"), "ok"),
        (good_theme.replace("min-width: 36px;", "min-width: 40px;", 1), "switch"),
        (good_theme.replace("\nwindowtitle .title {", "\nwindowtitle .titlex {", 1), "windowtitle .title"),
        (good_theme.replace("switch:checked {\n  background: @accent_bg_color;", "switch:checked {\n  background: @brand_raised;", 1),
         "accent"),
        (good_theme + "\n.x { color: #FF0000; }\n", "a colour is written"),
        ("/* nothing */", "not in the stylesheet"),
    ]
    for theme_text, expect in linux_cases:
        got = check_linux_theme("brand-x.css", theme_text, tokens.LINUX_METRICS, tokens.LINUX_REQUIRED_SELECTORS)
        ok = (not got) if expect == "ok" else any(expect in finding for finding in got)
        if not ok:
            failed += 1
            print(f"self-test: linux theme {expect!r} gave {got or 'no finding'}")
    source_cases = [
        ("apps/linux-native/src/window.rs", "let provider = gtk::CssProvider::new();", False),
        ("apps/linux-native/src/proxies_page.rs", "let provider = gtk::CssProvider::new();", True),
        ("apps/linux-native/src/proxies_page.rs", "provider.load_from_string(css);", True),
        ("apps/linux-native/src/overview_page.rs", "connect_switch.set_size_request(60, 30);", True),
        ("apps/linux-native/src/overview_page.rs", "switch.set_valign(gtk::Align::Center);", False),
        ("apps/linux-native/src/overview_page.rs", "// CssProvider is only in window.rs", False),
    ]
    for path, line, bad in source_cases:
        got = check_linux_sources(path, line)
        if bool(got) != bad:
            failed += 1
            print(f"self-test: linux source {path} {line!r} gave {got or 'no finding'}")
    total = (len(linux_cases) + len(source_cases) + len(accent_cases) + len(cases) + len(structure) + len(lists) + len(pushes) + len(copy) + len(tables) + len(controls)
             + len(toggles) + len(accents) + len(conditions) + len(settings_cases) + len(mac_cases))
    print(f"ui_lint self-test: {total - failed}/{total} passed")
    return 1 if failed else 0


if __name__ == "__main__":
    if "--self-test" in sys.argv[1:]:
        sys.exit(self_test())
    sys.exit(run(ROOT))

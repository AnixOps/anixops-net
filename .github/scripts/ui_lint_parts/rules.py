"""Moved out of ui_lint.py unchanged, see the module docstring there."""

from __future__ import annotations

import re
from dataclasses import dataclass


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

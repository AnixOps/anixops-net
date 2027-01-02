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
  U24 ios-secondary-text  grey text the system would draw on iOS, under 4.5:1 in light mode, in the Swift files an iOS
                      target can compile (not the Mac app, the tunnel or the command-line tool; macOS-only `#if` branches
                      are not read): `.secondary` or `secondaryLabel`; a `Section` with a title or header argument; a
                      `Text` or `Label` in a Section header or footer (or a `SettingsSection` footer), in a `LabeledContent`
                      / `GeoLabeledContent` value or a `ContentUnavailableView` description without `.brandChromeText()`,
                      `.brandSecondaryText()` or a `brand.` foreground style; `LabeledContent(value:)`; an unstyled second
                      line of a `Toggle` or `Picker` label. Views and helper functions of the app's own are not followed.
                      Checked by `check_ios_secondary` (ui_lint_parts/ios_text.py).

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

  U25 copy-length     a string over 80 Chinese or 200 English characters, placeholders not counted.
  U26 internal-term   a string names an implementation part (引擎 / engine, 隧道扩展, 回环, 内存, daemon ...).
  U27 clause-count    a string with more than 3 clauses, split at sentence ends and semicolons.
  U28 unused-string   an Android string that no code or resource refers to.
U25, U26 and U27 read the Android, catalogue and Apple tables; ui_lint_parts/copy_limits.py holds the words, the
limits and the per-key exceptions of the three.

Except for that table there is no allow list and no inline marker: a string that needs an exception is rewritten; a colour the tokens do not have is added to AnixOps Design and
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

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:  # run with -I or loaded by file path, the script directory is not on the path
    sys.path.insert(0, str(HERE))
from ui_lint_parts.rules import (  # noqa: E402,F401
    CSHARP,
    CSS,
    CSS_COLOUR,
    DEFAULT_LOOKS,
    DISABLED_SELECTOR,
    DISABLED_WORDS,
    FADE,
    HUES,
    KOTLIN,
    KOTLIN_HUES,
    LITERAL_RADIUS,
    MAC_GUTTER,
    MAC_ROW_HEIGHT,
    MAC_STYLES,
    MAC_THEME,
    RUST_GTK,
    Rule,
    SCOPES,
    SWIFT,
    Scope,
    WIN_APP,
    XAML,
    r,
)
from ui_lint_parts.copy_limits import check_length_and_terms, check_unused  # noqa: E402
from ui_lint_parts.ios_text import check_ios_secondary  # noqa: E402
from ui_lint_parts.structure import (  # noqa: E402,F401
    COPY_RULES_FILE,
    CopyEntry,
    FOLDED_NAME,
    PAIRS,
    PLACEHOLDER,
    SENTENCE_END,
    SETTINGS_COMPOSITES,
    SETTINGS_PAGES,
    SETTINGS_ROW_BUDGET,
    SETTINGS_ROW_VIEWS,
    SETTINGS_SECTION_BUDGET,
    TRAILING_CLOSURE,
    USER_LIST_WORD,
    android_entries,
    bracket_after,
    call_end,
    catalogue_entries,
    check_copy,
    check_lists,
    check_settings,
    close_of,
    containers,
    copy_entries,
    copy_rules,
    css_disabled_fades,
    is_list_page,
    line_of,
    mask_swift,
    max_sentences,
    pushed_pages,
    sentences,
    settings_budget,
    strip_comments,
    struct_body,
    user_list_foreach,
    xcstrings_entries,
)
from ui_lint_parts.controls import (  # noqa: E402,F401
    ACCENT_ASSETS,
    ACCENT_CSHARP,
    ACCENT_CSS,
    ACCENT_KOTLIN,
    ACCENT_ROOTS,
    ACCENT_RUST,
    ACCENT_SWIFT,
    ACCENT_THEME,
    ACCENT_TINTCOLOR,
    ACCENT_XAML_KEY,
    CHECKBOX_LINES,
    CHECKBOX_MESSAGE,
    CSS_CONTROL,
    CSS_LOOK,
    FORM_FILE,
    GTK_CHECK,
    ICONS,
    MODIFIER,
    NUMBER,
    OWN_LOOK,
    SWITCH_CONTAINERS,
    SYSTEM_CONTROLS,
    TOGGLE,
    XAML_ATTR,
    XAML_SETTER,
    XAML_STYLE,
    XAML_TAG,
    accent_assets,
    check_accent,
    check_controls,
    check_toggles,
    check_xaml,
    contrast_with_white,
    css_system_controls,
    gtk_checkboxes,
    mac_swift_files,
    macos_view,
    modifier_chain,
    open_groups,
    swift_condition,
)
from ui_lint_parts.mac_linux import (  # noqa: E402,F401
    APP_HOST,
    CONTENT_ASSIGN,
    EMPTY_STATE_MAX,
    FORM_OVERRIDE,
    FORM_START,
    LINUX_PROVIDER,
    LINUX_STYLE_MARK,
    LINUX_SWITCH_SIZE,
    LINUX_THEMES,
    LINUX_THEME_LOADER,
    MAC_CAP,
    MAC_SETTINGS_VIEW,
    MAC_SOURCES,
    PUSH,
    SWIPE,
    TIGHT_STYLE,
    _balanced,
    check_file,
    check_linux,
    check_linux_sources,
    check_linux_theme,
    check_mac_form_inset,
    check_mac_labels_hidden,
    check_mac_push,
    check_mac_settings,
    check_mac_style,
    check_mac_swipe,
    check_mac_width,
    check_structure,
    check_tight_wrap,
    css_outer,
    css_padding,
    css_px,
    css_rules,
    design_tokens_module,
    left_inset,
    tracked,
)

ROOT = Path(__file__).resolve().parents[2]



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
    entries = copy_entries(root, files)
    findings.extend(check_copy(entries))
    findings.extend(check_length_and_terms(entries, strip_placeholders, count_clauses))
    findings.extend(check_unused(root, files))
    for finding in findings:
        print(finding)
    if findings:
        print(f"\n{len(findings)} finding(s). Rules and fixes: docs/ui-ux.md, section 自动检查.", file=sys.stderr)
        return 1
    print("ui_lint: no findings")
    return 0


def strip_placeholders(text: str) -> str:
    return PLACEHOLDER.sub(" ", text)


def count_clauses(text: str) -> int:
    return sentences(text, semicolons=True)


def self_test_copy_limits() -> tuple[int, int]:
    """(cases, failures) of U25-U28."""
    android = "apps/android-native/app/src/main/res/values/strings.xml"
    catalogue = "crates/client-strings/catalogue.json"
    apple = "apps/ios/Sources/NetworkCoreAppHost/Localizable.xcstrings"

    def entry(text: str, lang: str = "zh", path: str = android, key: str = "k") -> CopyEntry:
        return CopyEntry(path, key, lang, text)

    excused = {("android", "k"): (("U25",), "legal")}
    cases = [
        ([entry("字" * 80)], {}, None),
        ([entry("字" * 81)], {}, "U25"),
        ([entry("字" * 80 + " %1$s {name}")], {}, None),
        ([entry("a" * 200, "en")], {}, None),
        ([entry("a" * 201, "en", catalogue)], {}, "U25"),
        ([entry("字" * 81, path=apple)], {}, "U25"),
        ([entry("字" * 81)], excused, None),
        ([entry("短")], excused, "U25"),  # the exception is stale: within the limit
        ([entry("字" * 81, key="other")], {("android", "gone"): (("U25",), "x")}, "U25"),
        ([entry("一；二；三。")], {}, None),
        ([entry("一；二；三；四。")], {}, "U27"),
        ([entry("一; 二; 三; 四", path=catalogue)], {}, "U27"),
        ([entry("One; two; three. Four.", "en")], {}, "U27"),
        ([entry("以 #、; 或 // 开头；第二句。第三句。")], {}, None),
        ([entry("1.1.1.1, example.com; two. Three.", "en")], {}, None),
        ([entry("一；二；三；四。", path=apple)], {}, "U27"),
        ([entry("内核引擎意外停止", path=apple)], {}, "U26"),
        ([entry("字" * 81, path="apps/windows-native/x.xcstrings")], {}, None),
        ([entry("内存")], {("android", "k"): (("U26",), "x")}, None),
        ([entry("短")], {("android", "k"): (("U26",), "x")}, "U26"),  # stale: no implementation word
        ([entry("一；二；三；四。")], {("android", "k"): (("U27",), "x")}, None),
        ([entry("一；二；三。")], {("android", "k"): (("U27",), "x")}, "U27"),  # stale: three clauses
        ([entry("内核引擎意外停止")], {}, "U26"),
        ([entry("The engine stopped", "en")], {}, "U26"),
        ([entry("隧道扩展未运行")], {}, "U26"),
        ([entry("回环地址")], {}, "U26"),
        ([entry("仅保存在内存中")], {}, "U26"),
        ([entry("Held in memory", "en", catalogue)], {}, "U26"),
        ([entry("重启内核")], {}, None),
        ([entry("WebSocket messages, core service", "en")], {}, None),
        ([entry("{engine}", "en")], {}, None),
    ]
    failed = 0
    for entries, exceptions, expected in cases:
        got = check_length_and_terms(entries, strip_placeholders, count_clauses, exceptions)
        rules = {f.split(": ", 2)[1].split(" ")[0] for f in got}
        if rules != ({expected} if expected else set()):
            failed += 1
            print(f"self-test: copy limits {entries[0].text[:40]!r} gave {rules or None}, expected {expected}")
    trees = [
        ({"java/A.kt": "text(R.string.a)"}, False),
        ({"java/A.kt": "text(R.plurals.a)"}, False),
        ({"AndroidManifest.xml": 'android:label="@string/a"'}, False),
        ({"java/A.kt": "text(R.string.ab)"}, True),
        ({}, True),
        ({"java/A.kt": 'text(R.string.a); res.getIdentifier("x", "string", p)'}, True),
    ]
    for sources, expect in trees:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            tree = {android: '<resources><string name="a">A</string></resources>',
                    **{"apps/android-native/app/src/main/" + name: text for name, text in sources.items()}}
            for path, text in tree.items():
                (base / path).parent.mkdir(parents=True, exist_ok=True)
                (base / path).write_text(text, encoding="utf-8")
            if bool(check_unused(base, list(tree))) != expect:
                failed += 1
                print(f"self-test: U28 {sources} expected {'a finding' if expect else 'none'}")
    return len(cases) + len(trees), failed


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
    ios = APP_HOST + "Rows.swift"

    def body(code: str) -> dict:
        return {ios: code}

    mac_cases += [
        (check_ios_secondary, body("Text(\"a\")\n.foregroundStyle(.secondary)"), True),
        (check_ios_secondary, body("let c = Color.secondary"), True),
        (check_ios_secondary, body("label.textColor = .secondaryLabel"), True),
        (check_ios_secondary, body("#if os(macOS)\nText(\"a\").foregroundStyle(.secondary)\n#endif"), False),
        (check_ios_secondary, body("#if os(iOS)\nx()\n#else\nfoo.foregroundStyle(.secondary)\n#endif"), False),
        (check_ios_secondary, {app_file: "Text(\"a\").foregroundStyle(.secondary)"}, False),
        (check_ios_secondary, body("switch k { case .secondary: return 1 }\nBrandButtonStyle(kind: .secondary)"), False),
        (check_ios_secondary, body("Text(\"a\").brandSecondaryText()\n// .secondary in a comment"), False),
        (check_ios_secondary, body("Section(\"a\") { Row() }"), True),
        (check_ios_secondary, body("Section(title) { Row() }"), True),
        (check_ios_secondary, body("Section { Row() } header: { Text(\"a\") }"), True),
        (check_ios_secondary, body("Section { Row() } header: { Text(\"a\").brandChromeText() }"), False),
        (check_ios_secondary, body("Section { Row() } footer: { Text(\"a\").foregroundStyle(brand.text2) }"), False),
        (check_ios_secondary, body("Section { Row() } footer: { Text(\"a\").foregroundStyle(.red) }"), True),
        (check_ios_secondary, body("Section { } footer: { VStack { Text(\"a\"); Text(\"b\") }.foregroundStyle(brand.text2) }"), False),
        (check_ios_secondary, body("Section { } footer: {\nVStack {\nif x {\nText(\"a\").brandChromeText()\n} else {\nText(\"b\")\n}\n}\n}"), True),
        (check_ios_secondary, body("Section { } footer: { Button(\"a\") { } }"), False),
        (check_ios_secondary, body("Section { } header: { Banner(a: b) }"), False),
        (check_ios_secondary, body("SettingsSection(header: \"a\") { Row() } footer: { Text(\"b\") }"), True),
        (check_ios_secondary, body("struct SettingsSection: View { var body: some View { Section { content } footer: { footer } } }"), False),
        (check_ios_secondary, body("LabeledContent(\"a\", value: b)"), True),
        (check_ios_secondary, body("LabeledContent(\"a\") { Text(b) }"), True),
        (check_ios_secondary, body("LabeledContent(\"a\") { Text(b).brandChromeText() }"), False),
        (check_ios_secondary, body("LabeledContent { Text(b) } label: { Text(\"a\") }"), True),
        (check_ios_secondary, body("GeoLabeledContent(\"a\") { Text(b).geometryValue() }"), True),
        (check_ios_secondary, body("GeoLabeledContent(\"a\", centered: true) { Text(b) }"), False),
        (check_ios_secondary, body("Toggle(isOn: $a) {\nText(\"a\")\nText(\"b\")\n}"), True),
        (check_ios_secondary, body("Toggle(isOn: $a) {\nText(\"a\")\nText(\"b\").brandChromeText()\n}"), False),
        (check_ios_secondary, body("ContentUnavailableView { Label(\"a\", systemImage: \"b\") } description: { Text(\"c\") }"), True),
        (check_ios_secondary, body("ContentUnavailableView(\"a\", systemImage: \"b\", description: Text(\"c\"))"), True),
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
    count, copy_failed = self_test_copy_limits()
    total += count
    failed += copy_failed
    print(f"ui_lint self-test: {total - failed}/{total} passed")
    return 1 if failed else 0


if __name__ == "__main__":
    if "--self-test" in sys.argv[1:]:
        sys.exit(self_test())
    sys.exit(run(ROOT))

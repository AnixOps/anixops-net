"""Moved out of ui_lint.py unchanged, see the module docstring there."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass
from pathlib import Path

from .rules import DISABLED_SELECTOR, FADE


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
# read from the views themselves. A view of rows only (`...Rows`) has no section of its own. OnDemandSections says "Sections" but draws a single Section. A view ending in
# Section / Sections / Rows that is not here fails U4: read it, add it, so new sections are never left uncounted.
SETTINGS_COMPOSITES = {
    "AppModeSection": (1, 1),     # AppModeViews.swift: the mode picker
    "AppModeRows": (0, 1),        # AppModeViews.swift: the mode picker as a row of a section
    "OnDemandSections": (1, 2),   # OnDemandSettingsView.swift (Mac): auto reconnect switch, Wi-Fi rules
    "OnDemandRows": (0, 2),       # OnDemandSettingsView.swift (iOS): auto reconnect switch, Wi-Fi rules link
    "ConnectOnLaunchRows": (0, 1),  # AutomationSections.swift: connect on launch
    "BlockQuicRows": (0, 1),      # BlockQuicSection.swift: the switch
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
        r"(?<![\w.])(?:(Section)(?=\s*[({])|(\w*(?:Sections?|Rows))\b|(" + "|".join(SETTINGS_ROW_VIEWS) + r")(?=\s*[({]))"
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

COPY_RULES_FILE = Path(__file__).resolve().parents[1] / "formal-copy.json"
PLACEHOLDER = re.compile(r"%(?:\d+\$)?(?:ll|l|h)?[@dusfxXc%]|\{[A-Za-z_][\w.]*\}|\\[nt'\"@?]")
SENTENCE_END = re.compile(r"[。！？]+|(?<=[\w)\]'\"’”%])[.!?]+(?=\s|$)")
# The same with semicolons: the clauses U27 counts.
CLAUSE_END = re.compile(r"[。！？；]+|(?<=[\w)\]'\"’”%])[.!?;]+(?=\s|$)")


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


def sentences(text: str, semicolons: bool = False) -> int:
    parts = [p for p in (CLAUSE_END if semicolons else SENTENCE_END).split(text) if p.strip(" \n\t\"'”’）)】」…")]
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

"""U24 ios-secondary-text: small grey text on iOS is `brand.text2`, never the system grey (docs/ui-ux.md,
「Apple 的次要文字」). See the module docstring of ui_lint.py. Read from the source: the Swift files an iOS target can
compile, as the iOS compiler sees them (macOS-only branches of `#if` are blanked)."""

from __future__ import annotations

import re

from .controls import swift_condition_view
from .structure import bracket_after, call_end, close_of, line_of, mask_swift

IOS_SOURCES = "apps/ios/Sources/"
# Targets no iOS build compiles. The packet tunnel has no interface.
NOT_IOS = ("NetworkCoreMac/", "NetworkCoreMacTunnel/", "NetworkCoreCLI/", "AuditRepro/", "NetworkCorePacketTunnel/")

SYSTEM_GREY = re.compile(r"(?<!case )(?<!kind: )\.secondary\b|\bsecondaryLabel\b")
CALL = re.compile(r"(?<![\w.])(Section|SettingsSection|LabeledContent|GeoLabeledContent|Toggle|Picker|"
                  r"ContentUnavailableView)(?=[ \t]*[({])")
BRAND_COLOUR = re.compile(r"\b(?:brand|Brand|BrandPalette\.\w+)\.")
HELPERS = ("brandChromeText", "brandSecondaryText")
# What the system greys: text of its own. A view of the app's own (a banner, a status line) styles its text inside and
# is not followed; a helper that returns a Text is not either.
GREYED = ("Text", "Label")
STACKS = ("VStack", "HStack", "ZStack", "Group", "LazyVStack", "LazyHStack", "ViewThatFits")
# The app's wrappers hand a caller's view on; the caller's closure is what is checked.
PASSED_ON = {"SettingsSection": ("footer", "content"), "GeoLabeledContent": ("value", "key")}
LABEL = re.compile(r"\s*([A-Za-z_]\w*)\s*:\s*(?=\{)")


def is_ios_source(path: str) -> bool:
    if not (path.startswith(IOS_SOURCES) and path.endswith(".swift")):
        return False
    return not path[len(IOS_SOURCES):].startswith(NOT_IOS)


def closures(view: str, opening: int) -> tuple[str, dict[str, int]]:
    """(arguments, {label: position of `{`}) of the call whose `(` or first `{` is at view[opening]; the first
    trailing closure has the label "". """
    args = ""
    k = opening
    if view[k] == "(":
        end = close_of(view, k)
        args = view[k + 1:end - 1]
        k = end
    found: dict[str, int] = {}
    m = re.compile(r"\s*(?=\{)").match(view, k)
    if m:
        found[""] = m.end()
        k = close_of(view, m.end())
        while True:
            m = LABEL.match(view, k)
            if not m:
                break
            found[m.group(1)] = m.end()
            k = close_of(view, m.end())
    return args, found


def views(view: str, start: int, end: int) -> list[tuple[int, str, list[tuple[str, str]], int]]:
    """The views of a view builder body view[start:end] as (position, head, modifiers, opening of the head's call or
    -1). `if`, `else` and `switch` are read through."""
    out: list[tuple[int, str, list[tuple[str, str]], int]] = []
    k = start
    word = re.compile(r"[A-Za-z_][\w.]*")
    while k < end:
        if view[k] in " \t\r\n;,":
            k += 1
            continue
        m = word.match(view, k)
        if not m:
            k = close_of(view, k) if view[k] in "({[" else k + 1
            continue
        head = m.group(0)
        if head in ("if", "else", "switch", "for"):
            brace = m.end()
            while brace < end and view[brace] != "{":
                brace = close_of(view, brace) if view[brace] in "([" else brace + 1
            if head == "else" and re.match(r"\s*if\b", view[m.end():]):
                k = m.end()
                continue
            stop = close_of(view, brace)
            out.extend(views(view, brace + 1, stop - 1))
            k = stop
            continue
        if head in ("case", "default"):
            colon = view.find(":", m.end(), end)
            k = end if colon < 0 else colon + 1
            continue
        if head in ("let", "var", "return"):
            newline = view.find("\n", m.end(), end)
            k = m.end() if head == "return" else (end if newline < 0 else newline)
            continue
        position, k = k, m.end()
        opening = bracket_after(view, k)
        if opening is not None:
            args_end = close_of(view, opening) if view[opening] == "(" else opening
            following = re.compile(r"\s*(?=\{)").match(view, args_end)
            if view[opening] == "{" or following:
                k = call_end(view, opening)
            else:
                k = args_end
        chain: list[tuple[str, str]] = []
        while True:
            mod = re.compile(r"\s*\.(\w+)").match(view, k)
            if not mod:
                break
            k = mod.end()
            at = bracket_after(view, k)
            args = ""
            if at is not None:
                stop = call_end(view, at)
                args = view[at:stop]
                k = stop
            chain.append((mod.group(1), args))
        out.append((position, head, chain, -1 if opening is None else opening))
    return out


def styled(chain: list[tuple[str, str]]) -> bool:
    return any(name in HELPERS or (name in ("foregroundStyle", "foregroundColor") and BRAND_COLOUR.search(args))
               for name, args in chain)


def unstyled(view: str, start: int, end: int, passed_on: tuple[str, ...]) -> list[tuple[int, str]]:
    """Text views of the body that the system would draw grey."""
    found: list[tuple[int, str]] = []
    for position, head, chain, opening in views(view, start, end):
        if styled(chain) or head in passed_on:
            continue
        if head in STACKS or head == "ForEach":
            _, blocks = closures(view, opening)
            if "" in blocks:
                found.extend(unstyled(view, blocks[""] + 1, close_of(view, blocks[""]) - 1, passed_on))
            continue
        if head in GREYED:
            found.append((position, head))
    return found


def check_file(path: str, text: str) -> list[str]:
    view = swift_condition_view(mask_swift(text), "iOS")
    found: list[str] = []

    def report(position: int, message: str) -> None:
        found.append(f"{path}:{line_of(text, position)}: U24 ios-secondary-text {message}")

    for m in SYSTEM_GREY.finditer(view):
        report(m.start(), f"the system grey `{m.group(0)}` on iOS is under 4.5:1; use .brandSecondaryText(), or "
               "`brand.text2` where the palette is at hand")

    structs = [(s.start(), close_of(view, s.end() - 1), s.group(1))
               for s in re.finditer(r"\bstruct\s+(\w+)\b[^{]*\{", view)]

    def passed_on(at: int) -> tuple[str, ...]:
        return tuple(n for a, b, name in structs if a < at < b for n in PASSED_ON.get(name, ()))

    def require(block: int, what: str) -> None:
        for position, head in unstyled(view, block + 1, close_of(view, block) - 1, passed_on(block)):
            report(position, f"`{head}` in {what} is drawn in the system grey; add .brandChromeText()")

    for m in CALL.finditer(view):
        name = m.group(1)
        if re.search(r"\b(?:struct|extension)\s+$", view[:m.start()]):
            continue
        opening = bracket_after(view, m.end())
        args, blocks = closures(view, opening)
        if name == "Section":
            if args.strip():
                report(m.start(), "Section with a title or header argument is drawn in the system grey; write "
                       "`Section { } header: { Text(...).brandChromeText() }`")
            for label in ("header", "footer"):
                if label in blocks:
                    require(blocks[label], f"a Section {label}")
        elif name == "SettingsSection":
            if "footer" in blocks:
                require(blocks["footer"], "a SettingsSection footer")
        elif name in ("LabeledContent", "GeoLabeledContent"):
            if re.search(r"(?<![\w.])value\s*:", args):
                report(m.start(), "LabeledContent(value:) is drawn in the system grey; write "
                       "`{ Text(verbatim: value).brandChromeText() }`")
            elif "centered: true" not in re.sub(r"\s+", " ", args):  # a centred GeoLabeledContent is not greyed
                content = blocks.get("content", blocks.get(""))
                if content is not None:
                    require(content, f"a {name} value")
        elif name in ("Toggle", "Picker"):
            label = blocks.get("label", blocks.get("") if name == "Toggle" else None)
            if label is None:
                continue
            lines = [v for v in views(view, label + 1, close_of(view, label) - 1) if v[1] == "Text"]
            for position, _, chain, _ in lines[1:]:
                if not styled(chain):
                    report(position, f"the subtitle of a {name} is drawn in the system grey; add .brandChromeText()")
        elif name == "ContentUnavailableView":
            if "description" in blocks:
                require(blocks["description"], "a ContentUnavailableView description")
            described = re.search(r"(?<![\w.])description\s*:\s*Text\b", args)
            if described and not re.search(r"brandChromeText|brandSecondaryText|brand\.text2", args):
                report(m.start(), "the description of a ContentUnavailableView is drawn in the system grey; add "
                       ".foregroundStyle(brand.text2) to its Text (the argument stays a Text)")
    return found


def check_ios_secondary(texts: dict[str, str]) -> list[str]:
    return [finding for path, text in texts.items() if is_ios_source(path) for finding in check_file(path, text)]

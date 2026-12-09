#!/usr/bin/env python3
"""Temporary-code markers carry an owner and a removal condition (docs/MAINTAINERS.md "代码量限制").

In the hand-written source files (the set check-file-size.py counts), a marker word (the four in WORDS below, upper
case, whole word) must be written `<WORD>(<owner>, <removal condition>)`, for example
`// <WORD>(kalijerry, remove after 1.4.0): ...`. A marker without the owner and the condition fails.

Existing non-conforming markers are recorded per file in `[[todo_baseline]]` of .github/code-limits.toml. The count of a
file may not grow (a file not listed has a baseline of 0, so a new file with such a marker fails); when it shrinks the
check prints the new number to record, and an entry whose file has none left must be removed.

`--self-test` checks the rules on samples first.
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import code_limits as cl  # noqa: E402

# The marker words are assembled so that this file does not carry a marker itself.
WORDS = "|".join(("TO" + "DO", "FIX" + "ME", "HA" + "CK", "X" + "XX"))
MARKER = re.compile(r"\b(?:%s)\b" % WORDS)
EXAMPLE = "TO" + "DO(<负责人>, <移除条件>)，例如 TO" + "DO(kalijerry, remove after 1.4.0)"
CONFORMING = re.compile(r"\b(?:%s)\(\s*[A-Za-z0-9_.-]+\s*,\s*[^\s)][^)]*\)" % WORDS)


def nonconforming(text: str) -> list:
    """Line numbers (1-based) of markers that lack the `(owner, condition)` part."""
    bad = []
    for number, line in enumerate(text.splitlines(), 1):
        for match in MARKER.finditer(line):
            if not CONFORMING.match(line, match.start()):
                bad.append(number)
    return bad


def evaluate(found: dict, config: dict):
    """found: path -> list of line numbers. Returns (errors, notices)."""
    errors, notices = [], []
    baseline = {}
    for entry in config.get("todo_baseline", []):
        if entry["path"] in baseline:
            errors.append(f"{cl.CONFIG}: {entry['path']} 重复登记")
        baseline[entry["path"]] = entry["count"]
    for path in sorted(found):
        count, allowed = len(found[path]), baseline.get(path, 0)
        if count > allowed:
            where = ", ".join(str(n) for n in found[path][:8])
            errors.append(
                f"{path}: {count} 处不合规的临时代码标记（基线 {allowed}），行 {where}；"
                f"请写成 {EXAMPLE}"
            )
        elif count < allowed:
            notices.append(f"{path}: 不合规标记现为 {count} 处，低于基线 {allowed}；请把 {cl.CONFIG} 里的 count 改为 {count}")
    for path, allowed in sorted(baseline.items()):
        if path not in found:
            errors.append(f"{path}: 已没有不合规的临时代码标记（或文件已不存在），请从 {cl.CONFIG} 的 [[todo_baseline]] 移除")
    return errors, notices


def self_test() -> int:
    ok_lines = [
        "// TODO(kalijerry, remove after 1.4.0): split this",
        "# FIXME(kalijerry, when the kernel pin moves) text",
        "/* HACK(alice, after issue 12 closes) */",
    ]
    bad_lines = ["// TO" + "DO: later", "# FIX" + "ME", "x = 1  // HA" + "CK(kalijerry)", "// TO" + "DO(kalijerry, )", "// XX" + "X fix"]
    ignored = ["// todo: lowercase is prose", "let TODOS = 1;", "MYTODO", "// FIXMEUP"]
    cases = []
    for line in ok_lines:
        cases.append((f"conforming '{line}'", nonconforming(line) == []))
    for line in bad_lines:
        cases.append((f"non-conforming '{line}'", nonconforming(line) == [1]))
    for line in ignored:
        cases.append((f"not a marker '{line}'", nonconforming(line) == []))
    cases.append(("line numbers", nonconforming("a\n// TO" + "DO x\nb\n// FIX" + "ME y") == [2, 4]))
    config = {"todo_baseline": [
        {"path": "a.rs", "count": 2}, {"path": "b.rs", "count": 2}, {"path": "c.rs", "count": 1}, {"path": "gone.rs", "count": 1},
    ]}
    found = {"a.rs": [1, 2], "b.rs": [1], "c.rs": [1, 2], "new.rs": [5]}
    errors, notices = evaluate(found, config)
    joined = "\n".join(errors)
    cases += [
        ("count at baseline passes", "a.rs" not in joined),
        ("count below baseline is a notice", "b.rs" not in joined and any("b.rs" in n for n in notices)),
        ("count above baseline fails", "c.rs" in joined),
        ("new file with markers fails", "new.rs" in joined),
        ("entry with no markers left fails", "gone.rs" in joined),
    ]
    failed = [name for name, ok in cases if not ok]
    for name in failed:
        print(f"self-test '{name}': failed")
    if failed:
        return 1
    print(f"self-test: {len(cases)} cases pass")
    return 0


def main() -> int:
    config = cl.load_config()
    found = {}
    for path, data in cl.source_files(config).items():
        lines = nonconforming(data.decode("utf-8", errors="replace"))
        if lines:
            found[path] = lines
    errors, notices = evaluate(found, config)
    for line in notices:
        print(f"::notice file={cl.CONFIG}::{line}")
    for line in errors:
        print(f"::error file={cl.CONFIG}::{line}")
    if errors:
        return 1
    print(f"临时代码标记：{sum(len(v) for v in found.values())} 处不合规，均在基线内")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv[1:] else main())

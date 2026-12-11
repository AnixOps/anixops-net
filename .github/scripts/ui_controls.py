#!/usr/bin/env python3
"""Fail when a control is cut off or two controls on one line differ in height (docs/ui-ux.md, "自动检查", second layer).

    python3 -I .github/scripts/ui_controls.py <directory> [--out <directory>]
    python3 -I .github/scripts/ui_controls.py --self-test

<directory> holds the `<name>.layout.json` files of a platform's screenshot run (the Windows dump is written by
apps/windows-native/src/AnixOps.Net.App/Layout/LayoutDump.cs, see ui_geometry.py for the common part of the format).
ui_geometry.py measures what is whole on the picture; this script reads two more top-level arrays that the Windows dump
writes, in the picture's pixels with the origin at its top left:

    "cut":      [{"kind": "button", "name": "...", "label": "...", "frame": [x, y, w, h], "reach": [x0, x1]}]
    "controls": [{"kind": "push" | "popup" | "field", "name": "...", "label": "...", "frame": [x, y, w, h],
                  "group": "g3"}]

`cut` lists the controls and texts that stick out sideways of what can be reached: the picture, the visible panel of a
dialog, the frame of a scroll area that does not scroll sideways (`reach` is its left and right edge). `group` is the id of
the nearest ancestor panel of a control, so controls on one line of one panel share it.

  G13 cut control      any entry of `cut`: the control is clipped or out of sight, as a button of a dialog that is wider
                       than the dialog, which the node list of ui_geometry.py leaves out as it is not whole
  G14 control heights  two controls of kind push, popup or field in one group, on the same line (their vertical
                       extents overlap and their vertical centres are within 4 px), whose heights differ by more
                       than 1 pt (`scale` pixels)

A Windows layout must have both arrays (a dump that does not write them is a broken dump and fails); a layout of another
platform is checked only if it has them. There is no allow list and no inline marker.

Every violation is a GitHub `::error title=G<n>::<page> <control> ...` line, and `controls-report.json` in the output
directory lists the pages and violations.

Standard library only.
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
from collections import Counter
from pathlib import Path

LINE_CENTRE_PX = 4.0
HEIGHT_KINDS = ("push", "popup", "field")
REPORT = "controls-report.json"
ARRAYS_REQUIRED = ("windows",)


class LayoutError(Exception):
    pass


def describe(entry: dict) -> str:
    name = entry.get("name") or "-"
    label = entry.get("label") or ""
    return f"{entry.get('kind', '?')} '{name}'" + (f" \"{label}\"" if label else "")


def number_list(value, count: int, what: str) -> list[float]:
    if (not isinstance(value, list) or len(value) != count
            or not all(isinstance(v, (int, float)) and not isinstance(v, bool) for v in value)):
        raise LayoutError(f"{what} must be a list of {count} numbers")
    return [float(v) for v in value]


def check_cut(page: str, layout: dict) -> list[dict]:
    found = []
    scale = float(layout.get("scale") or 1)
    for entry in layout["cut"]:
        x, _, w, _ = number_list(entry.get("frame"), 4, f"{page}: cut frame")
        left, right = number_list(entry.get("reach"), 2, f"{page}: cut reach")
        over = max(left - x, x + w - right, 0.0)
        side = "left" if left - x >= x + w - right else "right"
        found.append({
            "rule": "G13", "page": page, "control": describe(entry), "side": side,
            "measured_px": round(over, 2), "measured_pt": round(over / scale, 2),
            "message": f"{page} {describe(entry)} sticks out of the {side} of what can be reached by {over:.1f} px "
                       f"({over / scale:.1f} pt)",
        })
    return found


def check_heights(page: str, layout: dict) -> tuple[list[dict], int]:
    found = []
    pairs = 0
    scale = float(layout.get("scale") or 1)
    groups: dict[str, list[tuple[dict, list[float]]]] = {}
    for entry in layout["controls"]:
        if entry.get("kind") not in HEIGHT_KINDS:
            continue
        frame = number_list(entry.get("frame"), 4, f"{page}: control frame")
        groups.setdefault(str(entry.get("group", "")), []).append((entry, frame))
    for group, members in sorted(groups.items()):
        for i, (a, fa) in enumerate(members):
            for b, fb in members[i + 1:]:
                top, bottom = max(fa[1], fb[1]), min(fa[1] + fa[3], fb[1] + fb[3])
                centres = abs((fa[1] + fa[3] / 2) - (fb[1] + fb[3] / 2))
                if bottom - top <= 0 or centres > LINE_CENTRE_PX:
                    continue
                pairs += 1
                diff = abs(fa[3] - fb[3])
                if diff > scale + 1e-6:
                    found.append({
                        "rule": "G14", "page": page, "group": group, "control": describe(a), "other": describe(b),
                        "measured_px": round(diff, 2), "measured_pt": round(diff / scale, 2),
                        "message": f"{page} {describe(a)} is {fa[3] / scale:.1f} pt high, {describe(b)} next to it "
                                   f"{fb[3] / scale:.1f} pt (group {group}): differ by {diff / scale:.1f} pt, tolerance 1 pt",
                    })
    return found, pairs


def check_layout(stem: str, layout: dict) -> tuple[list[dict], list[str], dict]:
    problems = []
    platform = layout.get("platform")
    present = [key for key in ("cut", "controls") if isinstance(layout.get(key), list)]
    if len(present) < 2:
        if platform in ARRAYS_REQUIRED:
            missing = [key for key in ("cut", "controls") if key not in present]
            return [], [f"{stem}.layout.json ({platform}) has no {' and no '.join(repr(k) for k in missing)}: "
                        "the dump does not write the arrays this check reads"], {"page": stem, "checked": False}
        if not present:
            return [], [], {"page": stem, "platform": platform, "checked": False}
        problems.append(f"{stem}.layout.json has only one of 'cut' and 'controls'")
        return [], problems, {"page": stem, "platform": platform, "checked": False}
    page = str(layout.get("page") or stem)
    try:
        cut = check_cut(page, layout)
        heights, pairs = check_heights(page, layout)
    except LayoutError as error:
        return [], [f"{stem}.layout.json: {error}"], {"page": stem, "checked": False}
    info = {"page": stem, "platform": platform, "checked": True, "cut": len(layout["cut"]),
            "controls": len(layout["controls"]), "same_line_pairs": pairs, "violations": len(cut) + len(heights)}
    return cut + heights, problems, info


def check_directory(directory: Path) -> tuple[list[dict], list[str], dict]:
    violations: list[dict] = []
    problems: list[str] = []
    pages = []
    files = sorted(directory.glob("*.layout.json"))
    if not files:
        problems.append(f"no layout files in {directory}")
    for path in files:
        stem = path.name[: -len(".layout.json")]
        try:
            layout = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as error:
            problems.append(f"{path.name}: {error}")
            continue
        if not isinstance(layout, dict):
            problems.append(f"{path.name}: not an object")
            continue
        found, issues, info = check_layout(stem, layout)
        violations.extend(found)
        problems.extend(issues)
        pages.append(info)
        if info.get("checked"):
            print(f"{stem}: {info['controls']} controls, {info['same_line_pairs']} on one line, {info['cut']} cut, "
                  f"{info['violations']} violations")
    report = {
        "schema": 1, "pages": pages, "problems": problems, "violations": violations,
        "summary": dict(sorted(Counter(v["rule"] for v in violations).items())),
    }
    return violations, problems, report


def run(directory: Path, out: Path) -> int:
    violations, problems, report = check_directory(directory)
    out.mkdir(parents=True, exist_ok=True)
    (out / REPORT).write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for problem in problems:
        print(f"::error title=layout files::{problem}")
    for violation in violations:
        print(f"::error title={violation['rule']}::{violation['message']}")
    if violations or problems:
        print(f"{len(violations)} control violations, {len(problems)} problems with the files: {report['summary']}")
        return 1
    print(f"{len([p for p in report['pages'] if p.get('checked')])} layouts, no control violations")
    return 0


# ---------------------------------------------------------------- self-test

def fixture(platform: str = "windows", scale: float = 2.0, cut=None, controls=None) -> dict:
    layout: dict = {"schema": 1, "platform": platform, "page": "subscriptions", "theme": "light", "language": "en",
                    "scale": scale, "size": [800, 600], "form": True, "nodes": []}
    if cut is not None:
        layout["cut"] = cut
    if controls is not None:
        layout["controls"] = controls
    return layout


def control(kind: str, y: float, h: float, group: str = "g1", x: float = 10, name: str = "c") -> dict:
    return {"kind": kind, "name": name, "label": "", "frame": [x, y, 100, h], "group": group}


def self_test() -> int:
    failures: list[str] = []

    def rules(layout: dict) -> tuple[list[str], list[str]]:
        found, problems, _ = check_layout("page", layout)
        return sorted(v["rule"] for v in found), problems

    def expect(what: str, layout: dict, want: list[str], want_problem: bool = False) -> None:
        got, problems = rules(layout)
        if got != want or bool(problems) != want_problem:
            failures.append(f"{what}: wanted {want} problems={want_problem}, got {got} {problems}")

    whole = {"kind": "button", "name": "Remove", "label": "", "frame": [100, 10, 40, 40], "reach": [0, 800]}
    clipped = {"kind": "button", "name": "Remove", "label": "", "frame": [770, 10, 40, 40], "reach": [0, 800]}
    expect("nothing cut", fixture(cut=[], controls=[]), [])
    expect("a cut control fails", fixture(cut=[clipped], controls=[]), ["G13"])
    expect("a whole entry in cut still fails (the dump decides)", fixture(cut=[whole], controls=[]), ["G13"])
    found, _, _ = check_layout("page", fixture(cut=[clipped], controls=[]))
    if not found or "10.0 px" not in found[0]["message"] or "Remove" not in found[0]["message"] or "subscriptions" not in found[0]["message"]:
        failures.append(f"the G13 message must name the page, the control and the overshoot: {found}")
    expect("same height on one line", fixture(cut=[], controls=[control("push", 100, 48), control("popup", 100, 48)]), [])
    expect("1 pt apart is within tolerance", fixture(cut=[], controls=[control("push", 100, 48), control("field", 101, 50)]), [])
    expect("a 62 px popup beside a 48 px button", fixture(cut=[], controls=[control("push", 100, 48), control("popup", 93, 62)]), ["G14"])
    expect("different lines are not compared", fixture(cut=[], controls=[control("push", 100, 48), control("popup", 300, 62)]), [])
    expect("different groups are not compared", fixture(cut=[], controls=[control("push", 100, 48), control("popup", 93, 62, group="g2")]), [])
    expect("centres far apart are another line", fixture(cut=[], controls=[control("push", 100, 48), control("popup", 130, 62)]), [])
    expect("other kinds are not compared", fixture(cut=[], controls=[control("push", 100, 48), control("other", 100, 90)]), [])
    expect("a layout without the arrays fails on Windows", fixture(), [], True)
    expect("a layout with one array fails on Windows", fixture(cut=[]), [], True)
    expect("another platform without the arrays is skipped", fixture(platform="linux"), [])
    expect("another platform with the arrays is checked", fixture(platform="linux", cut=[clipped], controls=[]), ["G13"])
    expect("a broken frame is a problem", fixture(controls=[{"kind": "push", "frame": [1, 2], "group": "g"}], cut=[]), [], True)
    with tempfile.TemporaryDirectory() as temp:
        shots = Path(temp) / "shots"
        shots.mkdir()
        (shots / "ok.layout.json").write_text(json.dumps(fixture(cut=[], controls=[control("push", 1, 48)])), encoding="utf-8")
        out = Path(temp) / "out"
        if run(shots, out) != 0 or not (out / REPORT).is_file():
            failures.append("a directory of correct layouts must pass and write the report")
        (shots / "bad.layout.json").write_text(json.dumps(fixture(cut=[clipped], controls=[])), encoding="utf-8")
        if run(shots, out) == 0:
            failures.append("a directory with a cut control must fail")
        else:
            report = json.loads((out / REPORT).read_text(encoding="utf-8"))
            if report["summary"] != {"G13": 1}:
                failures.append(f"the report must count the violations per rule: {report['summary']}")
        empty = Path(temp) / "empty"
        empty.mkdir()
        if run(empty, out) == 0:
            failures.append("a directory without layouts must fail")
    for failure in failures:
        print(f"::error title=ui_controls self-test::{failure}")
    if failures:
        return 1
    print("ui_controls self-test passed")
    return 0


def main() -> int:
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Check layouts for cut controls (G13) and uneven control heights (G14).")
    parser.add_argument("directory", nargs="?", type=Path, help="holds <name>.layout.json files")
    parser.add_argument("--out", type=Path, help=f"where {REPORT} goes (default: the directory)")
    parser.add_argument("--self-test", action="store_true", help="check the checker on synthetic layouts")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if args.directory is None:
        parser.error("a directory is required")
    return run(args.directory, args.out or args.directory)


if __name__ == "__main__":
    sys.exit(main())

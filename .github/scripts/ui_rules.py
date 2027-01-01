#!/usr/bin/env python3
"""Coverage and self-check gate for the interface rules (docs/ui-ux.md, 「规则覆盖与自查」).

    python3 .github/scripts/ui_rules.py --check
    python3 .github/scripts/ui_rules.py --selfcheck-template
    python3 .github/scripts/ui_rules.py --pr-body body.md --changed changed-files.txt
    python3 .github/scripts/ui_rules.py --self-test

docs/ui-rules.json registers every interface rule: the 210 numbered rules of the vendored design ledger
(third_party/anixops-design/guidelines/rules.json), plus the un-numbered requirements and client-document rules that
have an id (ui-ux#..., mesh#..., color#... and so on). Each entry names the automated checks that really block in
CI (`checks`, ids from CHECKS below, each naming the file that implements it) and/or a Chinese self-check question
(`selfcheck`) that a pull request touching interface code has to answer, or a reason it needs neither
(`not-applicable`, `pending-kernel`).

--check fails when
  - a vendored rule id has no entry, or an entry names an id that is neither vendored nor an un-numbered requirement;
  - an entry names a check that is not in CHECKS, or whose file is missing from the repository;
  - an entry has none of checks, selfcheck and a reason, or its fields contradict its status.
--pr-body fails when the changed files include interface code and the pull request description has no section
`## 界面自查` with one line per self-check rule id, `- <ID> 符合` or `- <ID> 不涉及`; a missing id, an unknown
conclusion or `不符合` fails with the list.

The ID in a line is the part after the colon of a vendored id (`A1` for `actions:A1`) and the whole id otherwise
(`ui-ux#destructive`). `platforms: ["all"]` means ios, macos, android, windows-native and linux-native.

Standard library only.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RULES_FILE = ROOT / "docs/ui-rules.json"
VENDORED = ROOT / "third_party/anixops-design/guidelines/rules.json"

SCRIPTS = ".github/scripts/"
ANDROID_TESTS = "apps/android-native/app/src/test/java/io/anixops/net/"
APPLE_TESTS = "apps/ios/Tests/NetworkCoreBridgeTests/"
WINDOWS_TESTS = "apps/windows-native/tests/"

# Check id -> a path in the repository (file or directory) that implements it. A check is only listed here when it
# runs and blocks in CI; --check fails when the path is missing, so a deleted check cannot stay registered.
CHECKS = {
    **{f"ui_lint:U{n}": SCRIPTS + "ui_lint.py" for n in (*range(1, 27), 28)},
    # The macOS-like style of the native Linux window: the generated theme carries it (UL1), the code adds nothing to it (UL2).
    **{f"ui_lint:UL{n}": SCRIPTS + "ui_lint.py" for n in (1, 2)},
    "apple_strings": SCRIPTS + "apple_strings.py",
    "neutral_terms": SCRIPTS + "neutral_terms.py",
    "no_presets": SCRIPTS + "no_presets.py",
    "design_tokens": SCRIPTS + "design_tokens.py",
    "ui_contrast": SCRIPTS + "ui_contrast.py",
    "sync_design": SCRIPTS + "sync_design.py",
    "windows_icons": SCRIPTS + "windows_icons.py",
    "ui_rules:pr-body": SCRIPTS + "ui_rules.py",
    "linux:a11y": SCRIPTS + "linux-native-a11y.py",
    "windows:UiTests": WINDOWS_TESTS + "AnixOps.Net.App.UiTests",
    "windows:MeshTests": WINDOWS_TESTS + "AnixOps.Net.Presentation.Tests/MeshTests.cs",
    "android:DensityTest": ANDROID_TESTS + "ui/DensityTest.kt",
    "android:EntryTest": ANDROID_TESTS + "ui/EntryTest.kt",
    "android:LanguageTest": ANDROID_TESTS + "ui/LanguageTest.kt",
    "android:CodeTextsTest": ANDROID_TESTS + "CodeTextsTest.kt",
    "ios:EntryInvariantTests": "apps/ios/UITests/NetworkCoreApp/EntryInvariantTests.swift",
    "macos:MacEntryInvariantTests": "apps/ios/UITests/NetworkCoreMac/MacEntryInvariantTests.swift",
    "macos:MacAccessibilityAuditTests": "apps/ios/UITests/NetworkCoreMac/MacAccessibilityAuditTests.swift",
    "apple:SystemColourContrastTests": "apps/ios/UITests/NetworkCoreApp/SystemColourContrastTests.swift",
    "apple:CommandPaletteTests": APPLE_TESTS + "CommandPaletteTests.swift",
    "apple:LatencyGradeTests": APPLE_TESTS + "LatencyGradeTests.swift",
    "apple:LocalizationCatalogueTests": APPLE_TESTS + "LocalizationCatalogueTests.swift",
    "apple:MeshViewTests": APPLE_TESTS + "MeshViewTests.swift",
    "apple:MeshRegionRequestTests": APPLE_TESTS + "MeshRegionRequestTests.swift",
    # The shared screenshot geometry checker (Linux, Android, Windows native and the iOS screenshots; macOS follows).
    **{f"ui_geometry:G{n}": SCRIPTS + "ui_geometry.py" for n in (1, 3, 4, 5, 6, 7, 8, 9, 11, 12)},
    # The sizes of the macOS-like style on the Linux screenshots: switch, sidebar row, node-table row.
    **{f"ui_geometry:L{n}": SCRIPTS + "ui_geometry.py" for n in (1, 2, 3)},
    # Controls that are cut off (G13) and controls of one line that differ in height (G14), from the Windows layout dump.
    **{f"ui_controls:G{n}": SCRIPTS + "ui_controls.py" for n in (13, 14)},
}

STATUSES = ("automated", "partial", "selfcheck", "not-applicable", "pending-kernel")
PLATFORMS = ("ios", "macos", "android", "windows-native", "linux-native")

# Paths that are interface code: a pull request changing one needs the 界面自查 section.
INTERFACE_PATHS = (
    re.compile(r"^apps/ios/Sources/"),
    re.compile(r"^apps/android-native/app/src/main/"),
    re.compile(r"^apps/windows-native/src/AnixOps\.Net\.App/"),
    re.compile(r"^apps/linux-native/(src|data)/"),
    re.compile(r"^crates/client-strings/"),
)

SECTION = "界面自查"
HEADING = re.compile(r"^##\s+" + SECTION + r"\s*$")
ANY_HEADING = re.compile(r"^#{1,2}\s")
LINE = re.compile(r"^\s*[-*]\s+(?:\[[ xX]\]\s+)?(\S+)\s+(符合|不涉及|不符合)(?=$|[\s：:，,。])")
LINE_ANY = re.compile(r"^\s*[-*]\s+(?:\[[ xX]\]\s+)?(\S+)(?:\s+(\S+))?")


def display_id(rule_id: str) -> str:
    return rule_id.partition(":")[2] or rule_id


def vendored_ids(text: str) -> list[str]:
    return [rule["id"] for rule in json.loads(text)["rules"]]


def validate(vendored: list[str], entries: list[dict], exists) -> list[str]:
    """All problems of the registry. `exists(path)` tells whether a check's file is in the repository."""
    errors: list[str] = []
    seen: dict[str, dict] = {}
    for entry in entries:
        rule_id = entry.get("id")
        if not isinstance(rule_id, str) or not rule_id:
            errors.append(f"an entry has no id: {entry!r}")
            continue
        if rule_id in seen:
            errors.append(f"{rule_id}: listed twice")
        seen[rule_id] = entry
    known = set(vendored)
    for rule_id in vendored:
        if rule_id not in seen:
            errors.append(f"{rule_id}: vendored rule has no entry in docs/ui-rules.json")
    shown: dict[str, str] = {}
    for rule_id, entry in seen.items():
        if ":" in rule_id and rule_id not in known:
            errors.append(f"{rule_id}: no such rule in the vendored guidelines/rules.json")
        if ":" not in rule_id and "#" not in rule_id:
            errors.append(f"{rule_id}: an un-numbered requirement id looks like topic#name")
        short = display_id(rule_id)
        if short in shown:
            errors.append(f"{rule_id}: same short id as {shown[short]}")
        shown[short] = rule_id
        status = entry.get("status")
        checks = entry.get("checks", [])
        selfcheck = entry.get("selfcheck")
        reason = entry.get("reason")
        if status not in STATUSES:
            errors.append(f"{rule_id}: status {status!r} is not one of {', '.join(STATUSES)}")
        if not entry.get("source"):
            errors.append(f"{rule_id}: no source")
        platforms = entry.get("platforms")
        if not isinstance(platforms, list) or any(p != "all" and p not in PLATFORMS for p in platforms):
            errors.append(f"{rule_id}: platforms must be a list of all or {', '.join(PLATFORMS)}")
        elif status != "not-applicable" and not platforms:
            errors.append(f"{rule_id}: platforms is empty")
        if not isinstance(checks, list):
            errors.append(f"{rule_id}: checks must be a list")
            checks = []
        for check in checks:
            if check not in CHECKS:
                errors.append(f"{rule_id}: check {check!r} is not in CHECKS of ui_rules.py")
            elif not exists(CHECKS[check]):
                errors.append(f"{rule_id}: check {check!r} names {CHECKS[check]}, which does not exist")
        if not checks and not selfcheck and not reason:
            errors.append(f"{rule_id}: no checks, no selfcheck and no not-applicable / pending-kernel reason")
        if selfcheck is not None:
            if not isinstance(selfcheck, str) or not re.search(
                    r"[（(]" + re.escape(short) + r"[）)]$", selfcheck):
                errors.append(f"{rule_id}: selfcheck must be a question ending with ({short})")
        if status == "automated" and (not checks or selfcheck):
            errors.append(f"{rule_id}: automated needs checks and no selfcheck")
        if status == "partial" and (not checks or not selfcheck):
            errors.append(f"{rule_id}: partial needs both checks and selfcheck")
        if status == "selfcheck" and (checks or not selfcheck):
            errors.append(f"{rule_id}: selfcheck needs a selfcheck and no checks")
        if status in ("not-applicable", "pending-kernel") and (not reason or checks or selfcheck):
            errors.append(f"{rule_id}: {status} needs a reason and no checks or selfcheck")
    return errors


def selfcheck_entries(entries: list[dict]) -> list[dict]:
    return [entry for entry in entries if entry.get("selfcheck")]


def template(entries: list[dict]) -> str:
    lines = [
        f"## {SECTION}",
        "",
        "逐条把「待填」改为「符合」或「不涉及」；不符合的先改代码。问题写在每行的注释里。",
        "",
    ]
    for entry in selfcheck_entries(entries):
        lines.append(f"- {display_id(entry['id'])} 待填 <!-- {entry['selfcheck']} -->")
    return "\n".join(lines) + "\n"


def is_interface(path: str) -> bool:
    return any(pattern.search(path) for pattern in INTERFACE_PATHS)


def section_lines(body: str) -> list[str] | None:
    lines = body.replace("\r\n", "\n").split("\n")
    for index, line in enumerate(lines):
        if HEADING.match(line):
            out = []
            for following in lines[index + 1:]:
                if ANY_HEADING.match(following):
                    break
                out.append(following)
            return out
    return None


def pr_errors(body: str, changed: list[str], entries: list[dict]) -> list[str]:
    touched = [path for path in changed if is_interface(path)]
    if not touched:
        return []
    shown = ", ".join(touched[:5]) + (f" and {len(touched) - 5} more" if len(touched) > 5 else "")
    lines = section_lines(body)
    if lines is None:
        return [f"interface files changed ({shown}) but the description has no section '## {SECTION}'; "
                f"paste the output of: python3 .github/scripts/ui_rules.py --selfcheck-template"]
    answers: dict[str, str] = {}
    errors: list[str] = []
    for line in lines:
        match = LINE.match(line)
        if match:
            answers[match.group(1)] = match.group(2)
            continue
        loose = LINE_ANY.match(line)
        if loose and loose.group(2):
            errors.append(f"{loose.group(1)}: '{loose.group(2)}' is not 符合 or 不涉及")
    wanted = [display_id(entry["id"]) for entry in selfcheck_entries(entries)]
    missing = [rule for rule in wanted if rule not in answers]
    failed = [rule for rule in wanted if answers.get(rule) == "不符合"]
    if missing:
        errors.append(f"no line for {len(missing)} rule(s): {', '.join(missing)}")
    if failed:
        errors.append(f"marked 不符合: {', '.join(failed)}")
    return errors


def load_entries() -> list[dict]:
    return json.loads(RULES_FILE.read_text(encoding="utf-8"))["rules"]


def check() -> int:
    errors = validate(vendored_ids(VENDORED.read_text(encoding="utf-8")), load_entries(),
                      lambda path: (ROOT / path).exists())
    if errors:
        for error in errors:
            print(f"::error file=docs/ui-rules.json::{error}")
        print(f"ui_rules: {len(errors)} problem(s)")
        return 1
    entries = load_entries()
    counts = {status: sum(1 for entry in entries if entry["status"] == status) for status in STATUSES}
    print(f"ui_rules: {len(entries)} rules registered ({', '.join(f'{k} {v}' for k, v in counts.items())})")
    return 0


def pr_body(body_file: Path, changed_file: Path) -> int:
    body = body_file.read_text(encoding="utf-8") if body_file.exists() else ""
    changed = [line.strip() for line in changed_file.read_text(encoding="utf-8").splitlines() if line.strip()]
    errors = pr_errors(body, changed, load_entries())
    for error in errors:
        print(f"::error::{SECTION}: {error}")
    if errors:
        return 1
    print(f"ui_rules: {SECTION} gate passed ({'interface files changed' if any(map(is_interface, changed)) else 'no interface files changed'})")
    return 0


def self_test() -> int:
    failures: list[str] = []

    def expect(label: str, got, want) -> None:
        if got != want:
            failures.append(f"{label}: got {got!r}, want {want!r}")

    def entry(rule_id: str, **fields) -> dict:
        base = {"id": rule_id, "source": "design", "platforms": ["all"]}
        base.update(fields)
        return base

    vendored = ["actions:A1", "density:N25"]
    good = [
        entry("actions:A1", status="selfcheck", selfcheck="每个页面至多一个 E1？（A1）"),
        entry("density:N25", status="partial", checks=["ui_lint:U4"], selfcheck="首屏是否不超过两屏？（N25）"),
        entry("color#2-one-accent", status="automated", checks=["ui_lint:U1"]),
        entry("layout#z-index", status="not-applicable", platforms=[], reason="网页规则"),
    ]
    present = lambda path: True  # noqa: E731
    expect("good registry", validate(vendored, good, present), [])
    expect("missing entry", len(validate(vendored, good[1:], present)), 1)
    expect("unknown vendored id", len(validate(vendored, good + [entry("actions:A99", status="selfcheck",
           selfcheck="x？（A99）")], present)), 1)
    expect("unknown check", len(validate(vendored, [dict(good[0]), dict(good[1], checks=["ui_lint:U99"])] + good[2:],
           present)), 1)
    expect("check file missing", len(validate(vendored, good, lambda path: path != CHECKS["ui_lint:U4"])), 2)
    expect("empty entry", len(validate(vendored, [entry("actions:A1", status="selfcheck"), good[1]], present)) >= 1, True)
    expect("reason only", validate(["a:B1"], [entry("a:B1", status="pending-kernel", reason="待内核字段")], present), [])
    expect("question must end with its id", len(validate(["a:B1"], [entry("a:B1", status="selfcheck",
           selfcheck="问题？（B2）")], present)), 1)
    expect("duplicate", len(validate(vendored, good + [good[0]], present)) >= 1, True)
    expect("real registry checks are real", all(isinstance(path, str) and path for path in CHECKS.values()), True)

    entries = good
    body_ok = "## 概述\n\nx\n\n## 界面自查\n\n- A1 符合\n- N25 不涉及：只改了文案\n\n## 测试\n"
    ui = ["apps/ios/Sources/NetworkCoreApp/SettingsView.swift"]
    expect("no interface files, no body", pr_errors("", ["docs/ui-ux.md", "crates/client-core/src/lib.rs"], entries), [])
    expect("interface files, no section", len(pr_errors("## 概述\n", ui, entries)), 1)
    expect("complete section", pr_errors(body_ok, ui, entries), [])
    expect("CRLF body", pr_errors(body_ok.replace("\n", "\r\n"), ui, entries), [])
    expect("section ends at the next heading", len(pr_errors("## 界面自查\n- A1 符合\n## 测试\n- N25 符合\n", ui,
           entries)), 1)
    expect("missing id", len(pr_errors("## 界面自查\n- A1 符合\n", ui, entries)), 1)
    expect("不符合 fails", len(pr_errors("## 界面自查\n- A1 不符合\n- N25 符合\n", ui, entries)), 1)
    expect("unknown conclusion", len(pr_errors("## 界面自查\n- A1 待填\n- N25 符合\n", ui, entries)) >= 1, True)
    expect("android main is interface", is_interface("apps/android-native/app/src/main/res/values/strings.xml"), True)
    expect("android test is not", is_interface("apps/android-native/app/src/test/java/X.kt"), False)
    expect("windows service is not", is_interface("apps/windows-service/src/main.rs"), False)
    expect("linux css is interface", is_interface("apps/linux-native/data/brand-light.css"), True)
    expect("template lists selfcheck ids only", [line.split()[1] for line in template(entries).splitlines()
           if line.startswith("- ")], ["A1", "N25"])
    template_body = template(entries)
    expect("template is not yet an answer", len(pr_errors(template_body, ui, entries)) >= 1, True)
    expect("filled template passes", pr_errors(template_body.replace("待填", "符合"), ui, entries), [])

    for failure in failures:
        print(f"self-test FAILED: {failure}")
    if failures:
        return 1
    print("ui_rules self-test passed")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--selfcheck-template", action="store_true")
    parser.add_argument("--pr-body", type=Path)
    parser.add_argument("--changed", type=Path, help="file with the changed paths, one per line")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if args.check:
        return check()
    if args.selfcheck_template:
        sys.stdout.write(template(load_entries()))
        return 0
    if args.pr_body:
        if not args.changed:
            parser.error("--pr-body needs --changed")
        return pr_body(args.pr_body, args.changed)
    parser.error("one of --check, --selfcheck-template, --pr-body or --self-test is required")
    return 2


if __name__ == "__main__":
    sys.exit(main())

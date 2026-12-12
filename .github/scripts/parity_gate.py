#!/usr/bin/env python3
"""Desktop feature-parity gate (docs/release-gate-parity.md).

docs/parity/features.json lists every user-visible feature of the last final release (1.0.4) per platform, with the UI
entry that must exist in the packaged app and the status the checkers last confirmed. This script holds the decisions;
the checkers that drive the real apps (apps/windows-native/tests ... ParityGateTests.cs on Windows,
.github/scripts/parity-gate-linux.py on Linux, the XCUITest ParityGateTests of apps/ios/UITests on iOS and macOS, the
instrumented ParityGateTest of apps/android-native on Android) only write a report of what they found. Every platform
has entries (the controls to find) and, where a platform cannot or does not offer a feature, documented exceptions.

    parity_gate.py static   --manifest M [--base BASE] [--catalogue C] [--root DIR]
    parity_gate.py plan     --manifest M --platform P --out PLAN      (what a runner of iOS, macOS or Android walks)
    parity_gate.py collect  --platform P --from attachments|logcat --input PATH --out REPORT
    parity_gate.py scan     --manifest M --platform P --report OUT [--enforce] PATH...
    parity_gate.py evaluate --manifest M --platform P --mode release|pr --report R [--scan S] [--baseline BASE]
                            [--version vX.Y.Z] [--summary FILE]
    parity_gate.py pretag   --manifest M --catalogue C --version vX.Y.Z --platforms windows,linux
    parity_gate.py base     --ref REF --out FILE
    parity_gate.py --self-test

Modes of `evaluate`:
  release  every required entry of the platform must pass, and the package must not contain a placeholder page.
  pr       an entry whose status in the base manifest (main) is `pass` must not stop passing; nothing else blocks.
           For iOS, macOS and Android an entry the manifest calls `pass` must also pass in this report.

There is no waiver: an entry leaves the gate only when the checker finds it working, or when its manifest entry is
changed in a reviewed pull request, which `static` refuses unless the change keeps the entry required.
"""

from __future__ import annotations

import argparse
import json
import os
import plistlib
import re
import subprocess
import sys
import tarfile
import zipfile

DESKTOP = ("windows", "linux")
OTHER = ("ios", "macos", "android")
PLATFORMS = DESKTOP + OTHER
# What an exception may be: a limit of the system, a decision about the product, a feature the platform never had.
EXCEPTION_CATEGORIES = {"platform-limit", "product-decision", "not-applicable"}
MODES = {"proxy", "debug"}
# The document every exception id must be written down in (the reason and the source are checked in the manifest).
EXCEPTIONS_DOC = "docs/platform-parity.md"
KINDS = {"button", "switch", "field", "choice", "list", "text", "link", "shortcut", "protocol", "view"}
STATUSES = {"pass", "fail", "unverified"}
VERIFY = {"runtime", "static"}
PAGES = {"overview", "proxies", "rules", "extensions", "activity", "requests", "settings", "first-run", "system", "mesh"}
# Where the placeholder wording may live in source; the catalogue is embedded in every build.
SOURCE_DIRS = ("apps/windows-native/src", "apps/linux-native/src")
SOURCE_FILES = ("crates/client-strings/catalogue.json",)
SOURCE_SUFFIXES = (".cs", ".xaml", ".rs", ".json")
MAX_SCAN_BYTES = 1 << 30


def fail(message: str) -> None:
    sys.exit(f"parity_gate: {message}")


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def version_tuple(text: str) -> tuple[int, int, int]:
    match = re.match(r"^v?(\d+)\.(\d+)\.(\d+)", text)
    if not match:
        fail(f"{text!r} is not a version")
    return tuple(int(part) for part in match.groups())  # type: ignore[return-value]


def entries_of(manifest: dict, platform: str):
    """Yields (feature, platform object, entry) of every entry the platform's gate looks at."""
    for feature in manifest["features"]:
        block = feature.get(platform) or {}
        if not block.get("applicable", True) or "entries" not in block:
            continue
        for entry in block["entries"]:
            yield feature, block, entry


def required(entry: dict) -> bool:
    return entry.get("required", True)


# ---------------------------------------------------------------- manifest rules


def validate(manifest: dict) -> list[str]:
    errors: list[str] = []
    if manifest.get("schema") != 1:
        errors.append("schema must be 1")
    placeholders = manifest.get("placeholders", {})
    if not placeholders.get("ids") or not placeholders.get("texts"):
        errors.append("placeholders needs ids and texts")
    seen: set[str] = set()
    for feature in manifest.get("features", []):
        fid = feature.get("id", "?")
        if fid in seen:
            errors.append(f"{fid}: duplicate feature id")
        seen.add(fid)
        if not feature.get("title"):
            errors.append(f"{fid}: no title")
        for platform in PLATFORMS:
            block = feature.get(platform)
            if not isinstance(block, dict):
                errors.append(f"{fid}: no {platform} block")
                continue
            if not re.fullmatch(r"\d+\.\d+\.\d+", block.get("since", "")):
                errors.append(f"{fid}/{platform}: since must be a final version like 1.0.4")
            if block.get("applicable", True) is False:
                if not block.get("reason"):
                    errors.append(f"{fid}/{platform}: not applicable without a reason")
                continue
            keys: set[str] = set()
            excepted: set[str] = set()
            exceptions = block.get("exceptions", [])
            if platform in DESKTOP and any(not user_decided(exception) for exception in exceptions):
                errors.append(
                    f"{fid}/{platform}: a desktop exception must be a product decision the user made (user_decision); "
                    "otherwise desktop uses applicable:false"
                )
            for exception in exceptions:
                where = f"{fid}/{platform}/exception {exception.get('id')!r}"
                if not exception.get("id"):
                    errors.append(f"{where}: no id")
                if exception.get("category") not in EXCEPTION_CATEGORIES:
                    errors.append(f"{where}: category {exception.get('category')!r}")
                if not exception.get("reason") or not exception.get("source"):
                    errors.append(f"{where}: an exception needs a reason and a source (a document)")
                if "user_decision" in exception and not user_decided(exception):
                    errors.append(f"{where}: user_decision is only for product-decision exceptions, with when and where")
                if exception.get("scope"):
                    excepted.add(exception["scope"])
            if not block.get("entries") and not exceptions:
                errors.append(f"{fid}/{platform}: no entries and no exception")
            for entry in block.get("entries", []):
                key = entry.get("locator")
                where = f"{fid}/{platform}/{key}"
                if not key or key in keys:
                    errors.append(f"{where}: locator missing or repeated")
                keys.add(key)
                if key in excepted:
                    errors.append(f"{where}: both an entry and an exception")
                if entry.get("kind") not in KINDS:
                    errors.append(f"{where}: kind {entry.get('kind')!r}")
                if entry.get("status") not in STATUSES:
                    errors.append(f"{where}: status {entry.get('status')!r}")
                if entry.get("page") not in PAGES:
                    errors.append(f"{where}: page {entry.get('page')!r}")
                if entry.get("verify", "runtime") not in VERIFY:
                    errors.append(f"{where}: verify {entry.get('verify')!r}")
                if "search" in entry:
                    if entry["search"] != "system":
                        errors.append(f"{where}: search may only be \"system\", not {entry['search']!r}")
                    if platform not in ("ios", "macos"):
                        errors.append(f"{where}: search is only for the system search field of ios and macos entries")
                if platform in OTHER and entry.get("mode", "proxy") not in MODES:
                    errors.append(f"{where}: mode {entry.get('mode')!r}")
                if entry.get("kind") == "switch" and entry.get("verify", "runtime") == "runtime" and "ack" not in entry:
                    errors.append(f"{where}: a switch must say how the core's receipt is checked (ack)")
    ids: set[str] = set()
    for item in manifest.get("platform_exceptions", []):
        where = f"platform_exceptions/{item.get('id')!r}"
        if not item.get("id") or item["id"] in ids:
            errors.append(f"{where}: id missing or repeated")
        ids.add(item.get("id"))
        if not item.get("platforms") or any(p not in OTHER for p in item["platforms"]):
            errors.append(f"{where}: platforms must be a non-empty list of ios, macos, android")
        if item.get("category") not in EXCEPTION_CATEGORIES | {"pending-user"}:
            errors.append(f"{where}: category {item.get('category')!r}")
        if not item.get("title") or not item.get("reason") or not item.get("source"):
            errors.append(f"{where}: title, reason and source are required")
        if (item.get("category") == "pending-user") != (item.get("decision") == "pending-user"):
            errors.append(f"{where}: category and decision must both be pending-user, or neither")
    return errors


def user_decided(exception: dict) -> bool:
    """An exception the user decided on: a product decision that says when and where the user made it (a decision card
    or message). Only such an exception may take the place of entries a platform already has, and only of entries that
    never passed: a feature that works is not dropped by a decision written here."""
    decision = exception.get("user_decision")
    return (
        exception.get("category") == "product-decision"
        and isinstance(decision, dict)
        and bool(decision.get("date"))
        and bool(decision.get("record"))
    )


def _exception_key(exception: dict) -> tuple[str, str]:
    return exception.get("id", ""), exception.get("scope", "")


def guard(manifest: dict, base: dict) -> list[str]:
    """What a change of the manifest may not do, compared with main's."""
    errors: list[str] = []
    new = {f["id"]: f for f in manifest["features"]}
    for old in base["features"]:
        fid = old["id"]
        if fid not in new:
            errors.append(f"{fid}: a feature of the manifest was removed")
            continue
        for platform in PLATFORMS:
            before, after = old.get(platform) or {}, new[fid].get(platform) or {}
            old_keys = set(map(_exception_key, before.get("exceptions", [])))
            added = [e for e in after.get("exceptions", []) if _exception_key(e) not in old_keys]
            # Once a platform has entries to find, a feature leaves the gate by passing, not by a new exception, unless
            # the user decided the platform does not offer it (user_decided): then it may replace entries that never
            # passed, and nothing else.
            decided = bool(added) and all(user_decided(e) for e in added)
            if before.get("entries") and added and not decided:
                errors.append(f"{fid}/{platform}: an exception was added to a platform that already has entries")
            if before.get("applicable", True) and not after.get("applicable", True):
                errors.append(f"{fid}/{platform}: a platform was made not applicable")
            # A platform that was `not-checked-yet` has no `since` to raise: its first entries are not a relaxation.
            if "since" in before and version_tuple(after.get("since", "9.9.9")) > version_tuple(before["since"]):
                errors.append(f"{fid}/{platform}: since was raised")
            now = {e["locator"]: e for e in after.get("entries", [])}
            for entry in before.get("entries", []):
                key = entry["locator"]
                if key not in now:
                    if decided and entry["status"] != "pass":
                        # Replaced by the exception the user decided on; a passing entry is never replaced (below).
                        continue
                    # A renamed locator is a reviewed change of the contract, but a removed entry is not.
                    errors.append(
                        f"{fid}/{platform}/{key}: entry removed (rename it, never drop it)"
                        + ("; a passing entry is not replaced by a decision" if decided else "")
                    )
                    continue
                if required(entry) and not required(now[key]):
                    errors.append(f"{fid}/{platform}/{key}: no longer required")
                if entry["status"] == "pass" and now[key]["status"] != "pass":
                    errors.append(f"{fid}/{platform}/{key}: status lowered from pass; fix the regression instead")
                if entry.get("verify", "runtime") == "runtime" and now[key].get("verify", "runtime") == "static":
                    errors.append(f"{fid}/{platform}/{key}: verification weakened from runtime to static")
    now_exceptions = {item["id"] for item in manifest.get("platform_exceptions", [])}
    for item in base.get("platform_exceptions", []):
        # A pending decision leaves the list when it is made (the same change turns it into entries or an exception);
        # a recorded exception does not just disappear.
        if item["id"] not in now_exceptions and item.get("decision") != "pending-user":
            errors.append(f"platform_exceptions/{item['id']}: removed (a recorded exception is not dropped)")
    for marker in ("ids", "texts", "automation_ids"):
        lost = set(base.get("placeholders", {}).get(marker, [])) - set(manifest["placeholders"].get(marker, []))
        if lost:
            errors.append(f"placeholders.{marker}: {sorted(lost)} removed")
    grown = {(s["file"], s["id"]) for s in manifest.get("known_placeholder_sites", [])} - {
        (s["file"], s["id"]) for s in base.get("known_placeholder_sites", [])
    }
    if grown:
        errors.append(f"known_placeholder_sites grew: {sorted(grown)}")
    return errors


def source_sites(manifest: dict, root: str) -> set[tuple[str, str]]:
    """(file, marker) of every use of a placeholder id in the platform apps' source and the wording catalogue."""
    markers = list(manifest["placeholders"]["ids"]) + list(manifest["placeholders"].get("automation_ids", []))
    found: set[tuple[str, str]] = set()
    files = list(SOURCE_FILES)
    for folder in SOURCE_DIRS:
        for base, _, names in os.walk(os.path.join(root, folder)):
            for name in names:
                if name.endswith(SOURCE_SUFFIXES):
                    files.append(os.path.relpath(os.path.join(base, name), root).replace(os.sep, "/"))
    for relative in files:
        path = os.path.join(root, relative)
        if not os.path.isfile(path):
            continue
        with open(path, encoding="utf-8", errors="replace") as file:
            text = file.read()
        for marker in markers:
            if marker in text:
                found.add((relative, marker))
    return found


def check_mac_custom_path_sorts(source: str) -> list[str]:
    """Cell identifiers survive a change to a non-sortable column, so also check the native sort declarations."""
    table = re.search(
        r"^(?P<indent>[ \t]*)(?:private[ \t]+)?struct\s+MacMeshCustomPaths\s*:\s*View\s*\{(?P<body>.*?)^(?P=indent)\}",
        source, re.MULTILINE | re.DOTALL,
    )
    if table is None:
        return ["M1/macos: missing custom path table"]
    source = table["body"]
    errors = []
    binds_order = re.search(r"\bsortOrder\s*:\s*\$sortOrder\b", source)
    applies_order = re.search(r"\.sorted\(\s*using\s*:\s*sortOrder\s*\)", source)
    if not binds_order or not applies_order:
        errors.append("M1/macos: custom path table does not bind and apply its sort order")
    keys = re.findall(r"\bTableColumn\s*\([^)]*?\bvalue\s*:\s*\\MacMeshPathLine\.(\w+)\s*\)", source)
    for key in ("target", "route", "status"):
        if key not in keys:
            errors.append(f"M1/macos: custom path column {key!r} is not sortable")
    return errors


def check_static(manifest: dict, base: dict | None, catalogue: dict | None, root: str) -> list[str]:
    errors = validate(manifest)
    if errors:
        return errors
    if base is not None:
        errors += guard(manifest, base)
    if any(feature["id"] == "M1" for feature in manifest["features"]):
        path = os.path.join(root, "apps/ios/Sources/NetworkCoreMac/MacMeshTables.swift")
        if not os.path.isfile(path):
            errors.append("M1/macos: missing custom path table source")
        else:
            with open(path, encoding="utf-8") as file:
                errors += check_mac_custom_path_sorts(file.read())
    known = {(s["file"], s["id"]) for s in manifest.get("known_placeholder_sites", [])}
    for site in sorted(source_sites(manifest, root) - known):
        errors.append(f"new placeholder use {site[1]!r} in {site[0]} (a placeholder page never reaches a release)")
    # Every exception names a document that exists, and the exception's id is written down in EXCEPTIONS_DOC.
    doc_path = os.path.join(root, EXCEPTIONS_DOC)
    doc_text = open(doc_path, encoding="utf-8").read() if os.path.isfile(doc_path) else ""
    cited: list[tuple[str, str, str]] = []
    for feature in manifest["features"]:
        for platform in OTHER:
            for exception in feature[platform].get("exceptions", []):
                cited.append((f"{feature['id']}/{platform}", exception["id"], exception["source"]))
    for item in manifest.get("platform_exceptions", []):
        cited.append(("platform_exceptions", item["id"], item["source"]))
    for where, ident, source in cited:
        document = source.split("#", 1)[0]
        if not os.path.isfile(os.path.join(root, document)):
            errors.append(f"{where}/{ident}: the source {source!r} is not a file of the repository")
        if ident not in doc_text:
            errors.append(f"{where}/{ident}: the exception is not written down in {EXCEPTIONS_DOC}")
    if catalogue is not None:
        for feature, block, entry in entries_of(manifest, "linux"):
            if entry["status"] == "pass" and entry.get("verify", "runtime") == "runtime":
                for name in [entry["locator"]] + entry.get("alt", []):
                    if entry["kind"] not in ("shortcut", "protocol") and name not in catalogue:
                        errors.append(f"{feature['id']}/linux/{name}: status pass but not in the wording catalogue")
    return errors


# ---------------------------------------------------------------- scanning the packaged files


def markers_bytes(manifest: dict, catalogue: dict | None) -> dict[str, list[bytes]]:
    """Every spelling of a placeholder as bytes: the id and its sentences, as UTF-8 and as UTF-16 (a .NET string)."""
    placeholders = manifest["placeholders"]
    words = list(placeholders["ids"]) + list(placeholders.get("automation_ids", [])) + list(placeholders["texts"])
    if catalogue:
        for wording in placeholders["ids"]:
            words += list(catalogue.get(wording, {}).values())
    spelled: dict[str, list[bytes]] = {}
    for word in words:
        spelled[word] = [word.encode("utf-8"), word.encode("utf-16-le")]
    return spelled


def _walk(path: str):
    """Yields (name, bytes) of a file, or of every file in a directory, zip or tar archive."""
    if os.path.isdir(path):
        for base, _, names in os.walk(path):
            for name in names:
                full = os.path.join(base, name)
                if os.path.islink(full) or not os.path.isfile(full):
                    continue
                size = os.path.getsize(full)
                if size > MAX_SCAN_BYTES:
                    fail(f"{full} is {size} bytes, more than the scan reads")
                with open(full, "rb") as file:
                    yield os.path.relpath(full, path), file.read()
    elif zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as archive:
            for info in archive.infolist():
                if not info.is_dir():
                    yield info.filename, archive.read(info)
    elif tarfile.is_tarfile(path):
        with tarfile.open(path) as archive:
            for member in archive:
                if member.isfile():
                    handle = archive.extractfile(member)
                    if handle is not None:
                        yield member.name, handle.read()
    else:
        with open(path, "rb") as file:
            yield os.path.basename(path), file.read()


def scan(manifest: dict, platform: str, paths: list[str], catalogue_path: str | None = None) -> dict:
    catalogue = load(catalogue_path) if catalogue_path else None
    spelled = markers_bytes(manifest, catalogue)
    # Entries that only a build can show (a notice shown for some data, a first-run dialog): the locator must be in
    # the package, as the automation id literal (XAML, code) or as the accessible name's wording id.
    wanted = {
        (feature["id"], entry["locator"]): [entry["locator"].encode("utf-8"), entry["locator"].encode("utf-16-le")]
        for feature, _, entry in entries_of(manifest, platform)
        if entry.get("verify", "runtime") == "static"
    }
    wanted_found: dict[tuple[str, str], bool] = {key: False for key in wanted}
    hits: list[dict] = []
    protocols: dict[str, bool] = {}
    schemes: set[str] = set()  # URL schemes an Apple bundle's Info.plist registers (CFBundleURLTypes)
    markers = {
        entry["locator"]: entry["scheme_marker"].encode()
        for _, _, entry in entries_of(manifest, platform)
        if entry["kind"] == "protocol" and entry.get("scheme_marker")
    }
    for path in paths:
        if not os.path.exists(path):
            print(f"::warning::{path} does not exist; nothing to scan there")
            continue
        for name, data in _walk(path):
            for word, variants in spelled.items():
                if any(variant in data for variant in variants):
                    hits.append({"file": f"{path}:{name}", "marker": word})
            for key, variants in wanted.items():
                if not wanted_found[key] and any(variant in data for variant in variants):
                    wanted_found[key] = True
            for locator, marker in markers.items():
                if marker in data:
                    protocols[locator] = True
            if platform in ("ios", "macos") and name.endswith("Info.plist"):
                try:
                    for kind in plistlib.loads(data).get("CFBundleURLTypes", []):
                        schemes.update(kind.get("CFBundleURLSchemes", []))
                except (plistlib.InvalidFileException, ValueError, AttributeError):
                    pass
    results = [
        {"feature": f, "locator": loc, "result": "pass" if found else "fail",
         "problems": [] if found else ["literal not in the package"]}
        for (f, loc), found in wanted_found.items()
    ]
    for feature, _, entry in entries_of(manifest, platform):
        if platform in ("ios", "macos") and entry["kind"] == "protocol":
            ok = entry.get("scheme_marker", entry["locator"]) in schemes
            results.append({"feature": feature["id"], "locator": entry["locator"], "result": "pass" if ok else "fail",
                            "problems": [] if ok else [f"the scheme {entry.get('scheme_marker')!r} is not in the Info.plist"]})
        if platform == "linux" and entry["locator"] in markers:
            ok = protocols.get(entry["locator"], False)
            results.append({"feature": feature["id"], "locator": entry["locator"], "result": "pass" if ok else "fail",
                            "problems": [] if ok else [f"{entry['scheme_marker']} not in the package"]})
    return {"platform": platform, "placeholder_hits": hits, "results": results}


# ---------------------------------------------------------------- the decision


def merge(report: dict, scanned: dict | None) -> tuple[dict[tuple[str, str], dict], list[dict], str | None]:
    results: dict[tuple[str, str], dict] = {}
    hits = list(report.get("placeholder_hits", []))
    for item in report.get("results", []):
        results[(item["feature"], item["locator"])] = item
    if scanned:
        hits += scanned.get("placeholder_hits", [])
        for item in scanned.get("results", []):
            # What only the scan can see (static entries, a protocol handler) decides those entries alone.
            results.setdefault((item["feature"], item["locator"]), item)
    return results, hits, report.get("harness_error")


def evaluate(manifest: dict, platform: str, mode: str, report: dict, scanned: dict | None,
             baseline: dict | None, version: str | None) -> tuple[bool, str]:
    results, hits, harness = merge(report, scanned)
    release = version_tuple(version) if version else (999, 0, 0)
    rows = []  # (feature, entry, result, problems, baseline status, required now)
    for feature, block, entry in entries_of(manifest, platform):
        item = results.get((feature["id"], entry["locator"]))
        verdict = item["result"] if item else "fail"
        problems = list(item.get("problems", [])) if item else ["not checked"]
        if harness:
            verdict, problems = "fail", [f"checker did not run: {harness}"]
        rows.append((feature, block, entry, verdict, problems))

    base_status: dict[tuple[str, str], str] = {}
    if baseline is not None:
        for feature, _, entry in entries_of(baseline, platform):
            base_status[(feature["id"], entry["locator"])] = entry["status"]

    blocking: list[str] = []
    notes: list[str] = []
    for feature, block, entry, verdict, problems in rows:
        label = f"{feature['id']} {feature['title']} / {entry['locator']}"
        is_required = required(entry) and version_tuple(block["since"]) <= release
        if mode == "release":
            if is_required and verdict != "pass":
                blocking.append(f"{label}: {'; '.join(problems) or 'missing'}")
        else:
            was = base_status.get((feature["id"], entry["locator"]), entry["status"])
            if was == "pass" and verdict != "pass":
                blocking.append(f"{label}: passed on main, now {'; '.join(problems) or 'missing'}")
            elif platform in OTHER and entry["status"] == "pass" and verdict != "pass":
                # iOS, macOS and Android: `pass` is only ever written from a report, never ahead of one.
                blocking.append(f"{label}: the manifest says pass but the report says {'; '.join(problems) or 'missing'}")
            if verdict == "pass" and entry["status"] != "pass":
                notes.append(f"{label}: passes now, set its status to pass in docs/parity/features.json")
    if mode == "release":
        for hit in hits:
            blocking.append(f"placeholder {hit['marker']!r} in the package ({hit['file']})")

    total = len(rows)
    passing = sum(1 for row in rows if row[3] == "pass")
    lines = [f"### 功能对等闸门：{platform}（{mode}）", "",
             f"通过 {passing} / {total} 个入口；阻断 {len(blocking)} 项；占位内容 {len(hits)} 处。", ""]
    by_area: dict[str, list[int]] = {}
    for feature, _, entry, verdict, _ in rows:
        counts = by_area.setdefault(entry["page"], [0, 0])
        counts[1] += 1
        counts[0] += verdict == "pass"
    lines += ["| 页面 | 通过 | 总数 |", "| --- | --- | --- |"]
    lines += [f"| {area} | {c[0]} | {c[1]} |" for area, c in sorted(by_area.items())]
    unverifiable = [
        f"{feature['id']} / {entry['locator']}"
        for feature, _, entry, _, _ in rows
        if feature.get("core_commands") and entry.get("ack", {}).get("type", "none") == "none"
        and entry["kind"] in ("button", "switch", "choice", "field")
    ]
    if blocking:
        lines += ["", f"#### {'未满足' if mode == 'release' else '回退'}", ""]
        lines += [f"- {text}" for text in blocking[:300]]
        if len(blocking) > 300:
            lines.append(f"- ……另有 {len(blocking) - 300} 项，见 JSON 报告")
    if notes:
        lines += ["", "#### 可以更新状态", ""] + [f"- {text}" for text in notes[:100]]
    excepted = [
        f"{feature['id']} / {exception['id']}"
        for feature in manifest["features"]
        for exception in (feature.get(platform) or {}).get("exceptions", [])
    ]
    pending = pending_decisions(manifest, platform)
    if excepted:
        lines += ["", f"已记录的例外（不在闸门内，原因见 {EXCEPTIONS_DOC}）：{len(excepted)} 项。"]
    if pending:
        lines += ["", "#### 待用户决定（不阻断）", ""] + [f"- {text}" for text in pending]
    lines += ["", f"核心收到命令的自动断言：{sum(1 for r in rows if r[2].get('ack', {}).get('type', 'none') != 'none')} 个入口；"
              f"只检查入口、未断言核心收到命令的操作入口：{len(unverifiable)} 个。"]
    return not blocking, "\n".join(lines) + "\n"


def pending_decisions(manifest: dict, platform: str) -> list[str]:
    """Product questions the user has not answered yet (platform_exceptions with decision pending-user); they are listed,
    never counted as a pass or a failure of the gate."""
    return [
        f"{item['id']} {item['title']}：{item['reason']}"
        for item in manifest.get("platform_exceptions", [])
        if item.get("decision") == "pending-user" and platform in item["platforms"]
    ]


def plan(manifest: dict, platform: str) -> dict:
    """What the runner of iOS, macOS or Android walks: the entries a runner can drive (static entries and URL schemes
    are decided by `scan`), in the order of the manifest, without the manifest's bookkeeping."""
    keep = ("locator", "kind", "page", "route", "mode", "open", "needs", "enabled", "ack", "accelerator", "search")
    entries = []
    for feature, _, entry in entries_of(manifest, platform):
        # A URL scheme is read from the Info.plist by `scan` on Apple; on Android the runner asks the package manager.
        if entry.get("verify", "runtime") != "runtime" or (entry["kind"] == "protocol" and platform != "android"):
            continue
        entries.append({"feature": feature["id"], **{key: entry[key] for key in keep if key in entry}})
    return {"platform": platform, "entries": entries}


def collect(platform: str, source: str, path: str) -> dict:
    """The report a runner of iOS, macOS or Android printed or attached, back as the JSON `evaluate` reads. A runner
    that left no report is reported as a harness error, so the gate fails instead of reading nothing as all clear.

    attachments  the directory `xcrun xcresulttool export attachments` wrote: manifest.json names each attachment, and
                 the one called parity-report.json is the report.
    logcat       the output of `adb logcat -d -s AnixOpsParity:I`: lines `PARITY-REPORT <i>/<n> <base64>`."""
    def missing(why: str) -> dict:
        return {"platform": platform, "results": [], "placeholder_hits": [], "harness_error": why}

    try:
        if source == "attachments":
            with open(os.path.join(path, "manifest.json"), encoding="utf-8") as file:
                manifest = json.load(file)
            for test in manifest:
                for attachment in test.get("attachments", []):
                    name = attachment.get("suggestedHumanReadableName", "")
                    if name.startswith("parity-report"):
                        with open(os.path.join(path, attachment["exportedFileName"]), encoding="utf-8") as file:
                            return json.load(file)
            return missing("the test attached no parity-report.json")
        chunks: dict[int, str] = {}
        total = 0
        with open(path, encoding="utf-8", errors="replace") as file:
            for line in file:
                found = re.search(r"PARITY-REPORT (\d+)/(\d+) (\S+)", line)
                if found:
                    chunks[int(found.group(1))] = found.group(3)
                    total = int(found.group(2))
        if not total or sorted(chunks) != list(range(1, total + 1)):
            return missing(f"the runner printed {len(chunks)} of {total or '?'} report chunks to logcat")
        import base64

        return json.loads(base64.b64decode("".join(chunks[i] for i in range(1, total + 1))).decode("utf-8"))
    except (OSError, ValueError, KeyError) as problem:
        return missing(f"the report could not be read: {problem}")


def pretag(manifest: dict, catalogue: dict, version: str, platforms: list[str]) -> list[str]:
    errors = validate(manifest)
    release = version_tuple(version)
    for platform in platforms:
        if platform not in PLATFORMS:
            errors.append(f"unknown platform {platform}")
            continue
        missing = [
            f"{feature['id']} {feature['title']} / {entry['locator']} ({entry['status']})"
            for feature, block, entry in entries_of(manifest, platform)
            if required(entry) and version_tuple(block["since"]) <= release and entry["status"] != "pass"
        ]
        if missing:
            errors.append(f"{platform}: {len(missing)} required entries are not passing in the manifest, for example "
                          + "; ".join(missing[:5]))
    if platforms:
        for wording in manifest["placeholders"]["ids"]:
            if wording in catalogue:
                errors.append(f"the wording catalogue still has the placeholder {wording!r}")
    return errors


# ---------------------------------------------------------------- self test


def _fixture() -> dict:
    def entry(locator, status="pass", **more):
        return {"locator": locator, "kind": "button", "page": "overview", "status": status, **more}

    def feature(fid, entries, **more):
        block = {"since": "1.0.4", "entries": entries}
        return {"id": fid, "title": fid, "windows": block, "linux": {"since": "1.0.4", "entries": [dict(e) for e in entries]},
                **{p: {"since": "1.0.4", "entries": [dict(e) for e in entries]} for p in OTHER}, **more}

    return {
        "schema": 1,
        "placeholders": {"ids": ["page.unfinished"], "texts": ["not finished"], "automation_ids": ["Page.Unfinished"]},
        "known_placeholder_sites": [],
        "features": [feature("A", [entry("A.One")]), feature("B", [entry("B.One", "fail")])],
    }


def self_test() -> None:
    import tempfile

    manifest = _fixture()
    assert not validate(manifest), validate(manifest)
    bad = json.loads(json.dumps(manifest))
    bad["features"][0]["windows"]["entries"][0]["kind"] = "nope"
    assert validate(bad)
    searched = json.loads(json.dumps(manifest))
    for platform in ("ios", "macos"):
        searched["features"][0][platform]["entries"][0]["search"] = "system"
    assert not validate(searched), validate(searched)
    searched["features"][0]["ios"]["entries"][0]["search"] = "field"
    assert validate(searched)
    searched["features"][0]["ios"]["entries"][0]["search"] = "system"
    searched["features"][0]["android"]["entries"][0]["search"] = "system"
    assert validate(searched)

    mac_table = r"""
private struct MacMeshCustomPaths : View
{
    let shown = all.sorted(using: sortOrder)
    Table(of: MacMeshPathLine.self, sortOrder: $sortOrder) {
        TableColumn("Target", value: \MacMeshPathLine.target)
        TableColumn("Path",
                    value: \MacMeshPathLine.route)
        TableColumn("Status", value: \MacMeshPathLine.status)
    }
}
"""
    assert not check_mac_custom_path_sorts(mac_table), check_mac_custom_path_sorts(mac_table)
    assert check_mac_custom_path_sorts(mac_table.replace(r", value: \MacMeshPathLine.status", "")) == [
        "M1/macos: custom path column 'status' is not sortable"
    ]
    assert check_mac_custom_path_sorts(mac_table.replace(", sortOrder: $sortOrder", "")) == [
        "M1/macos: custom path table does not bind and apply its sort order"
    ]

    ok = {"results": [{"feature": "A", "locator": "A.One", "result": "pass"}]}
    passed, _ = evaluate(manifest, "windows", "pr", ok, None, manifest, None)
    assert passed
    # A regression against main blocks; a missing entry that main already lacked does not.
    gone = {"results": [{"feature": "A", "locator": "A.One", "result": "fail", "problems": ["not found"]}]}
    passed, text = evaluate(manifest, "windows", "pr", gone, None, manifest, None)
    assert not passed and "passed on main" in text
    # Release blocks on anything missing, and on a placeholder in the package.
    passed, text = evaluate(manifest, "windows", "release", ok, None, None, "v1.2.0-rc.1")
    assert not passed and "B.One" in text
    both = {"results": ok["results"] + [{"feature": "B", "locator": "B.One", "result": "pass"}]}
    assert evaluate(manifest, "windows", "release", both, None, None, "v1.2.0")[0]
    hit = {"placeholder_hits": [{"file": "x", "marker": "page.unfinished"}]}
    assert not evaluate(manifest, "windows", "release", {**both, **hit}, None, None, "v1.2.0")[0]
    assert not evaluate(manifest, "windows", "release", {**both, "harness_error": "no window"}, None, None, "v1.2.0")[0]
    # iOS, macOS and Android are walked like the desktops; an exception is not an entry, and needs a document.
    mobile = json.loads(json.dumps(manifest))
    mobile["features"][1]["ios"] = {"since": "1.0.4", "entries": [], "exceptions": [
        {"id": "X-one", "category": "platform-limit", "reason": "r", "source": "docs/platform-parity.md#x"}]}
    assert not validate(mobile), validate(mobile)
    assert evaluate(mobile, "ios", "release", {"results": [{"feature": "A", "locator": "A.One", "result": "pass"}]},
                    None, None, "v1.2.0")[0]
    assert not evaluate(mobile, "android", "release", {"results": [{"feature": "A", "locator": "A.One", "result": "pass"}]},
                        None, None, "v1.2.0")[0]
    no_reason = json.loads(json.dumps(mobile))
    del no_reason["features"][1]["ios"]["exceptions"][0]["reason"]
    assert validate(no_reason)
    empty = json.loads(json.dumps(mobile))
    empty["features"][1]["ios"] = {"since": "1.0.4", "entries": []}
    assert validate(empty)
    # An exception cannot replace entries once the platform has them.
    swapped = json.loads(json.dumps(manifest))
    swapped["features"][1]["ios"] = mobile["features"][1]["ios"]
    assert guard(swapped, manifest)
    # A desktop exception needs the user's decision; with it, it may replace entries that never passed, not passing ones.
    decided_by_user = {"id": "X-one", "category": "product-decision", "reason": "r", "source": "docs/platform-parity.md#x",
                       "user_decision": {"date": "2026-12-08", "record": "decision card"}}
    desktop = json.loads(json.dumps(manifest))
    desktop["features"][1]["windows"] = {"since": "1.0.4", "entries": [], "exceptions": [decided_by_user]}
    assert not validate(desktop), validate(desktop)
    assert not guard(desktop, manifest), guard(desktop, manifest)
    undecided = json.loads(json.dumps(desktop))
    del undecided["features"][1]["windows"]["exceptions"][0]["user_decision"]
    assert validate(undecided)
    assert guard(undecided, manifest)
    limit = json.loads(json.dumps(desktop))
    limit["features"][1]["windows"]["exceptions"][0]["category"] = "platform-limit"
    assert validate(limit)
    passing = json.loads(json.dumps(manifest))
    passing["features"][0]["windows"] = {"since": "1.0.4", "entries": [], "exceptions": [decided_by_user]}
    assert guard(passing, manifest)
    pending = json.loads(json.dumps(manifest))
    pending["platform_exceptions"] = [{"id": "D-x", "platforms": ["macos"], "category": "pending-user",
                                       "decision": "pending-user", "title": "t", "reason": "r", "source": "docs/x.md"}]
    assert not validate(pending), validate(pending)
    assert pending_decisions(pending, "macos") and not pending_decisions(pending, "ios")
    assert not guard(manifest, pending)
    with tempfile.TemporaryDirectory() as folder:
        import base64

        body = base64.b64encode(json.dumps({"platform": "android", "results": []}).encode()).decode()
        log = os.path.join(folder, "logcat.txt")
        with open(log, "w", encoding="utf-8") as file:
            file.write(f"I AnixOpsParity: PARITY-REPORT 2/2 {body[10:]}\nI AnixOpsParity: PARITY-REPORT 1/2 {body[:10]}\n")
        assert collect("android", "logcat", log) == {"platform": "android", "results": []}
        with open(log, "w", encoding="utf-8") as file:
            file.write(f"I AnixOpsParity: PARITY-REPORT 2/2 {body}\n")
        assert collect("android", "logcat", log)["harness_error"]
        assert collect("ios", "attachments", folder)["harness_error"]
    assert [e["locator"] for e in plan(manifest, "android")["entries"]] == ["A.One", "B.One"]
    # An entry required only since a later release does not block an earlier one.
    later = json.loads(json.dumps(manifest))
    later["features"][1]["windows"]["since"] = "1.3.0"
    assert evaluate(later, "windows", "release", ok, None, None, "v1.2.0")[0]

    # The guard.
    shrunk = json.loads(json.dumps(manifest))
    del shrunk["features"][1]
    assert guard(shrunk, manifest)
    lowered = json.loads(json.dumps(manifest))
    lowered["features"][0]["windows"]["entries"][0]["status"] = "fail"
    assert guard(lowered, manifest)
    relaxed = json.loads(json.dumps(manifest))
    relaxed["features"][1]["linux"]["entries"][0]["required"] = False
    assert guard(relaxed, manifest)
    assert not guard(manifest, manifest)

    # The scan finds the id, its sentence, and the UTF-16 spelling of a .NET string.
    with tempfile.TemporaryDirectory() as folder:
        with open(os.path.join(folder, "a.dll"), "wb") as file:
            file.write(b"xx" + "Page.Unfinished".encode("utf-16-le") + b"yy")
        with open(os.path.join(folder, "b.bin"), "wb") as file:
            file.write(b"clean")
        found = scan(manifest, "windows", [folder])
        assert [h["marker"] for h in found["placeholder_hits"]] == ["Page.Unfinished"], found
        with open(os.path.join(folder, "c.json"), "wb") as file:
            file.write('{"x": "this is not finished at all"}'.encode())
        assert len(scan(manifest, "windows", [folder])["placeholder_hits"]) == 2

    assert pretag(manifest, {}, "v1.2.0", ["windows"])
    assert pretag(manifest, {}, "v1.2.0", ["android"])
    assert not pretag(mobile, {}, "v1.2.0", ["ios"])
    assert not pretag({**manifest, "features": manifest["features"][:1]}, {}, "v1.2.0", ["windows", "linux"])
    assert pretag({**manifest, "features": manifest["features"][:1]}, {"page.unfinished": {}}, "v1.2.0", ["linux"])
    assert not pretag({**manifest, "features": manifest["features"][:1]}, {"page.unfinished": {}}, "v1.2.0", [])
    print("parity_gate: self-test ok")


# ---------------------------------------------------------------- command line


def base_manifest(ref: str, out: str) -> None:
    """Writes the manifest as it is at REF (main, for a pull request), byte for byte; nothing if REF has none yet."""
    result = subprocess.run(["git", "show", f"{ref}:docs/parity/features.json"], capture_output=True)
    if result.returncode != 0:
        print(f"{ref} has no docs/parity/features.json yet; this change is compared with itself")
        return
    with open(out, "wb") as file:
        file.write(result.stdout)
    print(f"base manifest from {ref} written to {out}")


def utf8_streams() -> None:
    """The wording of the manifest and the catalogue is Chinese; a Windows runner's console is cp1252 and would
    crash on the first message that names a marker. Output is UTF-8 everywhere, whatever the console says."""
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8", errors="replace")


def main() -> None:
    utf8_streams()
    if len(sys.argv) > 1 and sys.argv[1] == "--self-test":
        self_test()
        return
    if len(sys.argv) > 1 and sys.argv[1] == "base":
        parser = argparse.ArgumentParser(prog="parity_gate.py base")
        parser.add_argument("command")
        parser.add_argument("--ref", required=True)
        parser.add_argument("--out", required=True)
        given = parser.parse_args()
        base_manifest(given.ref, given.out)
        return
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    s = sub.add_parser("static")
    s.add_argument("--manifest", required=True)
    s.add_argument("--base")
    s.add_argument("--catalogue")
    s.add_argument("--root", default=".")
    k = sub.add_parser("collect")
    k.add_argument("--platform", choices=OTHER, required=True)
    k.add_argument("--from", dest="source", choices=("attachments", "logcat"), required=True)
    k.add_argument("--input", required=True)
    k.add_argument("--out", required=True)
    n = sub.add_parser("plan")
    n.add_argument("--manifest", required=True)
    n.add_argument("--platform", choices=OTHER, required=True)
    n.add_argument("--out", required=True)
    c = sub.add_parser("scan")
    c.add_argument("--manifest", required=True)
    c.add_argument("--platform", choices=PLATFORMS, required=True)
    c.add_argument("--catalogue")
    c.add_argument("--report", required=True)
    c.add_argument("--enforce", action="store_true")
    c.add_argument("paths", nargs="+")
    e = sub.add_parser("evaluate")
    e.add_argument("--manifest", required=True)
    e.add_argument("--platform", choices=PLATFORMS, required=True)
    e.add_argument("--mode", choices=("release", "pr"), required=True)
    e.add_argument("--report", required=True)
    e.add_argument("--scan")
    e.add_argument("--baseline")
    e.add_argument("--version")
    e.add_argument("--summary")
    p = sub.add_parser("pretag")
    p.add_argument("--manifest", required=True)
    p.add_argument("--catalogue", required=True)
    p.add_argument("--version", required=True)
    p.add_argument("--platforms", default="")
    args = parser.parse_args()

    if args.command == "collect":
        found = collect(args.platform, args.source, args.input)
        os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as file:
            json.dump(found, file, ensure_ascii=False, indent=1)
        print(f"{len(found.get('results', []))} results collected for {args.platform}; "
              f"{'harness error: ' + str(found['harness_error']) if found.get('harness_error') else 'report in ' + args.out}")
        return
    manifest = load(args.manifest)
    if args.command == "plan":
        walked = plan(manifest, args.platform)
        os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as file:
            json.dump(walked, file, ensure_ascii=False, indent=1)
        print(f"{len(walked['entries'])} entries to walk on {args.platform}")
    elif args.command == "static":
        base = load(args.base) if args.base and os.path.isfile(args.base) else None
        catalogue = load(args.catalogue) if args.catalogue else None
        errors = check_static(manifest, base, catalogue, args.root)
        for error in errors:
            print(f"::error::{error}")
        if errors:
            sys.exit(1)
        print(f"parity manifest ok ({len(manifest['features'])} features"
              f"{', compared with the base' if base else ', no base to compare with'})")
    elif args.command == "scan":
        found = scan(manifest, args.platform, args.paths, args.catalogue)
        with open(args.report, "w", encoding="utf-8") as file:
            json.dump(found, file, ensure_ascii=False, indent=1)
        for hit in found["placeholder_hits"]:
            print(f"::{'error' if args.enforce else 'warning'}::placeholder {hit['marker']!r} in {hit['file']}")
        print(f"scanned {len(args.paths)} paths: {len(found['placeholder_hits'])} placeholder hits")
        if args.enforce and found["placeholder_hits"]:
            sys.exit(1)
    elif args.command == "evaluate":
        report = load(args.report)
        scanned = load(args.scan) if args.scan and os.path.isfile(args.scan) else None
        baseline = load(args.baseline) if args.baseline and os.path.isfile(args.baseline) else manifest
        ok, text = evaluate(manifest, args.platform, args.mode, report, scanned,
                            baseline if args.mode == "pr" else None, args.version)
        print(text)
        if args.summary:
            with open(args.summary, "a", encoding="utf-8") as file:
                file.write(text)
        if not ok:
            print(f"::error::parity gate ({args.platform}, {args.mode}) blocks: see the summary above")
            sys.exit(1)
    else:
        platforms = [name for name in args.platforms.replace(" ", "").split(",") if name]
        errors = pretag(manifest, load(args.catalogue), args.version, platforms)
        for error in errors:
            print(f"::error::{error}")
        if errors:
            sys.exit(1)
        print(f"parity pre-tag check ok for {platforms or 'no desktop platform'}")


if __name__ == "__main__":
    main()

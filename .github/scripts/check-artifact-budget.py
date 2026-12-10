#!/usr/bin/env python3
"""Build artifact size budgets (blocking). Config: .github/artifact-budget.toml.

Every built artifact given on the command line must match an `[[artifact]]` entry (`match`: fnmatch globs on the
file name, first match wins; a file without an entry fails, so a new artifact cannot ship without a budget) and
may not exceed its `max_bytes`.

A second check compares an artifact with the asset of the same kind in the latest published release. An entry
opts in with `release_asset`, a glob on the release asset names (`anixops-net-v*-windows-x64.msi`; the `*` is
the version). The release is the newest stable release (tag `vX.Y.Z`, no pre-release, no draft) that is at least
`release_since` (default 0.0.0) and has such an asset: the desktop line (Windows, Linux) and the mobile line
(Android) are released separately, so a platform whose latest release carries no matching asset is not compared,
and `release_since` keeps an artifact from being compared with an older generation of the app. Growth above
`growth_limit_percent` (10) fails unless the entry carries `release_growth_ok = "<release tag>"` for that very
release. When the API is not reachable (no `gh`, no token, network error) the comparison is skipped, said so in
the log, and only the budget applies.

The budget file itself is checked: `max_bytes` above `baseline` plus 10 percent needs a `raise_reason` line,
and so does `release_growth_ok`.

Usage: check-artifact-budget.py FILE... | --self-test
"""
import fnmatch
import json
import math
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

BUDGET = ".github/artifact-budget.toml"
DEFAULT_REPO = "AnixOps/anixops-net"
HEADROOM = 1.10


def find_entry(name, entries):
    for entry in entries:
        if any(fnmatch.fnmatchcase(name, pattern) for pattern in entry["match"]):
            return entry
    return None


def stable_version(tag):
    """(major, minor, patch) of a stable tag `vX.Y.Z`, else None (release candidates and betas are not stable)."""
    m = re.fullmatch(r"v(\d+)\.(\d+)\.(\d+)", tag)
    return tuple(int(part) for part in m.groups()) if m else None


def parse_since(text):
    return tuple(int(part) for part in (text.split(".") + ["0", "0"])[:3])


def validate_budget(config):
    errors = []
    for entry in config.get("artifact", []):
        label = entry.get("name", "?")
        missing = [key for key in ("name", "match", "max_bytes", "baseline", "source") if key not in entry]
        if missing:
            errors.append(f"::error file={BUDGET}::entry {label} lacks {', '.join(missing)}")
            continue
        if entry["max_bytes"] > math.ceil(entry["baseline"] * HEADROOM) + 1024 and not entry.get("raise_reason"):
            errors.append(
                f"::error file={BUDGET}::entry {label}: max_bytes {entry['max_bytes']} is more than 10% over the baseline "
                f"{entry['baseline']}; a raise needs a `raise_reason` line in the same pull request"
            )
        if entry.get("release_growth_ok") and not entry.get("raise_reason"):
            errors.append(f"::error file={BUDGET}::entry {label}: `release_growth_ok` needs a `raise_reason` line")
        if entry.get("release_since") and parse_since(entry["release_since"]) == (0, 0, 0):
            errors.append(f"::error file={BUDGET}::entry {label}: `release_since` must be a version such as 1.2.0")
    return errors


def fetch_releases(repo):
    """Return [(version, tag, {asset name: size})] of the stable releases, newest first, or (None, reason)."""
    try:
        out = subprocess.run(
            ["gh", "api", f"repos/{repo}/releases?per_page=100"], check=True, capture_output=True, text=True, encoding="utf-8", timeout=60
        ).stdout
        # Release notes are UTF-8 (Chinese); without an explicit encoding Windows decodes with the ANSI code page,
        # the reader fails and stdout comes back None.
        releases = []
        for release in json.loads(out):
            version = stable_version(release["tag_name"])
            if version and not release.get("prerelease") and not release.get("draft"):
                releases.append((version, release["tag_name"], {a["name"]: a["size"] for a in release.get("assets", [])}))
        return sorted(releases, reverse=True)
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
        return None, f"{type(error).__name__}: {error}"[:200]


def released_size(entry, releases):
    """(tag, size) of the entry's asset in the newest stable release that has one, else None."""
    pattern = entry.get("release_asset")
    if not pattern:
        return None
    since = parse_since(entry.get("release_since", "0.0.0"))
    for version, tag, assets in releases:
        if version < since:
            break
        for asset, size in sorted(assets.items()):
            if fnmatch.fnmatchcase(asset, pattern):
                return tag, size
    return None


def evaluate(files, config, releases):
    """files: {name: size}. releases: list from fetch_releases, or None when unreachable. Returns (errors, rows)."""
    errors, rows = validate_budget(config), []
    entries = config.get("artifact", [])
    limit = config.get("growth_limit_percent", 10)
    for name, size in sorted(files.items()):
        entry = find_entry(name, entries)
        if entry is None:
            errors.append(f"::error::{name} has no entry in {BUDGET}; add one with max_bytes, baseline and the source of the number")
            continue
        status = "ok"
        if size > entry["max_bytes"]:
            status = "over budget"
            errors.append(
                f"::error::{name} is {size} bytes, over its budget of {entry['max_bytes']} ({entry['name']}). "
                f"Shrink it, or raise max_bytes in {BUDGET} in the same pull request with a `raise_reason` line"
            )
        released = released_size(entry, releases) if releases is not None else None
        growth = "-"
        if released:
            tag, released_bytes = released
            pct = (size - released_bytes) * 100.0 / released_bytes
            growth = f"{pct:+.1f}% vs {tag}"
            if pct > limit and entry.get("release_growth_ok") != tag:
                status = "grew"
                errors.append(
                    f"::error::{name} grew {pct:.1f}% ({released_bytes} -> {size} bytes) against {tag}, over {limit}%. "
                    f"Shrink it, or set release_growth_ok = \"{tag}\" with a `raise_reason` line on entry {entry['name']} in {BUDGET}"
                )
        rows.append((name, size, entry["max_bytes"], growth, status))
    return errors, rows


def self_test():
    config = {
        "artifact": [
            {"name": "msi", "match": ["anixops-net-*.msi"], "max_bytes": 1100, "baseline": 1000, "source": "s",
             "release_asset": "anixops-net-v*-windows-x64.msi", "release_since": "1.2.0"},
            {"name": "apk", "match": ["anixops-net-android-arm64-*.apk"], "max_bytes": 5000, "baseline": 4000, "source": "s",
             "release_asset": "anixops-net-v*-android-arm64.apk", "release_since": "1.2.0"},
            {"name": "bin", "match": ["anixops-netd"], "max_bytes": 900, "baseline": 800, "source": "s"},
            {"name": "waived", "match": ["waived.msi"], "max_bytes": 5000, "baseline": 4000, "source": "s", "raise_reason": "r",
             "release_asset": "waived-v*.msi", "release_growth_ok": "v1.2.1"},
        ]
    }
    releases = [
        ((1, 2, 1), "v1.2.1", {"anixops-net-v1.2.1-windows-x64.msi": 1050, "anixops-net-v1.2.1-windows-x64-portable.zip": 5, "waived-v1.2.1.msi": 1000}),
        ((1, 2, 0), "v1.2.0", {}),
        ((1, 0, 4), "v1.0.4", {"anixops-net-v1.0.4-android-arm64.apk": 100, "anixops-net-v1.0.4-windows-x64.msi": 100}),
    ]
    errors, rows = evaluate({"anixops-net-0.3.1.msi": 1090, "anixops-net-android-arm64-debug.apk": 4999, "anixops-netd": 900}, config, releases)
    assert errors == [], errors  # +3.8% against 1.2.1; the apk has no asset in a release since 1.2.0 (1.0.4 is an older app); bin has none
    assert dict((r[0], r[3]) for r in rows)["anixops-net-0.3.1.msi"] == "+3.8% vs v1.2.1", rows
    assert dict((r[0], r[3]) for r in rows)["anixops-net-android-arm64-debug.apk"] == "-", rows
    errors, _ = evaluate({"anixops-net-0.3.1.msi": 1101}, config, [])
    assert len(errors) == 1 and "over its budget" in errors[0], errors
    errors, _ = evaluate({"anixops-net-0.3.1.msi": 1100}, config, [((1, 2, 1), "v1.2.1", {"anixops-net-v1.2.1-windows-x64.msi": 900})])
    assert len(errors) == 1 and "grew" in errors[0], errors  # +22%
    errors, rows = evaluate({"waived.msi": 2000}, config, releases)
    assert errors == [] and rows[0][3].startswith("+100.0%"), (errors, rows)  # grew 100%, waived for v1.2.1 only
    errors, _ = evaluate({"waived.msi": 2000}, config, [((1, 3, 0), "v1.3.0", {"waived-v1.3.0.msi": 1000})])
    assert len(errors) == 1 and "grew" in errors[0], errors  # the waiver is for one release
    errors, rows = evaluate({"anixops-net-0.3.1.msi": 1090}, config, None)
    assert errors == [] and rows[0][3] == "-", (errors, rows)  # API unreachable: budget only
    errors, _ = evaluate({"unknown-1.0.bin": 1}, config, None)
    assert len(errors) == 1 and "no entry" in errors[0], errors
    bad = {"artifact": [{"name": "b", "match": ["x"], "max_bytes": 5000, "baseline": 1000, "source": "s"},
                        {"name": "c", "match": ["y"], "max_bytes": 1000, "baseline": 1000, "source": "s", "release_growth_ok": "v1"},
                        {"name": "d", "match": ["z"], "max_bytes": 1000}]}
    assert len(validate_budget(bad)) == 3, validate_budget(bad)
    assert stable_version("v1.2.1") == (1, 2, 1) and stable_version("v1.3.0-rc.1") is None and stable_version("1.2.1") is None
    assert parse_since("1.2") == (1, 2, 0) and parse_since("1.2.0") == (1, 2, 0)
    # The committed budget file must be well formed and cover every artifact name the workflows produce.
    with open(Path(__file__).resolve().parents[2] / BUDGET, "rb") as handle:
        committed = tomllib.load(handle)
    assert validate_budget(committed) == [], validate_budget(committed)
    for sample in ("anixops-net-0.3.0.msi", "anixops-net-0.3.1.msi", "anixops-net-android-arm64-debug.apk",
                   "anixops-net-android-unsigned.aab", "anixops-net", "anixops-netd", "anixops-mcp", "anixops"):
        assert find_entry(sample, committed["artifact"]) is not None, sample
    assert find_entry("anixops-net-android-arm64-debug.apk", committed["artifact"])["name"] != find_entry("anixops-net-0.3.1.msi", committed["artifact"])["name"]
    # Release asset globs match the published names and nothing else of a release.
    msi = find_entry("anixops-net-0.3.1.msi", committed["artifact"])["release_asset"]
    assert fnmatch.fnmatchcase("anixops-net-v1.2.1-windows-x64.msi", msi)
    assert not fnmatch.fnmatchcase("anixops-net-v1.2.1-windows-x64-portable.zip", msi)
    print("check-artifact-budget self-test ok")
    return 0


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    paths = argv[1:]
    if not paths:
        print(__doc__)
        return 2
    with open(BUDGET, "rb") as handle:
        config = tomllib.load(handle)
    files = {}
    for path in paths:
        if not os.path.isfile(path):
            print(f"::error::{path} does not exist; the artifact was not built")
            return 1
        files[os.path.basename(path)] = os.path.getsize(path)
    fetched = fetch_releases(os.environ.get("GITHUB_REPOSITORY") or DEFAULT_REPO)
    if isinstance(fetched, tuple):
        releases = None
        print(f"release comparison skipped: releases not reachable ({fetched[1]}); only the budget in {BUDGET} applies")
    else:
        releases = fetched
        print(f"release comparison against the newest stable release with a matching asset ({len(releases)} stable releases read)")
    errors, rows = evaluate(files, config, releases)
    for name, size, budget, growth, status in rows:
        print(f"{name}: {size} bytes, budget {budget}, {growth}, {status}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write("### 构建产物体积预算\n\n| 产物 | 字节 | 预算 | 与最新发布版相比 | 结果 |\n| --- | --- | --- | --- | --- |\n")
            for name, size, budget, growth, status in rows:
                handle.write(f"| `{name}` | {size} | {budget} | {growth} | {status} |\n")
    for error in errors:
        print(error)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

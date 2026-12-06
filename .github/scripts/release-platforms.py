#!/usr/bin/env python3
"""Per-tag platform withholding for the public GitHub release (.github/release-platforms.json).

The file maps an exact tag to the desktop platforms its release must not build or attach. Only "windows" and
"linux" can be withheld: Android is always required and Apple builds are not part of release.yml. Any unknown key,
platform or malformed value fails.

  release-platforms.py check [--rev R]                validate the file
  release-platforms.py resolve --tag T [--rev R]      validate, then print key=value lines (for GITHUB_OUTPUT)
  release-platforms.py notes --tag T [--rev R]        require the tag's notes to carry the policy's notes_phrase
(--rev reads the policy and notes from that commit instead of the working tree.)
  release-platforms.py --self-test
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

POLICY = Path(".github/release-platforms.json")
PLATFORMS = ("windows", "linux")
TAG = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta|rc)\.[1-9][0-9]*)?")
ENTRY_KEYS = {"withhold", "reason", "notes_phrase"}


def validate(data):
    if not isinstance(data, dict):
        raise ValueError("top level must be an object mapping tags to entries")
    for tag, entry in data.items():
        if not TAG.fullmatch(tag):
            raise ValueError(f"{tag!r} is not an exact release tag")
        if not isinstance(entry, dict):
            raise ValueError(f"{tag}: entry must be an object")
        if set(entry) != ENTRY_KEYS:
            raise ValueError(f"{tag}: keys must be exactly {sorted(ENTRY_KEYS)}, got {sorted(entry)}")
        withhold = entry["withhold"]
        if (not isinstance(withhold, list) or not withhold or len(set(withhold)) != len(withhold)
                or any(p not in PLATFORMS for p in withhold)):
            raise ValueError(f"{tag}: withhold must be a non-empty list of distinct names from {list(PLATFORMS)}")
        for key in ("reason", "notes_phrase"):
            value = entry[key]
            if not isinstance(value, str) or not value.strip() or value != value.strip() or "\n" in value:
                raise ValueError(f"{tag}: {key} must be a non-empty single-line string without edge spaces")
    return data


def load(text=None):
    try:
        data = json.loads(POLICY.read_text(encoding="utf-8") if text is None else text)
        return validate(data)
    except (OSError, json.JSONDecodeError) as exc:
        raise ValueError(f"{POLICY}: {exc}") from exc


def resolve(data, tag):
    entry = data.get(tag)
    withheld = entry["withhold"] if entry else []
    return {
        "build_windows": "false" if "windows" in withheld else "true",
        "build_linux": "false" if "linux" in withheld else "true",
        "withheld_platforms": ",".join(withheld),
        "withheld_reason": entry["reason"] if entry else "",
    }


def check_notes(data, tag, notes_text):
    entry = data.get(tag)
    if entry and entry["notes_phrase"] not in notes_text:
        raise ValueError(f"release notes for {tag} must contain the sentence: {entry['notes_phrase']}")


def self_test():
    good = {"v1.2.0": {"withhold": ["windows", "linux"], "reason": "r", "notes_phrase": "p"}}
    validate(good)
    assert resolve(good, "v1.2.0")["build_windows"] == "false"
    assert resolve(good, "v1.2.0-rc.1") == {"build_windows": "true", "build_linux": "true",
                                           "withheld_platforms": "", "withheld_reason": ""}
    one = {"v1.2.1": {"withhold": ["linux"], "reason": "r", "notes_phrase": "p"}}
    assert resolve(one, "v1.2.1")["build_windows"] == "true" and resolve(one, "v1.2.1")["build_linux"] == "false"
    check_notes(good, "v1.2.0", "x p y")
    for bad_notes in ("", "other"):
        try:
            check_notes(good, "v1.2.0", bad_notes)
        except ValueError:
            pass
        else:
            raise AssertionError("missing phrase accepted")
    check_notes(good, "v1.3.0", "")
    entry = good["v1.2.0"]
    bad = [
        [], {"1.2.0": entry}, {"v1.2": entry}, {"v1.2.*": entry}, {"v1.2.0": []},
        {"v1.2.0": {**entry, "extra": 1}}, {"v1.2.0": {"withhold": ["windows"], "reason": "r"}},
        {"v1.2.0": {**entry, "withhold": []}}, {"v1.2.0": {**entry, "withhold": ["android"]}},
        {"v1.2.0": {**entry, "withhold": ["macos"]}}, {"v1.2.0": {**entry, "withhold": ["linux", "linux"]}},
        {"v1.2.0": {**entry, "withhold": "linux"}}, {"v1.2.0": {**entry, "reason": ""}},
        {"v1.2.0": {**entry, "notes_phrase": " "}}, {"v1.2.0": {**entry, "notes_phrase": "a\nb"}},
    ]
    for item in bad:
        try:
            validate(item)
        except ValueError:
            continue
        raise AssertionError(f"accepted {item!r}")
    print("release-platforms self-test ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--self-test", action="store_true")
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("check")
    for name in ("check", "resolve", "notes"):
        p = sub.add_parser(name) if name != "check" else sub.choices["check"]
        if name != "check":
            p.add_argument("--tag", required=True)
        p.add_argument("--rev", help="read the policy and notes from this commit instead of the working tree")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    try:
        rev = getattr(args, "rev", None)

        def show(path):
            return subprocess.run(["git", "show", f"{rev}:{path}"], check=True, capture_output=True,
                                  text=True).stdout

        if args.command == "check":
            load(show(str(POLICY)) if rev else None)
            print("release-platforms ok")
        elif args.command == "resolve":
            for key, value in resolve(load(show(str(POLICY)) if rev else None), args.tag).items():
                print(f"{key}={value}")
        elif args.command == "notes":
            data = load(show(str(POLICY)) if rev else None)
            notes = f"docs/release-notes/{args.tag}.md"
            check_notes(data, args.tag, show(notes) if rev else Path(notes).read_text(encoding="utf-8"))
        else:
            parser.error("a command is required")
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        print(f"::error::{exc}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

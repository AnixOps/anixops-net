#!/usr/bin/env python3
"""Per-tag platform withholding for the public GitHub release (.github/release-platforms.json).

The file maps an exact tag to the platforms its release does not publish: "windows", "linux", "ios", "macos" and
"android" can each be withheld (user decision 2026-12-08: desktop-only 1.2.1). release.yml skips the Windows, Linux
and Android builds and attachments of a withheld platform; the Apple builds live in the private anx repository, which
must refuse a tag that withholds ios or macos. Every platform a tag does not withhold is gated in full. Any unknown
key, platform or malformed value fails.

  release-platforms.py check [--rev R]                validate the file
  release-platforms.py resolve --tag T [--rev R] [--main-file F | --main-rev M]
                                                      validate, then print key=value lines (for GITHUB_OUTPUT)
  release-platforms.py notes --tag T [--rev R] [--main-file F | --main-rev M]
                                                      require the tag's notes to carry the policy's notes_phrase
  release-platforms.py compare --tag T --rev R --main-rev M
                                                      fail if the candidate withholds fewer platforms than main
  release-platforms.py expected-assets --build-windows B --build-linux B --publish-android B
                                                      print the number of files the GitHub release must carry
(--rev reads the policy and notes from that commit instead of the working tree. The protected main policy, given by
--main-file or --main-rev, is merged in: the withheld platforms are the union, so deleting an entry from the
tagged commit cannot bypass it; reason and phrase come from the tag's own entry when it withholds, else main's.)
  release-platforms.py --self-test
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

POLICY = Path(".github/release-platforms.json")
PLATFORMS = ("windows", "linux", "ios", "macos", "android")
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
        "build_ios": "false" if "ios" in withheld else "true",
        "build_macos": "false" if "macos" in withheld else "true",
        "build_android": "false" if "android" in withheld else "true",
        "gated_platforms": ",".join(p for p in PLATFORMS if p not in withheld),
        "withheld_platforms": ",".join(withheld),
        "withheld_reason": entry["reason"] if entry else "",
    }


def merge(data, main, tag):
    """Stricter of the candidate policy and the protected main policy for one tag."""
    own, other = data.get(tag), (main or {}).get(tag)
    if not other:
        return data
    if not own:
        return {**data, tag: other}
    union = [p for p in PLATFORMS if p in own["withhold"] or p in other["withhold"]]
    return {**data, tag: {**own, "withhold": union}}


def looser_than_main(data, main, tag):
    """Platforms main withholds for the tag that the candidate does not."""
    own = (data.get(tag) or {}).get("withhold", [])
    return [p for p in ((main or {}).get(tag) or {}).get("withhold", []) if p not in own]


def expected_assets(build_windows, build_linux, publish_android):
    """Files attached to the release: SHA256SUMS plus 2 per built desktop platform and 1 for the APK.

    Zero (a notes-only release: no files, no SHA256SUMS) is allowed only when both desktop platforms are withheld
    and the APK is not published; every other combination has at least the files of what it builds."""
    n = 2 * bool(build_windows) + 2 * bool(build_linux) + bool(publish_android)
    return n + 1 if n else 0


def check_notes(data, tag, notes_text):
    entry = data.get(tag)
    if entry and entry["notes_phrase"] not in notes_text:
        raise ValueError(f"release notes for {tag} must contain the sentence: {entry['notes_phrase']}")


def one_for(tag, withhold):
    return {tag: {"withhold": withhold, "reason": "r", "notes_phrase": "p"}}


def parse_bool(value):
    if value not in ("true", "false"):
        raise ValueError(f"expected true or false, got {value!r}")
    return value == "true"


def self_test():
    good = {"v1.2.0": {"withhold": ["windows", "linux"], "reason": "r", "notes_phrase": "p"}}
    validate(good)
    assert resolve(good, "v1.2.0")["build_windows"] == "false"
    assert resolve(good, "v1.2.0-rc.1") == {
        "build_windows": "true", "build_linux": "true", "build_ios": "true", "build_macos": "true",
        "build_android": "true", "gated_platforms": "windows,linux,ios,macos,android",
        "withheld_platforms": "", "withheld_reason": ""}
    assert resolve(good, "v1.2.0")["gated_platforms"] == "ios,macos,android"
    assert resolve(good, "v1.2.0")["build_android"] == "true"
    mobile = one_for("v1.2.1", ["ios", "macos", "android"])
    validate(mobile)
    got = resolve(mobile, "v1.2.1")
    assert got["build_ios"] == got["build_macos"] == got["build_android"] == "false"
    assert got["build_windows"] == got["build_linux"] == "true" and got["gated_platforms"] == "windows,linux"
    assert got["withheld_platforms"] == "ios,macos,android"
    assert resolve(one_for("v1.2.1", list(PLATFORMS)), "v1.2.1")["gated_platforms"] == ""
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
        {"v1.2.0": {**entry, "withhold": []}}, {"v1.2.0": {**entry, "withhold": ["web"]}},
        {"v1.2.0": {**entry, "withhold": ["Android"]}}, {"v1.2.0": {**entry, "withhold": ["linux", "linux"]}},
        {"v1.2.0": {**entry, "withhold": "linux"}}, {"v1.2.0": {**entry, "reason": ""}},
        {"v1.2.0": {**entry, "notes_phrase": " "}}, {"v1.2.0": {**entry, "notes_phrase": "a\nb"}},
    ]
    for item in bad:
        try:
            validate(item)
        except ValueError:
            continue
        raise AssertionError(f"accepted {item!r}")
    # Protected-main union: deleting or weakening the candidate's entry cannot bypass main's policy.
    main = {"v1.2.0": {"withhold": ["linux"], "reason": "main reason", "notes_phrase": "main phrase"}}
    assert resolve(merge({}, main, "v1.2.0"), "v1.2.0")["build_linux"] == "false"
    assert resolve(merge({}, main, "v1.2.0"), "v1.2.0")["withheld_reason"] == "main reason"
    assert merge({}, main, "v1.2.0")["v1.2.0"]["notes_phrase"] == "main phrase"
    both = merge(one_for("v1.2.0", ["windows"]), main, "v1.2.0")
    assert both["v1.2.0"]["withhold"] == ["windows", "linux"] and both["v1.2.0"]["reason"] == "r"
    assert merge(good, main, "v1.2.0")["v1.2.0"]["withhold"] == ["windows", "linux"]
    assert merge(good, main, "v1.2.0")["v1.2.0"]["reason"] == "r"
    assert merge(good, {}, "v1.2.0") == good and merge(good, None, "v1.2.0") == good
    assert merge({}, main, "v1.3.0") == {}
    assert looser_than_main({}, main, "v1.2.0") == ["linux"]
    assert looser_than_main(one_for("v1.2.0", ["windows"]), main, "v1.2.0") == ["linux"]
    assert looser_than_main(good, main, "v1.2.0") == [] and looser_than_main({}, {}, "v1.2.0") == []
    assert looser_than_main({}, main, "v1.3.0") == []
    # Mobile platforms follow the same rules: the union keeps main's withheld mobile platforms, in PLATFORMS order.
    main_mobile = one_for("v1.2.1", ["ios", "macos", "android"])
    assert looser_than_main(one_for("v1.2.1", ["android"]), main_mobile, "v1.2.1") == ["ios", "macos"]
    assert looser_than_main(one_for("v1.2.1", ["windows"]), main_mobile, "v1.2.1") == ["ios", "macos", "android"]
    merged = merge(one_for("v1.2.1", ["linux", "android"]), main_mobile, "v1.2.1")["v1.2.1"]["withhold"]
    assert merged == ["linux", "ios", "macos", "android"]
    assert resolve(merge({}, main_mobile, "v1.2.1"), "v1.2.1")["build_android"] == "false"
    assert merge({}, main_mobile, "v1.2.2") == {}
    # Asset counts: nothing withheld + Android; withheld both + Android; withheld both, no Android; withheld one.
    assert expected_assets(True, True, True) == 6
    assert expected_assets(True, True, False) == 5
    assert expected_assets(False, False, True) == 2
    assert expected_assets(False, False, False) == 0
    assert expected_assets(True, False, False) == 3 and expected_assets(False, True, False) == 3
    assert expected_assets(True, False, True) == 4 and expected_assets(False, True, True) == 4
    assert parse_bool("true") is True and parse_bool("false") is False
    try:
        parse_bool("")
    except ValueError:
        pass
    else:
        raise AssertionError("empty boolean accepted")
    print("release-platforms self-test ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--self-test", action="store_true")
    sub = parser.add_subparsers(dest="command")
    for name in ("check", "resolve", "notes", "compare"):
        p = sub.add_parser(name)
        if name != "check":
            p.add_argument("--tag", required=True)
        p.add_argument("--rev", help="read the policy and notes from this commit instead of the working tree")
        if name in ("resolve", "notes", "compare"):
            group = p.add_mutually_exclusive_group(required=name == "compare")
            group.add_argument("--main-file", help="policy file of the protected main snapshot")
            group.add_argument("--main-rev", help="read the protected main policy from this revision")
    p = sub.add_parser("expected-assets")
    for flag in ("--build-windows", "--build-linux", "--publish-android"):
        p.add_argument(flag, required=True, choices=("true", "false"))
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    try:
        rev = getattr(args, "rev", None)

        def show(path, at=None):
            return subprocess.run(["git", "show", f"{at or rev}:{path}"], check=True, capture_output=True,
                                  text=True).stdout

        def main_policy():
            if getattr(args, "main_file", None):
                return load(Path(args.main_file).read_text(encoding="utf-8"))
            if getattr(args, "main_rev", None):
                # An unresolvable ref must fail, not read as "main withholds nothing" (audit N-1).
                subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{args.main_rev}^{{commit}}"],
                               check=True, capture_output=True)
                try:
                    text = show(str(POLICY), args.main_rev)
                except subprocess.CalledProcessError:
                    return {}  # main predates the policy file: it withholds nothing
                return load(text)
            return {}

        if args.command == "check":
            load(show(str(POLICY)) if rev else None)
            print("release-platforms ok")
        elif args.command == "resolve":
            data = merge(load(show(str(POLICY)) if rev else None), main_policy(), args.tag)
            for key, value in resolve(data, args.tag).items():
                print(f"{key}={value}")
        elif args.command == "notes":
            data = merge(load(show(str(POLICY)) if rev else None), main_policy(), args.tag)
            notes = f"docs/release-notes/{args.tag}.md"
            check_notes(data, args.tag, show(notes) if rev else Path(notes).read_text(encoding="utf-8"))
        elif args.command == "compare":
            data = load(show(str(POLICY)) if rev else None)
            missing = looser_than_main(data, main_policy(), args.tag)
            if missing:
                raise ValueError(f"protected main withholds {','.join(missing)} for {args.tag}; the candidate does not")
            print("release-platforms candidate is at least as strict as main")
        elif args.command == "expected-assets":
            print(expected_assets(parse_bool(args.build_windows), parse_bool(args.build_linux),
                                  parse_bool(args.publish_android)))
        else:
            parser.error("a command is required")
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        print(f"::error::{exc}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

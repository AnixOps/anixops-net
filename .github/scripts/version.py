#!/usr/bin/env python3
"""The client version: one source, every copy checked, and the release tag checked against it.

The source is `version` under [workspace.package] in Cargo.toml (every crate inherits it, and with it
env!("CARGO_PKG_VERSION") in the subscription User-Agent, crash reports, metrics and diagnostics). The other build
systems cannot read Cargo.toml, so they hold copies, which must equal it:

  Cargo.lock                                         every workspace member's entry (builds use --locked)
  apps/windows-native/Directory.Build.props          <Version>
  apps/windows-native/src/AnixOps.Net.App/app.manifest   assemblyIdentity version (X.Y.Z.0)
  apps/ios/project.yml                               MARKETING_VERSION (iOS and macOS CFBundleShortVersionString)
  apps/android-native/app/build.gradle.kts           versionName default (builds without -Panixops.versionName)

The source holds the plain MAJOR.MINOR.PATCH; a prerelease tag adds its suffix (v1.0.0-rc.1 builds from 1.0.0).

Usage:
  version.py check [--tag vX.Y.Z[-alpha|beta|rc.N]] [--rev REV] [--hosted-testflight]
      Every copy equals the source; with --tag the source also equals the tag without "v" and its prerelease
      suffix. --rev reads the files at that commit (git show REV:path) instead of the working tree, as
      release-tag.yml does for the commit it is about to tag. --hosted-testflight enforces the public
      iOS signing and upload boundary for the checked source version.
  version.py set X.Y.Z
      Writes X.Y.Z into the source and every copy (Cargo.lock: only the workspace members' entries). This is the
      whole version bump.
  version.py android-code --tag TAG [--rev REV]
      Check Android versionCode against the newest other release tag and print the release summary row.
  version.py published-prerelease --tag TAG --rev REV
      For v1.2.0 and v1.3.0, require a published beta or RC of the same version in the candidate's history.
  version.py --self-test
"""

import json
import os
import re
import subprocess
import sys
import tempfile

SOURCE = "Cargo.toml"
ANDROID_GRADLE = "apps/android-native/app/build.gradle.kts"
TAG = re.compile(r"^v(\d+\.\d+\.\d+)(-(alpha|beta|rc)\.[1-9][0-9]*)?$")
PLAIN = re.compile(r"^\d+\.\d+\.\d+$")
ANDROID_CODE = re.compile(r"^[ \t]*versionCode = ([0-9]+)", re.M)
STABLE_REQUIRES_PRERELEASE = {"v1.2.0", "v1.3.0"}


class Tree:
    """Reads repository files from the working tree or from a commit."""

    def __init__(self, root, rev=None):
        self.root = root
        self.rev = rev

    def read(self, path):
        if self.rev is None:
            with open(os.path.join(self.root, path), encoding="utf-8") as f:
                return f.read()
        return subprocess.run(
            ["git", "-C", self.root, "show", f"{self.rev}:{path}"],
            check=True, capture_output=True, text=True,
        ).stdout

    def write(self, path, text):
        if self.rev is not None:
            raise SystemExit("cannot write files at a commit")
        with open(os.path.join(self.root, path), "w", encoding="utf-8", newline="") as f:
            f.write(text)


# Each copy: (path, pattern whose group 2 is the version, how the version is written there).
# Patterns keep groups 1 and 3 (the text around the version) so `set` rewrites only the version.
COPIES = [
    ("apps/windows-native/Directory.Build.props", re.compile(r"(<Version>)([^<]*)(</Version>)"), "{}"),
    ("apps/windows-native/src/AnixOps.Net.App/app.manifest", re.compile(r'(<assemblyIdentity version=")([^"]*)(")'), "{}.0"),
    ("apps/ios/project.yml", re.compile(r'(^    MARKETING_VERSION: ")([^"]*)(")', re.M), "{}"),
    (ANDROID_GRADLE,
     re.compile(r'(^\s*versionName = findProperty\("anixops\.versionName"\) as String\? \?: ")([^"]*)(")', re.M), "{}"),
]
SOURCE_PATTERN = re.compile(r'(\[workspace\.package\][^\[]*?^version = ")([^"]*)(")', re.M | re.S)


def source_version(tree):
    match = SOURCE_PATTERN.search(tree.read(SOURCE))
    if not match:
        raise SystemExit(f"{SOURCE}: no version under [workspace.package]")
    return match.group(2)


def workspace_members(tree):
    """Package names of the workspace members that inherit the workspace version."""
    text = tree.read(SOURCE)
    block = re.search(r"^members = \[(.*?)\]", text, re.M | re.S)
    if not block:
        raise SystemExit(f"{SOURCE}: no workspace members")
    names = []
    for member in re.findall(r'"([^"]+)"', block.group(1)):
        manifest = tree.read(f"{member}/Cargo.toml")
        package = re.search(r"^\[package\](.*?)(?=^\[|\Z)", manifest, re.M | re.S)
        if not package:
            continue
        name = re.search(r'^name = "([^"]+)"', package.group(1), re.M)
        if name and re.search(r"^version\.workspace = true", package.group(1), re.M):
            names.append(name.group(1))
    return names


LOCK_ENTRY = re.compile(r'(\[\[package\]\]\nname = "([^"]+)"\nversion = ")([^"]*)("\n)((?:(?!\[\[package\]\]).)*)', re.S)


def lock_versions(tree, members):
    """{member: version} from Cargo.lock's path entries (no source line) of the workspace members."""
    found = {}
    for match in LOCK_ENTRY.finditer(tree.read("Cargo.lock")):
        name, version, rest = match.group(2), match.group(3), match.group(5)
        if name in members and not re.search(r"^source = ", rest, re.M):
            found[name] = version
    return found


def copies(tree):
    """[(label, version or None)] of every copy."""
    result = []
    for path, pattern, form in COPIES:
        match = pattern.search(tree.read(path))
        if not match:
            result.append((path, None))
            continue
        value = match.group(2)
        # app.manifest is four-part: X.Y.Z.0 stands for X.Y.Z.
        if form == "{}.0":
            value = value[:-2] if value.endswith(".0") and value.count(".") == 3 else f"(not X.Y.Z.0: {value})"
        result.append((path, value))
    members = workspace_members(tree)
    locked = lock_versions(tree, members)
    for name in members:
        result.append((f"Cargo.lock ({name})", locked.get(name)))
    return result


def check(tree, tag=None, *, hosted_testflight=False):
    errors = []
    version = source_version(tree)
    if not PLAIN.match(version):
        errors.append(f"{SOURCE}: version {version!r} must be MAJOR.MINOR.PATCH (a tag adds the prerelease suffix)")
    for label, value in copies(tree):
        if value is None:
            errors.append(f"{label}: version not found")
        elif value != version:
            errors.append(f"{label}: {value} differs from {SOURCE} {version}; run .github/scripts/version.py set {version}")
    if tag is not None:
        match = TAG.match(tag)
        if not match:
            errors.append(f"tag {tag!r} must look like v1.0.0, v1.0.0-beta.1 or v1.0.0-rc.1")
        elif match.group(1) != version:
            errors.append(
                f"tag {tag} is version {match.group(1)}, but the source is {version}: "
                f"bump it first with .github/scripts/version.py set {match.group(1)}"
            )
    if not errors and hosted_testflight:
        major, minor, _ = map(int, version.split("."))
        if major == 1 and minor in (2, 3):
            errors.append(f"iOS {version}: signed archive, export and TestFlight run in a dedicated private Apple build machine")
    return version, errors


def set_version(tree, version):
    if not PLAIN.match(version):
        raise SystemExit(f"{version!r} is not MAJOR.MINOR.PATCH")
    text = tree.read(SOURCE)
    tree.write(SOURCE, SOURCE_PATTERN.sub(lambda m: m.group(1) + version + m.group(3), text, count=1))
    for path, pattern, form in COPIES:
        text = tree.read(path)
        new, count = pattern.subn(lambda m: m.group(1) + form.format(version) + m.group(3), text, count=1)
        if count != 1:
            raise SystemExit(f"{path}: version not found")
        tree.write(path, new)
    members = set(workspace_members(tree))

    def lock_entry(match):
        if match.group(2) in members and not re.search(r"^source = ", match.group(5), re.M):
            return match.group(1) + version + match.group(4) + match.group(5)
        return match.group(0)

    tree.write("Cargo.lock", LOCK_ENTRY.sub(lock_entry, tree.read("Cargo.lock")))


def android_code(text):
    match = ANDROID_CODE.search(text)
    return match.group(1) if match else None


def android_code_summary(tree, tag):
    current = android_code(tree.read(ANDROID_GRADLE))
    if current is None:
        raise SystemExit(f"::error::No versionCode in {ANDROID_GRADLE}.")

    tags = subprocess.run(
        ["git", "-C", tree.root, "tag", "--list", "v*", "--sort=-creatordate"],
        check=True, capture_output=True, text=True,
    ).stdout.splitlines()
    previous = next((name for name in tags if name != tag), None)
    previous_code = None
    if previous is not None:
        try:
            previous_code = android_code(Tree(tree.root, previous).read(ANDROID_GRADLE))
        except subprocess.CalledProcessError:
            # The newest earlier tag may predate the native Android app.
            pass
    if previous_code is not None and int(current) <= int(previous_code):
        raise SystemExit(
            f"::error::Android versionCode {current} is not above {previous_code} in {previous}; "
            f"raise it in {ANDROID_GRADLE}."
        )
    return f"| Android versionCode | {current} (previous release {previous or 'none'}: {previous_code or 'no native Android app'}) |"


def published_prerelease(tree, stable, releases):
    prerelease = re.compile(rf"{re.escape(stable)}-(?:beta|rc)\.[1-9][0-9]*")
    for release in releases:
        tag = release.get("tag_name")
        published = release.get("published_at")
        if (release.get("draft") is not False or release.get("prerelease") is not True
                or not isinstance(published, str) or not published
                or not isinstance(tag, str) or not prerelease.fullmatch(tag)):
            continue
        ancestry = subprocess.run(
            ["git", "-C", tree.root, "merge-base", "--is-ancestor", f"refs/tags/{tag}^{{commit}}", tree.rev],
            capture_output=True,
        )
        if ancestry.returncode == 0:
            return tag
    return None


def run(argv, root):
    if not argv:
        raise SystemExit(__doc__)
    command, rest = argv[0], argv[1:]
    if command == "set":
        if len(rest) != 1:
            raise SystemExit("usage: version.py set X.Y.Z")
        set_version(Tree(root), rest[0])
        print(f"version set to {rest[0]}")
        return 0
    if command not in ("check", "android-code", "published-prerelease"):
        raise SystemExit(__doc__)
    tag = rev = None
    hosted_testflight = False
    while rest:
        if rest[0] == "--tag" and len(rest) > 1:
            tag, rest = rest[1], rest[2:]
        elif rest[0] == "--rev" and len(rest) > 1:
            rev, rest = rest[1], rest[2:]
        elif rest[0] == "--hosted-testflight" and command == "check":
            hosted_testflight, rest = True, rest[1:]
        else:
            raise SystemExit(__doc__)
    tree = Tree(root, rev)
    if command == "android-code":
        if tag is None or not TAG.fullmatch(tag):
            raise SystemExit("usage: version.py android-code --tag TAG [--rev REV]")
        print(android_code_summary(tree, tag))
        return 0
    if command == "published-prerelease":
        if tag is None or not TAG.fullmatch(tag) or rev is None:
            raise SystemExit("usage: version.py published-prerelease --tag TAG --rev REV")
        if tag not in STABLE_REQUIRES_PRERELEASE:
            return 0
        repository = os.environ["GITHUB_REPOSITORY"]
        pages = json.loads(subprocess.run(
            ["gh", "api", "--paginate", "--slurp", f"repos/{repository}/releases?per_page=100"],
            check=True, capture_output=True, text=True,
        ).stdout)
        prerelease = published_prerelease(tree, tag, (release for page in pages for release in page))
        if prerelease is None:
            raise SystemExit(f"::error::{tag} requires a published {tag}-beta.N or {tag}-rc.N in the history of {rev}.")
        print(prerelease)
        return 0

    version, errors = check(tree, tag, hosted_testflight=hosted_testflight)
    for error in errors:
        print(f"::error::{error}")
    if errors:
        return 1
    print(f"version {version}: every copy matches" + (f", tag {tag} matches" if tag else ""))
    return 0


# --- self-test -------------------------------------------------------------------------------------------------

FIXTURE = {
    "Cargo.toml": '[workspace]\nmembers = [\n    "apps/a",\n    "crates/b",\n]\nresolver = "2"\n\n'
                  '[workspace.package]\nversion = "0.3.0"\nedition = "2021"\n\n[workspace.dependencies]\n'
                  'serde = { version = "1.0.0" }\n',
    "apps/a/Cargo.toml": '[package]\nname = "app-a"\nversion.workspace = true\n\n[dependencies]\n'
                         'gtk = { version = "2" }\n',
    "crates/b/Cargo.toml": '[package]\nname = "crate-b"\nversion.workspace = true\n',
    "Cargo.lock": '# generated\nversion = 4\n\n'
                  '[[package]]\nname = "app-a"\nversion = "0.3.0"\ndependencies = [\n "crate-b",\n]\n\n'
                  '[[package]]\nname = "crate-b"\nversion = "0.3.0"\n\n'
                  '[[package]]\nname = "dtor"\nversion = "0.3.0"\n'
                  'source = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "00"\n',
    "apps/windows-native/Directory.Build.props": "<Project>\n  <PropertyGroup>\n    <Version>0.3.0</Version>\n"
                                                 "  </PropertyGroup>\n</Project>\n",
    "apps/windows-native/src/AnixOps.Net.App/app.manifest": '<?xml version="1.0" encoding="utf-8"?>\n'
        '<assembly manifestVersion="1.0">\n  <assemblyIdentity version="0.3.0.0" name="AnixOps.Net.App" />\n'
        '</assembly>\n',
    "apps/ios/project.yml": 'settings:\n  base:\n    SWIFT_VERSION: "5.10"\n    MARKETING_VERSION: "0.3.0"\n'
                            '    CURRENT_PROJECT_VERSION: "1"\n',
    "apps/android-native/app/build.gradle.kts": '        versionCode = 3007\n'
        '        versionName = findProperty("anixops.versionName") as String? ?: "0.3.0"\n',
}


def test_release_history(failures):
    with tempfile.TemporaryDirectory() as root:
        def git(*args, day=1):
            date = f"2026-01-{day:02}T12:00:00Z"
            subprocess.run(
                ["git", "-C", root, "-c", "user.name=Version fixture", "-c", "user.email=fixture@example.invalid",
                 "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", *args],
                env={**os.environ, "GIT_COMMITTER_DATE": date, "GIT_AUTHOR_DATE": date},
                check=True, capture_output=True, text=True,
            )

        git("init", "--quiet")
        git("commit", "--allow-empty", "-m", "Before native Android")
        git("tag", "-a", "v1.0.3", "-m", "Fixture tag")
        os.makedirs(os.path.join(root, os.path.dirname(ANDROID_GRADLE)))
        tree = Tree(root)
        tree.write(ANDROID_GRADLE, "    versionCode = 3009\n")
        if "3009 (previous release v1.0.3: no native Android app)" not in android_code_summary(tree, "v1.0.4"):
            failures.append("Android versionCode rejected a release after a tag without the native app")

        git("add", ANDROID_GRADLE)
        git("commit", "-m", "Previous Android code", day=2)
        git("tag", "-a", "v1.0.4", "-m", "Fixture tag", day=2)
        tree.write(ANDROID_GRADLE, "    versionCode = 3010\n")
        git("add", ANDROID_GRADLE)
        git("commit", "-m", "Candidate Android code", day=3)
        git("tag", "-a", "v1.2.0-rc.1", "-m", "Fixture tag", day=3)
        tree.write(ANDROID_GRADLE, "    versionCode = 3020\n")
        if "3010 (previous release v1.0.4: 3009)" not in android_code_summary(Tree(root, "HEAD"), "v1.2.0-rc.1"):
            failures.append("Android versionCode ignored the selected commit or included the candidate tag")

        for code in (3010, 3009):
            tree.write(ANDROID_GRADLE, f"    versionCode = {code}\n")
            try:
                android_code_summary(tree, "v1.2.0")
                failures.append(f"Android versionCode accepted a stable build with non-increasing code {code}")
            except SystemExit as error:
                if f"versionCode {code} is not above 3010 in v1.2.0-rc.1" not in str(error):
                    failures.append(f"Android versionCode rejected {code} for the wrong reason: {error}")

        tree.write(ANDROID_GRADLE, "    versionCode = 3011\n")
        if "3011 (previous release v1.2.0-rc.1: 3010)" not in android_code_summary(tree, "v1.2.0"):
            failures.append("Android versionCode rejected an increasing stable build")

        tree.write(ANDROID_GRADLE, "")
        try:
            android_code_summary(tree, "v1.2.0")
            failures.append("Android versionCode accepted a candidate with no code")
        except SystemExit as error:
            if "No versionCode" not in str(error):
                failures.append(f"Android versionCode rejected a missing code for the wrong reason: {error}")

        git("tag", "v1.3.0-beta.1")
        git("tag", "v1.2.0-alpha.1")
        git("branch", "v1.2.0-rc.9")
        git("commit", "--allow-empty", "-m", "Stable candidate", day=4)
        git("commit", "--allow-empty", "-m", "After stable candidate", day=5)
        git("tag", "v1.2.0-rc.2")
        candidate = Tree(root, "HEAD^")

        def release(tag, **changes):
            return {"tag_name": tag, "prerelease": True, "draft": False, "published_at": "2026-01-03T12:00:00Z", **changes}

        ineligible = [
            release("v1.2.0-rc.1", draft=True),
            release("v1.2.0-rc.1", prerelease=False),
            release("v1.2.0-rc.1", published_at=None),
            release("v1.2.0-alpha.1"),
            release("v1.2.0-rc.2"),
            release("v1.2.0-rc.9"),
            release("v1.3.0-beta.1"),
        ]
        if published_prerelease(candidate, "v1.2.0", ineligible) is not None:
            failures.append("stable tag accepted an unpublished or unrelated prerelease")
        if published_prerelease(candidate, "v1.2.0", [*ineligible, release("v1.2.0-rc.1")]) != "v1.2.0-rc.1":
            failures.append("1.2.0 stable tag rejected a published RC in the candidate's history")
        if published_prerelease(candidate, "v1.3.0", [release("v1.3.0-beta.1")]) != "v1.3.0-beta.1":
            failures.append("1.3.0 stable tag rejected a published beta in the candidate's history")


def self_test():
    failures = []

    def fixture():
        root = tempfile.mkdtemp()
        for path, text in FIXTURE.items():
            os.makedirs(os.path.dirname(os.path.join(root, path)) or root, exist_ok=True)
            with open(os.path.join(root, path), "w", encoding="utf-8") as f:
                f.write(text)
        return root

    def expect(label, root, tag, want_ok, *, hosted_testflight=False):
        _version, errors = check(Tree(root), tag, hosted_testflight=hosted_testflight)
        if (not errors) != want_ok:
            failures.append(f"{label}: expected {'pass' if want_ok else 'failure'}, got {errors or 'pass'}")

    root = fixture()
    expect("consistent", root, None, True)
    expect("stable tag", root, "v0.3.0", True)
    expect("prerelease tag", root, "v0.3.0-rc.2", True)
    expect("tag of another version", root, "v1.0.0", False)
    expect("prerelease tag of another version", root, "v1.0.0-beta.1", False)
    expect("malformed tag", root, "1.0.0", False)
    expect("malformed suffix", root, "v0.3.0-preview.1", False)
    for version, hosted_ok in (("1.1.9", True), ("1.2.0", False), ("1.3.4", False), ("1.20.0", True)):
        candidate = fixture()
        set_version(Tree(candidate), version)
        expect(f"{version} ordinary validation", candidate, None, True)
        expect(f"{version} hosted branch", candidate, None, hosted_ok, hosted_testflight=True)
        expect(f"{version} hosted tag", candidate, f"v{version}-rc.1", hosted_ok, hosted_testflight=True)

    for path in FIXTURE:
        if path in ("apps/a/Cargo.toml", "crates/b/Cargo.toml"):
            continue
        drifted = fixture()
        with open(os.path.join(drifted, path), encoding="utf-8") as f:
            text = f.read()
        if path == "Cargo.toml":
            text = text.replace('version = "0.3.0"', 'version = "0.3.1"')
        elif path == "Cargo.lock":
            text = text.replace('name = "crate-b"\nversion = "0.3.0"', 'name = "crate-b"\nversion = "0.2.9"')
        else:
            text = text.replace("0.3.0", "0.3.1", 1)
        with open(os.path.join(drifted, path), "w", encoding="utf-8") as f:
            f.write(text)
        expect(f"drift in {path}", drifted, None, False)

    bumped = fixture()
    set_version(Tree(bumped), "1.0.0")
    expect("after set", bumped, "v1.0.0", True)
    expect("after set, old tag", bumped, "v0.3.0", False)
    with open(os.path.join(bumped, "Cargo.lock"), encoding="utf-8") as f:
        lock = f.read()
    if 'name = "dtor"\nversion = "0.3.0"' not in lock:
        failures.append("set changed a registry package that happens to share the version")
    with open(os.path.join(bumped, "apps/windows-native/src/AnixOps.Net.App/app.manifest"), encoding="utf-8") as f:
        if 'assemblyIdentity version="1.0.0.0"' not in f.read():
            failures.append("set did not write the four-part manifest version")
    with open(os.path.join(bumped, "Cargo.toml"), encoding="utf-8") as f:
        if 'serde = { version = "1.0.0" }' not in f.read():
            failures.append("set changed a dependency version in Cargo.toml")
    try:
        set_version(Tree(fixture()), "1.0.0-rc.1")
        failures.append("set accepted a prerelease version")
    except SystemExit:
        pass

    test_release_history(failures)

    for failure in failures:
        print(f"::error::self-test: {failure}")
    if failures:
        return 1
    print("version.py self-test: all cases pass")
    return 0


def main():
    if sys.argv[1:] == ["--self-test"]:
        sys.exit(self_test())
    root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True).stdout.strip()
    sys.exit(run(sys.argv[1:], root or os.getcwd()))


if __name__ == "__main__":
    main()

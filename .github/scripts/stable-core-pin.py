#!/usr/bin/env python3
"""Verify the published Core release paired with a Net release tag.

Rules: a final Net tag requires the published stable Core. A Net prerelease tag
requires either the published stable Core or, when Cargo.lock pins a Core
prerelease, a published Core prerelease of the same minor line whose base
version is newer than the required stable version.
"""

import argparse
import json
import re
import subprocess
import sys
import tomllib
from copy import deepcopy
from urllib.parse import urlsplit


CORE_REPO = "AnixOps/AnixOps-core"
CORE_URL = "https://github.com/AnixOps/networkcore_anixops"
CORE_REPO_PATHS = {"/anixops/anixops-core", "/anixops/networkcore_anixops"}
CORE_CRATES = {
    "config-core", "control-domain", "engine-embedded",
    "inbound-mixed", "node-import", "outbound-mesh", "platform-windows",
}
CORE_VERSIONS = {"1.2": "0.4.0", "1.3": "0.5.2", "1.4": "0.6.0"}
# Client lines whose stable Core line has no published stable release yet: their prerelease tags may pin a
# prerelease of the required Core version itself (client 1.4 release candidates pin Core v0.6.0-rc.N).
CORE_FIRST_RELEASE_LINES = {"1.4"}
# Patch releases that moved to a newer stable Core of the same line: (minor, first patch) -> Core version.
# Client 1.3.0 ships on Core 0.5.2; 1.3.1 and later ship on Core 0.5.3. Client 1.2.0 shipped on Core 0.4.0; 1.2.1 and later (the Windows/Linux 1.2.x releases) ship on Core 0.4.1. Client 1.4.0 shipped on Core 0.6.0; 1.4.1 ships on Core 0.6.1; 1.4.2 ships on Core 0.6.2; 1.4.3 and later ship on Core 0.6.3.
CORE_PATCH_VERSIONS = {("1.2", 1): "0.4.1", ("1.3", 1): "0.5.3", ("1.4", 1): "0.6.1", ("1.4", 2): "0.6.2", ("1.4", 3): "0.6.3"}
PAIRED_NET_TAG = re.compile(r"v(1\.[234])\.([0-9]+)(?:-(?:alpha|beta|rc)\.[1-9][0-9]*)?")
NET_PRERELEASE_TAG = re.compile(r"v(1\.[234])\.[0-9]+-(?:alpha|beta|rc)\.[1-9][0-9]*")
CORE_PRERELEASE = re.compile(r"([0-9]+)\.([0-9]+)\.([0-9]+)-(?:alpha|beta|rc)\.[1-9][0-9]*")
SHA = re.compile(r"[0-9a-f]{40}")


def required_core_version(net_tag):
    match = PAIRED_NET_TAG.fullmatch(net_tag)
    if not match:
        return None
    version = CORE_VERSIONS[match[1]]
    for (minor, first_patch), core in sorted(CORE_PATCH_VERSIONS.items()):
        if minor == match[1] and int(match[2]) >= first_patch:
            version = core
    return version


def core_prerelease_version(net_tag, lock, required):
    """Return the Core prerelease version pinned in Cargo.lock if this Net tag may use it, else None.

    Only Net prerelease tags qualify. The Core version must be a prerelease of the same
    major.minor line as the required stable Core with a strictly newer base version
    (X.Y.Z-rc.N < X.Y.Z, so a prerelease of the required version itself does not qualify), except for
    lines in CORE_FIRST_RELEASE_LINES, whose release candidates pin a prerelease of the required version.
    """
    tag_match = NET_PRERELEASE_TAG.fullmatch(net_tag)
    if not tag_match:
        return None
    versions = {pkg.get("version") for pkg in lock.get("package", [])
                if pkg.get("name") in CORE_CRATES and uses_core_repository(pkg.get("source", ""))}
    if len(versions) != 1:
        return None
    version = versions.pop()
    match = CORE_PRERELEASE.fullmatch(version) if isinstance(version, str) else None
    if not match:
        return None
    base = tuple(int(part) for part in match.groups())
    need = tuple(int(part) for part in required.split("."))
    # X.Y.Z-rc.N < X.Y.Z: only a line whose first stable release is still to come may pin its own prerelease.
    first_release = tag_match[1] in CORE_FIRST_RELEASE_LINES
    if base[:2] != need[:2] or base < need or (base == need and not first_release):
        return None
    return version


def api(path):
    result = subprocess.run(
        ["gh", "api", f"repos/{CORE_REPO}/{path}"],
        check=True, capture_output=True, text=True, timeout=30,
    )
    return json.loads(result.stdout)


def published_core_commit(version, get, prerelease=False):
    tag = f"v{version}"
    kind = "prerelease" if prerelease else "stable release"
    release = get(f"releases/tags/{tag}")
    published = release.get("published_at")
    if (release.get("tag_name") != tag or release.get("draft") is not False
            or release.get("prerelease") is not prerelease or not isinstance(published, str) or not published):
        raise ValueError(f"Core {tag} must be a published {kind}")

    ref = get(f"git/ref/tags/{tag}")
    if ref.get("ref") != f"refs/tags/{tag}":
        raise ValueError(f"Core {tag} did not resolve to its canonical tag ref")
    obj = ref["object"]
    seen = set()
    while True:
        sha = obj["sha"]
        if not SHA.fullmatch(sha) or sha in seen:
            raise ValueError(f"Core {tag} has an invalid Git object SHA or tag chain")
        if obj["type"] == "commit":
            return sha
        if obj["type"] != "tag":
            raise ValueError(f"Core {tag} must resolve to a commit")
        seen.add(sha)
        annotated = get(f"git/tags/{sha}")
        if annotated.get("sha") != sha:
            raise ValueError(f"Core {tag} returned a different annotated tag object")
        obj = annotated["object"]


def uses_core_repository(source):
    url = urlsplit(source.removeprefix("git+"))
    path = url.path.lower().rstrip("/").removesuffix(".git")
    return url.hostname == "github.com" and path in CORE_REPO_PATHS


def check_cargo(manifest, lock, version, sha):
    deps = manifest["workspace"]["dependencies"]
    core_deps = {
        name for name, dep in deps.items()
        if isinstance(dep, dict) and uses_core_repository(dep.get("git", ""))
    }
    if core_deps != CORE_CRATES:
        raise ValueError("Cargo.toml must declare the seven Core workspace dependencies")
    for name in sorted(CORE_CRATES):
        dep = deps[name]
        if (dep.get("git") != CORE_URL or dep.get("rev") != sha
                or dep.get("package", name) != name or {"branch", "tag", "path"} & dep.keys()):
            raise ValueError(f"Cargo.toml dependency {name} must pin {CORE_URL} at {sha}")

    expected_source = f"git+{CORE_URL}?rev={sha}#{sha}"
    direct_crates = set()
    for pkg in lock["package"]:
        source = pkg.get("source", "")
        if not uses_core_repository(source):
            continue
        name = pkg["name"]
        if source != expected_source:
            raise ValueError(f"Cargo.lock package {name} must resolve Core at {sha}")
        if name in CORE_CRATES:
            if pkg["version"] != version or name in direct_crates:
                raise ValueError(f"Cargo.lock must contain one Core {name} at version {version}")
            direct_crates.add(name)
    if direct_crates != CORE_CRATES:
        missing = ", ".join(sorted(CORE_CRATES - direct_crates))
        raise ValueError(f"Cargo.lock is missing direct Core packages: {missing}")


def read_toml(rev, path):
    result = subprocess.run(
        ["git", "show", f"{rev}:{path}"],
        check=True, capture_output=True, text=True, timeout=30,
    )
    return tomllib.loads(result.stdout)


def self_test():
    def reject(check, message):
        try:
            check()
        except ValueError as error:
            if message not in str(error):
                raise AssertionError(f"expected {message!r}, got {error}") from error
        else:
            raise AssertionError(f"expected rejection containing {message!r}")

    assert required_core_version("v1.2.0") == "0.4.0"
    assert required_core_version("v1.3.19") == "0.5.3"
    assert required_core_version("v1.2.0-beta.1") == "0.4.0"
    assert required_core_version("v1.2.1") == "0.4.1"
    assert required_core_version("v1.2.1-rc.1") == "0.4.1"
    assert required_core_version("v1.2.10") == "0.4.1"
    assert required_core_version("v1.3.0-rc.1") == "0.5.2"
    assert required_core_version("v1.3.0") == "0.5.2"
    assert required_core_version("v1.3.1") == "0.5.3"
    assert required_core_version("v1.3.1-rc.2") == "0.5.3"
    assert required_core_version("v1.3.10") == "0.5.3"
    assert required_core_version("v1.4.0") == "0.6.0"
    assert required_core_version("v1.4.1") == "0.6.1"
    assert required_core_version("v1.4.2-rc.1") == "0.6.2"
    assert required_core_version("v1.4.2") == "0.6.2"
    assert required_core_version("v1.4.3") == "0.6.3"
    assert required_core_version("v1.4.10") == "0.6.3"
    assert required_core_version("v1.4.0-rc.1") == "0.6.0"
    assert required_core_version("v1.4.0-beta.2") == "0.6.0"
    for tag in ("v1.0.4", "v1.2.0-rc.0", "v1.4.0-rc.0", "v1.5.0", "v1.4", "v2.4.0"):
        assert required_core_version(tag) is None

    version = "0.4.0"
    sha, tag_sha, stale = "a" * 40, "b" * 40, "c" * 40
    release_path = "releases/tags/v0.4.0"
    ref_path = "git/ref/tags/v0.4.0"
    responses = {
        release_path: {
            "tag_name": "v0.4.0", "draft": False, "prerelease": False,
            "published_at": "2026-01-01T00:00:00Z", "target_commitish": "main",
        },
        ref_path: {"ref": "refs/tags/v0.4.0", "object": {"type": "tag", "sha": tag_sha}},
        f"git/tags/{tag_sha}": {"sha": tag_sha, "object": {"type": "commit", "sha": sha}},
    }
    assert published_core_commit(version, responses.__getitem__) == sha
    responses[ref_path]["object"] = {"type": "commit", "sha": sha}
    assert published_core_commit(version, responses.__getitem__) == sha
    responses[ref_path]["object"]["type"] = "tree"
    reject(lambda: published_core_commit(version, responses.__getitem__), "resolve to a commit")
    responses[ref_path]["object"]["type"] = "commit"
    candidate = deepcopy(responses)
    candidate[ref_path]["ref"] = "refs/tags/v0.4.0-rc.1"
    reject(lambda: published_core_commit(version, candidate.__getitem__), "canonical tag ref")
    for key, invalid in (("draft", True), ("prerelease", True), ("published_at", None),
                         ("tag_name", "v0.4.0-rc.1")):
        candidate = deepcopy(responses)
        candidate[release_path][key] = invalid
        reject(lambda: published_core_commit(version, candidate.__getitem__), "published stable release")

    manifest = {"workspace": {"dependencies": {
        name: {"git": CORE_URL, "rev": sha} for name in sorted(CORE_CRATES)
    }}}
    lock = {"package": [
        {"name": name, "version": version, "source": f"git+{CORE_URL}?rev={sha}#{sha}"}
        for name in [*sorted(CORE_CRATES), "transitive-core"]
    ]}
    check_cargo(manifest, lock, version, sha)
    reject(lambda: check_cargo(manifest, lock, version, stale), "Cargo.toml dependency")
    candidate = deepcopy(manifest)
    candidate["workspace"]["dependencies"]["config-core"]["rev"] = stale
    reject(lambda: check_cargo(candidate, lock, version, sha), "Cargo.toml dependency config-core")
    candidate = deepcopy(lock)
    candidate["package"][-1]["source"] = f"git+{CORE_URL}?rev={sha}#{stale}"
    reject(lambda: check_cargo(manifest, candidate, version, sha), "package transitive-core")
    candidate["package"][-1]["source"] = f"git+{CORE_URL}.git?rev={sha}#{sha}"
    reject(lambda: check_cargo(manifest, candidate, version, sha), "package transitive-core")
    candidate["package"][-1]["source"] = f"git+https://github.com/{CORE_REPO}?rev={stale}#{stale}"
    reject(lambda: check_cargo(manifest, candidate, version, sha), "package transitive-core")
    candidate = deepcopy(lock)
    candidate["package"][0]["version"] = "0.4.0-rc.1"
    reject(lambda: check_cargo(manifest, candidate, version, sha), "Core config-core at version 0.4.0")
    candidate = deepcopy(lock)
    candidate["package"].pop(0)
    reject(lambda: check_cargo(manifest, candidate, version, sha), "missing direct Core packages")

    # Prerelease rule: Net prerelease tags may pin a newer same-line Core prerelease.
    def lock_at(core_version):
        return {"package": [
            {"name": name, "version": core_version, "source": f"git+{CORE_URL}?rev={sha}#{sha}"}
            for name in sorted(CORE_CRATES)
        ]}

    required = "0.5.1"
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.5.2-rc.1"), required) == "0.5.2-rc.1"
    assert core_prerelease_version("v1.3.2-beta.3", lock_at("0.5.10-alpha.2"), required) == "0.5.10-alpha.2"
    # rc tag + stable Core: unchanged stable path
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.5.1"), required) is None
    # rc tag + lower Core rc (0.5.1-rc.1 < 0.5.1), or an older line
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.5.1-rc.1"), required) is None
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.5.0-rc.1"), required) is None
    # other minor line
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.6.0-rc.1"), required) is None
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.4.2-rc.1"), required) is None
    # final Net tag never uses a Core prerelease
    assert core_prerelease_version("v1.3.0", lock_at("0.5.2-rc.1"), required) is None
    # mixed or unrecognised Core versions
    mixed = lock_at("0.5.2-rc.1")
    mixed["package"][0]["version"] = "0.5.2-rc.2"
    assert core_prerelease_version("v1.3.0-rc.1", mixed, required) is None
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.5.2-rc.1+build"), required) is None

    # Client 1.4: release candidates may pin a Core v0.6.0 prerelease; the final tag needs the stable Core.
    required = "0.6.0"
    assert required_core_version("v1.4.0-rc.1") == required
    assert core_prerelease_version("v1.4.0-rc.1", lock_at("0.6.0-rc.1"), required) == "0.6.0-rc.1"
    assert core_prerelease_version("v1.4.0-rc.2", lock_at("0.6.0-rc.3"), required) == "0.6.0-rc.3"
    assert core_prerelease_version("v1.4.1-rc.1", lock_at("0.6.1-rc.1"), required) == "0.6.1-rc.1"
    # the final tag never uses a Core prerelease; a stable Core takes the stable path
    assert core_prerelease_version("v1.4.0", lock_at("0.6.0-rc.1"), required) is None
    assert core_prerelease_version("v1.4.0-rc.1", lock_at("0.6.0"), required) is None
    # a Core prerelease older than the required line, or on another line, is rejected
    assert core_prerelease_version("v1.4.0-rc.1", lock_at("0.5.9-rc.1"), required) is None
    assert core_prerelease_version("v1.4.0-rc.1", lock_at("0.7.0-rc.1"), required) is None
    # earlier lines keep the strict rule: a prerelease of the required version itself is still rejected
    assert core_prerelease_version("v1.3.0-rc.1", lock_at("0.5.2-rc.1"), "0.5.2") is None
    pre_version = "0.5.2-rc.1"
    pre_release = "releases/tags/v0.5.2-rc.1"
    pre_ref = "git/ref/tags/v0.5.2-rc.1"
    pre_responses = {
        pre_release: {
            "tag_name": "v0.5.2-rc.1", "draft": False, "prerelease": True,
            "published_at": "2026-01-01T00:00:00Z",
        },
        pre_ref: {"ref": "refs/tags/v0.5.2-rc.1", "object": {"type": "tag", "sha": tag_sha}},
        f"git/tags/{tag_sha}": {"sha": tag_sha, "object": {"type": "commit", "sha": sha}},
    }
    assert published_core_commit(pre_version, pre_responses.__getitem__, prerelease=True) == sha
    check_cargo(manifest, lock_at(pre_version), pre_version, sha)
    # Core v0.6.0 rc: same prerelease checks (published, prerelease flag, tagged commit pinned)
    rc6 = deepcopy(pre_responses)
    rc6["releases/tags/v0.6.0-rc.1"] = {**pre_responses[pre_release], "tag_name": "v0.6.0-rc.1"}
    rc6["git/ref/tags/v0.6.0-rc.1"] = {**pre_responses[pre_ref], "ref": "refs/tags/v0.6.0-rc.1"}
    assert published_core_commit("0.6.0-rc.1", rc6.__getitem__, prerelease=True) == sha
    check_cargo(manifest, lock_at("0.6.0-rc.1"), "0.6.0-rc.1", sha)
    reject(lambda: published_core_commit("0.6.0-rc.1", rc6.__getitem__), "published stable release")
    # a Core prerelease is not accepted by the stable (final tag) rule
    reject(lambda: published_core_commit(pre_version, pre_responses.__getitem__), "published stable release")
    # a stable release is not accepted by the prerelease rule
    stable_as_pre = deepcopy(pre_responses)
    stable_as_pre[pre_release]["prerelease"] = False
    reject(lambda: published_core_commit(pre_version, stable_as_pre.__getitem__, prerelease=True),
           "published prerelease")
    for key, invalid in (("draft", True), ("published_at", None), ("tag_name", "v0.5.2-rc.2")):
        candidate = deepcopy(pre_responses)
        candidate[pre_release][key] = invalid
        reject(lambda: published_core_commit(pre_version, candidate.__getitem__, prerelease=True),
               "published prerelease")
    candidate = deepcopy(pre_responses)
    candidate[pre_ref]["ref"] = "refs/tags/v0.5.2-rc.2"
    reject(lambda: published_core_commit(pre_version, candidate.__getitem__, prerelease=True),
           "canonical tag ref")
    # the pinned rev must be the tagged commit
    reject(lambda: check_cargo(manifest, lock_at(pre_version), pre_version, stale), "Cargo.toml dependency")
    print("Core pin fixtures passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="Net release tag")
    parser.add_argument("--rev", default="HEAD", help="Net candidate commit")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.tag:
        parser.error("--tag is required")
    version = required_core_version(args.tag)
    if version is None:
        return 0
    rule = "stable"
    try:
        manifest, lock = read_toml(args.rev, "Cargo.toml"), read_toml(args.rev, "Cargo.lock")
        pre_version = core_prerelease_version(args.tag, lock, version)
        if pre_version:
            rule, version = "prerelease", pre_version
        sha = published_core_commit(version, api, prerelease=rule == "prerelease")
        check_cargo(manifest, lock, version, sha)
    except subprocess.CalledProcessError as error:
        detail = error.stderr.strip() if error.stderr else str(error)
        print(f"::error::{args.tag} ({rule} Core rule) requires published Core v{version}: {detail}", file=sys.stderr)
        return 1
    except (ValueError, KeyError, TypeError, OSError, subprocess.TimeoutExpired) as error:
        print(f"::error::{args.tag} ({rule} Core rule) requires published Core v{version}: {error}", file=sys.stderr)
        return 1
    print(f"{args.tag} pins published Core v{version} at {sha} ({rule} Core rule)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

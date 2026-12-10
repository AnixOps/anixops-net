#!/usr/bin/env python3
"""Module dependency direction (docs/MAINTAINERS.md rule 2).

1. Cargo: for every manifest of a module that has a row in docs/MAINTAINERS.md, each internal dependency (a path
   crate of this repository, or a kernel crate from the root `[workspace.dependencies]`) named in `[dependencies]`,
   `[build-dependencies]` and the same tables under `[target.*]` must be a backticked name in the row's 「允许依赖」
   column. Dev-dependencies are not part of the column and not checked. A manifest whose module has no row fails.
2. Platform apps: a source file under `apps/<a>/` may not name a path into another platform's directory
   (`apps/<b>/...`, or a relative path that climbs to it). The platforms are the groups of `[[platform]]` in
   .github/code-limits.toml (the Linux window and daemon are one platform, so are the Windows app and service).
   Existing cases are recorded as `[[cross_platform]]` with a reason; an entry whose reference is gone must be
   removed, and the shared design source (`cross_platform_shared`) may be named from anywhere.

A failure tells the author to update the MAINTAINERS row first. `--self-test` checks the rules on samples first.
"""
import os
import re
import sys
import tomllib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import code_limits as cl  # noqa: E402

TABLE = "docs/MAINTAINERS.md"
DEP_TABLES = ("dependencies", "build-dependencies")
HINT = f"请先在 {TABLE} 对应行的「允许依赖」补上并说明原因（规则 2），再改 Cargo.toml；两处在同一个 PR 里合入"


def allowed_by_dir(text: str) -> dict:
    """Module directory -> set of names in the row's 允许依赖 column (the fourth cell)."""
    rows = {}
    for line in text.splitlines():
        if not line.startswith("| `"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 4:
            continue
        names = set(re.findall(r"`([^`]+)`", cells[3]))
        for token in re.findall(r"`([^`]+)`", cells[0]):
            rows[token[:-3] if token.endswith("/**") else token] = names
    return rows


def dependency_tables(manifest: dict):
    """Yields (table label, {name: spec}) for the non-dev dependency tables, target-specific ones included."""
    for key in DEP_TABLES:
        yield key, manifest.get(key, {})
    for target, tables in manifest.get("target", {}).items():
        for key in DEP_TABLES:
            yield f"target.{target}.{key}", tables.get(key, {})


def internal_deps(manifest: dict, workspace_names: set, package_of_path) -> list:
    """(table label, crate name) of each internal dependency of one manifest."""
    found = []
    for label, table in dependency_tables(manifest):
        for key, spec in table.items():
            if not isinstance(spec, dict):
                continue
            if "path" in spec:
                found.append((label, package_of_path(spec["path"], spec.get("package", key))))
            elif spec.get("workspace") and key in workspace_names:
                found.append((label, key))
    return found


def check_cargo(manifests: dict, rows: dict, workspace_names: set, package_of) -> list:
    """manifests: directory -> parsed Cargo.toml. package_of(dir, relative path, fallback) -> package name."""
    errors = []
    for directory, manifest in sorted(manifests.items()):
        if directory not in rows:
            errors.append(f"{directory}/Cargo.toml: 模块 {directory} 在 {TABLE} 没有行；请先新增一行（规则 4）")
            continue
        allowed = rows[directory]
        for label, name in internal_deps(manifest, workspace_names, lambda rel, fallback, d=directory: package_of(d, rel, fallback)):
            if name not in allowed:
                errors.append(f"{directory}/Cargo.toml: [{label}] 依赖 {name}，不在 {TABLE} 该行的「允许依赖」里；{HINT}")
    return errors


PLATFORM_REF = re.compile(r"(?:apps/|(?:\.\./)+)([A-Za-z0-9_-]+)/")


def foreign_references(path: str, text: str, platform_of: dict, shared: list) -> dict:
    """Foreign platform directory -> first line number naming it, for one file under apps/<a>/."""
    own = platform_of.get(path.split("/")[1])
    found = {}
    for number, line in enumerate(text.splitlines(), 1):
        for match in PLATFORM_REF.finditer(line):
            target = match.group(1)
            if target not in platform_of or platform_of[target] == own:
                continue
            full = "apps/" + target + "/"
            rest = line[match.end():]
            if any(s.startswith(full) and (full + rest).startswith(s) for s in shared):
                continue
            found.setdefault("apps/" + target, number)
    return found


def check_platforms(references: dict, exceptions: list) -> list:
    """references: path -> {foreign dir: line}. exceptions: [[cross_platform]] entries."""
    errors = []
    allowed = {}
    for entry in exceptions:
        if not entry.get("reason"):
            errors.append(f"{cl.CONFIG}: 例外 {entry.get('path')} -> {entry.get('target')} 缺少 reason")
        allowed[(entry["path"], entry["target"])] = entry
    seen = set()
    for path, found in sorted(references.items()):
        for target, line in sorted(found.items()):
            seen.add((path, target))
            if (path, target) not in allowed:
                errors.append(
                    f"{path}:{line}: 引用了另一个平台的目录 {target}/；各平台的实现互相独立（docs/MAINTAINERS.md 规则 1），"
                    f"共享的东西放到 crates/ 的共享层，确需引用时在 {cl.CONFIG} 的 [[cross_platform]] 登记并写明理由"
                )
    for pair in sorted(set(allowed) - seen):
        errors.append(f"{pair[0]}: 已不再引用 {pair[1]}/，请从 {cl.CONFIG} 的 [[cross_platform]] 移除该例外")
    return errors


def self_test() -> int:
    text = "\n".join([
        "| 路径 | 用途 | 对外接口 | 允许依赖 | CI | 负责人 | 评审 |",
        "| --- | --- | --- | --- | --- | --- | --- |",
        "| `crates/a/**` | x | y | `b`；内核 crate：`config-core` | ci | o | r |",
        "| `crates/b/**` | x | y | 无本仓库模块 | ci | o | r |",
        "| `apps/x/rust/**` | x | y | `a` | ci | o | r |",
    ])
    rows = allowed_by_dir(text)
    cases = [("rows parse the fourth column", rows["crates/a"] == {"b", "config-core"} and rows["crates/b"] == set())]
    kernel = {"config-core", "engine-embedded"}

    def package_of(directory, rel, fallback):
        return os.path.basename(os.path.normpath(os.path.join(directory, rel))) or fallback

    def run(manifests):
        return check_cargo(manifests, rows, kernel, package_of)

    ok = {"crates/a": {"dependencies": {"b": {"path": "../b"}, "serde": "1", "config-core": {"workspace": True}}}}
    cases.append(("listed internal dependencies pass", run(ok) == []))
    bad_path = {"crates/b": {"dependencies": {"a": {"path": "../a"}}}}
    cases.append(("unlisted path dependency fails", len(run(bad_path)) == 1 and "[dependencies]" in run(bad_path)[0]))
    bad_kernel = {"crates/a": {"dependencies": {"engine-embedded": {"workspace": True}}}}
    cases.append(("unlisted kernel crate fails", len(run(bad_kernel)) == 1))
    target = {"crates/b": {"target": {"cfg(windows)": {"build-dependencies": {"a": {"path": "../a"}}}}}}
    cases.append(("target-specific build dependency is checked", len(run(target)) == 1 and "target.cfg(windows).build-dependencies" in run(target)[0]))
    dev = {"crates/b": {"dev-dependencies": {"a": {"path": "../a"}}}}
    cases.append(("dev-dependencies are not part of the column", run(dev) == []))
    third = {"crates/b": {"dependencies": {"serde": {"version": "1"}, "ws": {"workspace": True}}}}
    cases.append(("third-party and unknown workspace names are not internal", run(third) == []))
    cases.append(("module without a row fails", len(run({"crates/new": {}})) == 1))
    cases.append(("the error names the row to update", "允许依赖" in run(bad_path)[0]))

    platform_of = {"android-native": "android", "ios": "ios", "linux-native": "linux", "linux-daemon": "linux", "windows-native": "win"}
    shared = ["apps/ios/Design/"]
    refs = lambda path, text: foreign_references(path, text, platform_of, shared)
    cases += [
        ("same platform group is fine", refs("apps/linux-native/a.rs", "// see apps/linux-daemon/x") == {}),
        ("another platform is reported with its line", refs("apps/linux-native/a.rs", "x\n// apps/windows-native/y") == {"apps/windows-native": 2}),
        ("relative path that climbs to another platform", refs("apps/linux-native/src/a.rs", 'include_str!("../../../windows-native/s.cs")') == {"apps/windows-native": 1}),
        ("shared design source may be named", refs("apps/android-native/a.kt", "from apps/ios/Design/tokens.json") == {}),
        ("other paths of that platform may not", refs("apps/android-native/a.kt", "apps/ios/Sources/x") == {"apps/ios": 1}),
        ("unknown directories are ignored", refs("apps/linux-native/a.rs", "apps/other/x ../../crates/y/") == {}),
    ]
    exceptions = [{"path": "apps/linux-native/a.rs", "target": "apps/windows-native", "reason": "r"},
                  {"path": "apps/linux-native/old.rs", "target": "apps/windows-native", "reason": "r"}]
    errors = check_platforms({"apps/linux-native/a.rs": {"apps/windows-native": 3}, "apps/ios/b.swift": {"apps/linux-native": 4}}, exceptions)
    joined = "\n".join(errors)
    cases += [
        ("recorded reference passes", "a.rs" not in joined),
        ("new reference fails", "apps/ios/b.swift:4" in joined),
        ("stale exception fails", "old.rs" in joined),
        ("exception without a reason fails", any("reason" in e for e in check_platforms({}, [{"path": "p", "target": "t"}]))),
    ]
    failed = [name for name, ok_ in cases if not ok_]
    for name in failed:
        print(f"self-test '{name}': failed")
    if failed:
        return 1
    print(f"self-test: {len(cases)} cases pass")
    return 0


def load_manifests():
    manifests = {}
    for path in cl.tracked_files():
        if path.endswith("/Cargo.toml"):
            with open(path, "rb") as handle:
                manifests[path[: -len("/Cargo.toml")]] = tomllib.load(handle)
    return manifests


def main() -> int:
    config = cl.load_config()
    manifests = load_manifests()
    with open("Cargo.toml", "rb") as handle:
        workspace_names = set(tomllib.load(handle).get("workspace", {}).get("dependencies", {}))
    with open(TABLE, encoding="utf-8") as handle:
        rows = allowed_by_dir(handle.read())

    def package_of(directory, rel, fallback):
        target = os.path.normpath(os.path.join(directory, rel))
        return manifests.get(target, {}).get("package", {}).get("name", fallback)

    errors = check_cargo(manifests, rows, workspace_names, package_of)

    platform_of = {d.removeprefix("apps/"): p["name"] for p in config["platform"] for d in p["dirs"]}
    shared = config["cross_platform_shared"]
    extensions = set(config["source"]["extensions"]) | set(config["cross_platform_extra_extensions"])
    references = {}
    for path in cl.tracked_files():
        if not path.startswith("apps/") or cl.extension(path) not in extensions or cl.exclusion(path, config):
            continue
        data = cl.read_bytes(path)
        if data is None or cl.has_generated_header(data):
            continue
        found = foreign_references(path, data.decode("utf-8", errors="replace"), platform_of, shared)
        if found:
            references[path] = found
    errors += check_platforms(references, config.get("cross_platform", []))

    for line in errors:
        print(f"::error file={TABLE}::{line}")
    if errors:
        return 1
    print(f"{len(manifests)} 个 Cargo 模块的内部依赖均在「允许依赖」内；跨平台引用 {len(references)} 个文件，均已登记")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv[1:] else main())

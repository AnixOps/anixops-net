#!/usr/bin/env python3
"""Every direct third-party dependency has a row in docs/dependency-register.md.

The register is a table: 生态, 名称, 使用方, 许可证, 理由. The direct dependencies are read from
  - cargo: every Cargo.toml (`[dependencies]`, `[build-dependencies]`, `[dev-dependencies]`, the target tables and the
    root `[workspace.dependencies]`), except path crates and the kernel crates pinned from AnixOps/networkcore_anixops;
  - gradle: `[libraries]` and `[plugins]` of gradle/libs.versions.toml, and coordinates and plugin ids written as
    literals in *.gradle.kts;
  - nuget: `PackageReference` in *.csproj and *.props;
  - swift: `.package(url:)` in Package.swift, `url:` under `packages:` in project.yml, `repositoryURL` in project.pbxproj;
  - npm: package.json dependency tables.
A dependency without a row fails: add the row with the licence and the reason it is needed. A row's licence may be
`待补` only together with a reason that starts with `既有依赖` (the dependencies that came before this check). A row
for a dependency that is gone is only a warning. Licence and advisory checks of the Rust crates stay with cargo-deny.

`--print-missing` prints draft rows for the dependencies without one. `--self-test` checks the rules on samples first.
"""
import json
import os
import re
import sys
import tomllib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import code_limits as cl  # noqa: E402

REGISTER = "docs/dependency-register.md"
ECOSYSTEMS = ("cargo", "gradle", "nuget", "swift", "npm")
KERNEL_URL = "github.com/AnixOps/networkcore_anixops"
EXISTING = "既有依赖"
PENDING = "待补"


def cargo_deps(manifest: dict, workspace: dict) -> list:
    """Third-party crate names a manifest declares directly (kernel git crates and path crates left out)."""
    found = []
    tables = []
    for key in ("dependencies", "build-dependencies", "dev-dependencies"):
        tables.append(manifest.get(key, {}))
    for target in manifest.get("target", {}).values():
        for key in ("dependencies", "build-dependencies", "dev-dependencies"):
            tables.append(target.get(key, {}))
    tables.append(manifest.get("workspace", {}).get("dependencies", {}))
    for table in tables:
        for key, spec in table.items():
            if isinstance(spec, dict):
                if "path" in spec:
                    continue
                if KERNEL_URL in spec.get("git", ""):
                    continue
                if spec.get("workspace"):
                    base = workspace.get(key)
                    if not isinstance(base, dict):
                        found.append(key)
                        continue
                    if "path" in base or KERNEL_URL in base.get("git", ""):
                        continue
                    found.append(base.get("package", key))
                    continue
                found.append(spec.get("package", key))
            else:
                found.append(key)
    return found


def gradle_catalog(text: str) -> list:
    data = tomllib.loads(text)
    names = []
    for spec in data.get("libraries", {}).values():
        if isinstance(spec, str):
            names.append(spec.rsplit(":", 1)[0])
        elif "module" in spec:
            names.append(spec["module"])
        elif "group" in spec:
            names.append(f"{spec['group']}:{spec['name']}")
    names += [spec["id"] if isinstance(spec, dict) else spec.split(":")[0] for spec in data.get("plugins", {}).values()]
    return names


GRADLE_COORDINATE = re.compile(
    r"""\b(?:implementation|api|compileOnly|runtimeOnly|testImplementation|testRuntimeOnly|androidTestImplementation|"""
    r"""debugImplementation|releaseImplementation|kapt|ksp|classpath)\(\s*"([^":\s]+:[^":\s]+)(?::[^"]*)?"\s*\)"""
)
GRADLE_PLUGIN = re.compile(r"""^\s*id\(\s*"([^"]+)"\s*\)""", re.MULTILINE)
GRADLE_KOTLIN_PLUGIN = re.compile(r"""^\s*kotlin\(\s*"([^"]+)"\s*\)""", re.MULTILINE)


def gradle_literals(text: str) -> list:
    names = GRADLE_COORDINATE.findall(text) + GRADLE_PLUGIN.findall(text)
    names += ["org.jetbrains.kotlin." + n for n in GRADLE_KOTLIN_PLUGIN.findall(text)]
    return names


def nuget_refs(text: str) -> list:
    return re.findall(r"""<PackageReference\s+(?:Include|Update)\s*=\s*"([^"]+)\"""", text)


def repo_name(url: str) -> str:
    return url.rstrip("/").removesuffix(".git").rsplit("/", 1)[-1]


def swift_refs(text: str, kind: str) -> list:
    if kind == "package":
        return [repo_name(u) for u in re.findall(r"""\.package\(\s*url:\s*"([^"]+)\"""", text)]
    if kind == "project":
        body = re.search(r"^packages:\s*\n((?:[ \t]+.*\n|\n)*)", text, re.MULTILINE)
        return [repo_name(u) for u in re.findall(r"^\s+url:\s*(\S+)", body.group(1), re.MULTILINE)] if body else []
    return [repo_name(u) for u in re.findall(r"""repositoryURL = "([^"]+)\"""", text)]


def npm_refs(text: str) -> list:
    data = json.loads(text)
    names = []
    for key in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies"):
        for name, spec in data.get(key, {}).items():
            if not str(spec).startswith(("workspace:", "file:", "link:")):
                names.append(name)
    return names


def declared(files: dict) -> dict:
    """(ecosystem, lower-cased name) -> (display name, sorted modules using it) from path -> text."""
    found = {}

    def add(ecosystem, name, path):
        entry = found.setdefault((ecosystem, name.lower()), [name, set()])
        module = path.rsplit("/", 1)[0] if "/" in path else "."
        entry[1].add(module.removesuffix("/gradle"))

    workspace = {}
    if "Cargo.toml" in files:
        workspace = tomllib.loads(files["Cargo.toml"]).get("workspace", {}).get("dependencies", {})
    for path, text in files.items():
        base = path.rsplit("/", 1)[-1]
        if base == "Cargo.toml":
            for name in cargo_deps(tomllib.loads(text), workspace):
                add("cargo", name, path)
        elif base == "libs.versions.toml":
            for name in gradle_catalog(text):
                add("gradle", name, path)
        elif base.endswith(".gradle.kts"):
            for name in gradle_literals(text):
                add("gradle", name, path)
        elif base.endswith((".csproj", ".props")):
            for name in nuget_refs(text):
                add("nuget", name, path)
        elif base == "Package.swift":
            for name in swift_refs(text, "package"):
                add("swift", name, path)
        elif base == "project.yml":
            for name in swift_refs(text, "project"):
                add("swift", name, path)
        elif base == "project.pbxproj":
            for name in swift_refs(text, "pbx"):
                add("swift", name, path)
        elif base == "package.json":
            for name in npm_refs(text):
                add("npm", name, path)
    return found


def parse_register(text: str):
    """Returns (rows, errors); rows: (ecosystem, lower-cased name) -> cells."""
    rows, errors = {}, []
    for number, line in enumerate(text.splitlines(), 1):
        if not line.startswith("|"):
            continue
        cells = [c.strip().strip("`").strip() for c in line.strip().strip("|").split("|")]
        if len(cells) != 5 or cells[0] not in ECOSYSTEMS:
            continue
        ecosystem, name, used, licence, reason = cells
        if not (name and used and licence and reason):
            errors.append(f"{REGISTER}:{number}: {ecosystem} {name} 的行有空格子；五列都要填（许可证和理由不得为空）")
        elif PENDING in licence and not reason.startswith(EXISTING):
            errors.append(f"{REGISTER}:{number}: {name} 的许可证写了「{PENDING}」；新引入的依赖必须写明许可证（既有依赖才可待补）")
        key = (ecosystem, name.lower())
        if key in rows:
            errors.append(f"{REGISTER}:{number}: {ecosystem} {name} 重复登记")
        rows[key] = cells
    return rows, errors


def evaluate(found: dict, register_text: str):
    rows, errors = parse_register(register_text)
    warnings = []
    for key in sorted(found):
        if key not in rows:
            name, users = found[key]
            errors.append(
                f"{key[0]} 依赖 {name}（{', '.join(sorted(users))}）在 {REGISTER} 没有行；新增直接依赖须在同一个 PR 里"
                f"补一行，写明许可证和引入理由（Rust 的许可证与安全公告另由 cargo-deny 检查）"
            )
    for key in sorted(set(rows) - set(found)):
        warnings.append(f"{REGISTER}: 登记了 {key[0]} 依赖 {rows[key][1]}，但仓库里已没有声明；请删除这一行")
    return errors, warnings


def self_test() -> int:
    register = "\n".join([
        "| 生态 | 名称 | 使用方 | 许可证 | 理由 |", "| --- | --- | --- | --- | --- |",
        "| cargo | serde | crates/a | MIT OR Apache-2.0 | 序列化 |",
        "| cargo | libadwaita | apps/x | 待补 | 既有依赖（2026-12-09 前引入） |",
        "| nuget | xunit | tests | Apache-2.0 | 测试框架 |",
        "| gradle | org.jetbrains.kotlin.plugin.serialization | apps/y | Apache-2.0 | 插件 |",
        "| cargo | gone | crates/z | MIT | 已删除 |",
    ])
    root = '[workspace.dependencies]\nconfig-core = { git = "https://github.com/AnixOps/networkcore_anixops", rev = "x" }\nrand = "0.8"\n'
    crate = (
        '[dependencies]\nserde = { version = "1", features = ["derive"] }\ninternal = { path = "../internal" }\n'
        'config-core = { workspace = true }\nrand = { workspace = true }\nadw = { package = "libadwaita", version = "0.9" }\n'
        '[target.\'cfg(windows)\'.dependencies]\nwindows-sys = "0.61"\n[dev-dependencies]\ntempfile = "3"\n'
    )
    files = {
        "Cargo.toml": root, "crates/a/Cargo.toml": crate,
        "apps/android/gradle/libs.versions.toml": '[libraries]\njunit = { module = "junit:junit", version.ref = "j" }\n'
                                                   'x = { group = "g", name = "n" }\n[plugins]\nk = { id = "org.k", version = "1" }\n',
        "apps/android/app/build.gradle.kts": 'plugins {\n    id("com.a.b")\n    kotlin("android")\n    alias(libs.plugins.k)\n}\n'
                                              'dependencies {\n    implementation("com.x:y:1.0")\n    implementation(libs.junit)\n    implementation(project(":core"))\n}\n',
        "apps/win/a.csproj": '<ItemGroup><PackageReference Include="xunit" Version="2" /><ProjectReference Include="..\\b.csproj" /></ItemGroup>',
        "apps/ios/Package.swift": '.package(url: "https://github.com/a/Alamofire.git", from: "5.0.0"), .package(path: "../x")',
        "apps/ios/project.yml": "name: X\npackages:\n  Local:\n    path: .\n  Remote:\n    url: https://github.com/b/Kingfisher\n    from: 7\nsettings:\n  url: nope\n",
        "web/package.json": '{"dependencies": {"left-pad": "1", "mine": "workspace:*"}, "devDependencies": {"vite": "5"}}',
    }
    found = declared(files)
    names = {k for k in found}
    cases = [
        ("cargo: third-party and renamed crates are found", {("cargo", "serde"), ("cargo", "libadwaita"), ("cargo", "windows-sys"), ("cargo", "tempfile"), ("cargo", "rand")} <= names),
        ("cargo: path crates and kernel crates are not", ("cargo", "internal") not in names and ("cargo", "config-core") not in names),
        ("gradle: catalog libraries and plugins", {("gradle", "junit:junit"), ("gradle", "g:n"), ("gradle", "org.k")} <= names),
        ("gradle: literal coordinates and plugin ids", {("gradle", "com.x:y"), ("gradle", "com.a.b"), ("gradle", "org.jetbrains.kotlin.android")} <= names),
        ("gradle: aliases and project() are not extra", ("gradle", ":core") not in names and not any(n[1].startswith("libs") for n in names)),
        ("nuget: PackageReference only", ("nuget", "xunit") in names and not any(k[0] == "nuget" and "b.csproj" in k[1] for k in names)),
        ("swift: package url and project.yml url, not paths", {("swift", "alamofire"), ("swift", "kingfisher")} <= names and ("swift", "nope") not in names),
        ("npm: dependencies and devDependencies, not workspace links", {("npm", "left-pad"), ("npm", "vite")} <= names and ("npm", "mine") not in names),
    ]
    errors, warnings = evaluate(found, register)
    joined = "\n".join(errors)
    cases += [
        ("a dependency without a row fails and names the register", "rand" in joined and REGISTER in joined and "许可证" in joined),
        ("a listed dependency passes", "serde" not in joined and "xunit" not in joined),
        ("a stale row is only a warning", any("gone" in w for w in warnings) and "gone" not in joined),
        ("pending licence is allowed for an existing dependency", "libadwaita" not in joined),
    ]
    bad = "| cargo | newdep | a | 待补 | 需要它 |\n| cargo | empty | a |  | 理由 |"
    _, bad_errors = parse_register(bad)
    cases.append(("pending licence on a new dependency and an empty cell fail", len(bad_errors) == 2))
    failed = [name for name, ok in cases if not ok]
    for name in failed:
        print(f"self-test '{name}': failed")
    if failed:
        return 1
    print(f"self-test: {len(cases)} cases pass")
    return 0


def main() -> int:
    wanted = ("Cargo.toml", "libs.versions.toml", "Package.swift", "project.yml", "project.pbxproj", "package.json")
    files = {}
    for path in cl.tracked_files():
        base = path.rsplit("/", 1)[-1]
        if base in wanted or base.endswith((".gradle.kts", ".csproj", ".props")):
            data = cl.read_bytes(path)
            if data is not None:
                files[path] = data.decode("utf-8", errors="replace")
    found = declared(files)
    with open(REGISTER, encoding="utf-8") as handle:
        register = handle.read()
    errors, warnings = evaluate(found, register)
    if "--print-missing" in sys.argv:
        rows, _ = parse_register(register)
        for key in sorted(set(found) - set(rows)):
            name, users = found[key]
            shown = sorted(users)
            used = ", ".join(shown) if len(shown) <= 4 else f"{', '.join(shown[:3])} 等 {len(shown)} 处"
            print(f"| {key[0]} | {name} | {used} | {PENDING} | {EXISTING}（2026-12-09 前引入） |")
        return 0
    for line in warnings:
        print(f"::warning file={REGISTER}::{line}")
    for line in errors:
        print(f"::error file={REGISTER}::{line}")
    if errors:
        return 1
    print(f"{len(found)} 个直接第三方依赖均已在 {REGISTER} 登记")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv[1:] else main())

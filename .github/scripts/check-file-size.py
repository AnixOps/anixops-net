#!/usr/bin/env python3
"""Hand-written source files stay under the line limits (docs/MAINTAINERS.md "代码量限制").

Hard limit (blocking): a source file over `limits.hard` lines fails unless it is listed in `[[oversize]]` of
.github/code-limits.toml. A listed file may only shrink: above its recorded baseline fails, below it prints the new
number to record, and a file that is now within the limit (or no longer exists) must be removed from the list.
Soft limit (hint): with `--base <sha>` the files the pull request changed that exceed `limits.soft` get a
`::warning` annotation; this never fails.

Which files count, and the reason for every excluded pattern, are in the config. `--self-test` checks the rules
on samples first.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import code_limits as cl  # noqa: E402

REQUIRED = ("path", "baseline", "owner", "deadline")


def evaluate(counts: dict, config: dict):
    """Returns (errors, notices) for path -> line count of the counted source files."""
    hard = config["limits"]["hard"]
    errors, notices = [], []
    listed = {}
    for entry in config.get("oversize", []):
        missing = [k for k in REQUIRED if not entry.get(k)]
        if missing:
            errors.append(f"{cl.CONFIG}: 例外 {entry.get('path', '?')} 缺少字段 {', '.join(missing)}")
            continue
        if entry["path"] in listed:
            errors.append(f"{cl.CONFIG}: {entry['path']} 重复登记")
        listed[entry["path"]] = entry
    for path in sorted(counts):
        lines = counts[path]
        if lines > hard and path not in listed:
            errors.append(
                f"{path}: {lines} 行，超过硬上限 {hard} 行；请拆分文件（纯移动，无行为变化），"
                f"或在 {cl.CONFIG} 的 [[oversize]] 登记例外（需写明负责人和拆分期限）"
            )
    for path, entry in sorted(listed.items()):
        if path not in counts:
            errors.append(f"{path}: 已不存在或不再计入（已删除、改名或被排除），请从 {cl.CONFIG} 的 [[oversize]] 移除")
            continue
        lines, base = counts[path], entry["baseline"]
        if lines <= hard:
            errors.append(f"{path}: 现为 {lines} 行，已不超过 {hard} 行，请从 {cl.CONFIG} 的 [[oversize]] 移除该例外")
        elif lines > base:
            errors.append(f"{path}: {lines} 行，超过登记的基线 {base} 行；例外只许缩小，请拆分或删减后再合入")
        elif lines < base:
            notices.append(f"{path}: 现为 {lines} 行，低于基线 {base} 行；请把 {cl.CONFIG} 里的 baseline 改为 {lines}")
    return errors, notices


def soft_warnings(counts: dict, changed: list, soft: int):
    return [
        f"::warning file={path}::{counts[path]} 行，超过建议上限 {soft} 行；本次改动已触及该文件，"
        f"考虑按职责拆分（提示，不阻塞）"
        for path in sorted(set(changed))
        if counts.get(path, 0) > soft
    ]


def self_test() -> int:
    config = {
        "limits": {"hard": 100, "soft": 50},
        "oversize": [
            {"path": "big.rs", "baseline": 150, "owner": "o", "deadline": "1.4.0"},
            {"path": "shrunk.rs", "baseline": 150, "owner": "o", "deadline": "1.4.0"},
            {"path": "fixed.rs", "baseline": 150, "owner": "o", "deadline": "1.4.0"},
            {"path": "gone.rs", "baseline": 150, "owner": "o", "deadline": "1.4.0"},
            {"path": "grown.rs", "baseline": 150, "owner": "o", "deadline": "1.4.0"},
            {"path": "noowner.rs", "baseline": 150, "deadline": "1.4.0"},
        ],
    }
    counts = {
        "big.rs": 150, "shrunk.rs": 120, "fixed.rs": 90, "grown.rs": 151, "noowner.rs": 150,
        "new-over.rs": 101, "edge.rs": 100, "small.rs": 10,
    }
    errors, notices = evaluate(counts, config)
    joined = "\n".join(errors)
    cases = [
        ("unlisted file over the limit fails", "new-over.rs" in joined),
        ("exactly at the limit passes", "edge.rs" not in joined),
        ("listed file at baseline passes", "big.rs" not in joined),
        ("listed file above baseline fails", "grown.rs: 151" in joined),
        ("listed file now within the limit fails", "fixed.rs" in joined),
        ("listed file that is gone fails", "gone.rs" in joined),
        ("entry without owner fails", "noowner.rs" in joined and "owner" in joined),
        ("shrunk file notices the new number", any("shrunk.rs" in n and "120" in n for n in notices)),
        ("shrunk file is not an error", "shrunk.rs" not in joined),
    ]
    warns = soft_warnings(counts, ["big.rs", "small.rs", "edge.rs", "missing.rs"], 50)
    cases += [
        ("soft limit warns for a changed large file", any("file=big.rs" in w for w in warns)),
        ("soft limit skips a changed small file", not any("small.rs" in w for w in warns)),
        ("soft limit skips unchanged files", not any("grown.rs" in w for w in warns)),
        ("soft warning is a warning, not an error", all(w.startswith("::warning ") for w in warns)),
        ("glob ** crosses directories", cl.matches("a/**/c.rs", "a/b/x/c.rs") and cl.matches("**/f/**", "x/f/y/z.json")),
        ("glob * stays in a segment", not cl.matches("a/*.rs", "a/b/c.rs") and cl.matches("*.lock", "d/Cargo.lock")),
        ("generated header is detected", cl.has_generated_header(b"// Generated by tool.py from x. Do not edit.\nfn a(){}")),
        ("a mention of a generator is not a header", not cl.has_generated_header(b"<!-- see (generated by tool.py) -->\n")),
        ("line count of a file without final newline", cl.count_lines(b"a\nb") == 2 and cl.count_lines(b"a\nb\n") == 2),
    ]
    failed = [name for name, ok in cases if not ok]
    for name in failed:
        print(f"self-test '{name}': failed")
    if failed:
        return 1
    print(f"self-test: {len(cases)} cases pass")
    return 0


def main() -> int:
    config = cl.load_config()
    counts = {path: cl.count_lines(data) for path, data in cl.source_files(config).items()}
    errors, notices = evaluate(counts, config)
    for line in notices:
        print(f"::notice file={cl.CONFIG}::{line}")
    for line in errors:
        print(f"::error file={cl.CONFIG}::{line}")
    base = None
    if "--base" in sys.argv:
        base = sys.argv[sys.argv.index("--base") + 1]
    if base:
        for line in soft_warnings(counts, cl.changed_files(base), config["limits"]["soft"]):
            print(line)
    if errors:
        return 1
    over = sum(1 for n in counts.values() if n > config["limits"]["hard"])
    print(f"{len(counts)} 个源文件已检查，{over} 个超过 {config['limits']['hard']} 行且已登记为例外")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv[1:] else main())

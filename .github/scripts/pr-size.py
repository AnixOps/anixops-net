#!/usr/bin/env python3
"""Pull request size hint (docs/MAINTAINERS.md "代码量限制"). Never fails.

Counts the lines a pull request adds and deletes between `--base <sha>` and `--head` (default HEAD), without:
  - pure renames (`git diff -M` shows no hunk for them);
  - moved code: an added line whose exact stripped text also appears as a deleted line in the same pull request
    (each deleted line pairs with at most one added line);
  - generated, lock, fixture, snapshot and vendored files (the `[[exclude]]` list of .github/code-limits.toml).
Over `limits.pr_lines` it prints a `::warning` and a line in $GITHUB_STEP_SUMMARY suggesting a split.

`--self-test` checks the counting on a sample diff first.
"""
import collections
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import code_limits as cl  # noqa: E402


def analyze(diff: str, config: dict) -> dict:
    """Parses `git diff -M --unified=0` output. Returns raw, moved and counted line totals and the file count."""
    added, deleted = collections.Counter(), collections.Counter()
    files = set()
    old = new = None
    in_hunk = False
    raw = 0
    for line in diff.split("\n"):
        if line.startswith("diff --git "):
            in_hunk = False
            old = new = None
        elif not in_hunk and line.startswith("--- "):
            old = line[6:] if line.startswith("--- a/") else None
        elif not in_hunk and line.startswith("+++ "):
            new = line[6:] if line.startswith("+++ b/") else None
        elif line.startswith("@@"):
            in_hunk = True
        elif in_hunk and line[:1] in ("+", "-"):
            path = new if line[0] == "+" else old
            path = path or new or old
            if path is None or cl.exclusion(path, config):
                continue
            raw += 1
            files.add(path)
            (added if line[0] == "+" else deleted)[line[1:].strip()] += 1
    paired = sum(min(n, deleted[text]) for text, n in added.items())
    return {"raw": raw, "moved": 2 * paired, "counted": raw - 2 * paired, "files": len(files)}


def message(stats: dict, limit: int) -> str:
    return (
        f"本次 PR 改动 {stats['counted']} 行（新增加删除，已扣除改名、移动的代码和生成、锁定、夹具文件；"
        f"原始 {stats['raw']} 行，移动 {stats['moved']} 行，涉及 {stats['files']} 个文件），超过建议的 {limit} 行；"
        f"请考虑拆成多个更小的 PR，便于评审（提示，不阻塞）"
    )


def self_test() -> int:
    config = {"exclude": [{"pattern": "*.lock", "reason": "lock"}, {"pattern": "**/fixtures/**", "reason": "fixtures"}]}
    diff = "\n".join([
        "diff --git a/old.rs b/new.rs", "similarity index 100%", "rename from old.rs", "rename to new.rs",
        "diff --git a/a.rs b/a.rs", "--- a/a.rs", "+++ b/a.rs", "@@ -1,2 +1,3 @@",
        "-    let moved = 1;", "-removed only", "+  let moved = 1;", "+brand new", "+another new",
        "diff --git a/Cargo.lock b/Cargo.lock", "--- a/Cargo.lock", "+++ b/Cargo.lock", "@@ -1 +1 @@", "-x", "+y",
        "diff --git a/d/fixtures/f.json b/d/fixtures/f.json", "--- a/d/fixtures/f.json", "+++ b/d/fixtures/f.json", "@@ -1 +1 @@", "-p", "+q",
        "diff --git a/gone.rs b/gone.rs", "deleted file mode 100644", "--- a/gone.rs", "+++ /dev/null", "@@ -1,2 +0,0 @@", "-one", "-two",
        "diff --git a/add.rs b/add.rs", "new file mode 100644", "--- /dev/null", "+++ b/add.rs", "@@ -0,0 +1 @@", "+one",
        "",
    ])
    stats = analyze(diff, config)
    cases = [
        ("raw counts added and deleted, excluded files left out", stats["raw"] == 5 + 2 + 1),
        ("moved lines (same stripped text, also across files) count on neither side", stats["moved"] == 4),
        ("counted = raw minus moved", stats["counted"] == 4),
        ("a pure rename adds nothing", stats["files"] == 3),
        ("limit message names the split", "拆成多个" in message(stats, 800)),
    ]
    failed = [name for name, ok in cases if not ok]
    for name in failed:
        print(f"self-test '{name}': failed ({stats})")
    if failed:
        return 1
    print(f"self-test: {len(cases)} cases pass")
    return 0


def main() -> int:
    if "--base" not in sys.argv:
        print("pr-size: 没有 --base，跳过（只在 pull_request 上运行）")
        return 0
    base = sys.argv[sys.argv.index("--base") + 1]
    head = sys.argv[sys.argv.index("--head") + 1] if "--head" in sys.argv else "HEAD"
    config = cl.load_config()
    limit = config["limits"]["pr_lines"]
    try:
        stats = analyze(cl.git("diff", "-M", "--unified=0", "--no-color", f"{base}...{head}"), config)
    except Exception as error:  # a hint must never fail the run
        print(f"::notice::pr-size 无法计算：{error}")
        return 0
    line = f"PR 大小：{stats['counted']} 行（原始 {stats['raw']}，移动 {stats['moved']}，{stats['files']} 个文件）"
    print(line)
    over = stats["counted"] > limit
    if over:
        print(f"::warning::{message(stats, limit)}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(f"### PR 大小\n\n{line}\n\n")
            if over:
                handle.write(f"{message(stats, limit)}\n")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv[1:] else main())

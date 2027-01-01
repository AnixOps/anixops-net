"""U25-U28: length, clauses, internal terms and unreferenced keys of the string tables (docs/ui-ux.md, "界面文案").

U25, U26 and U27 read the tables `table_of` names: the Android strings and the shared catalogue. The Apple string
tables are not in scope yet: adding them is the one line in `table_of`.
"""

from __future__ import annotations

import re
from pathlib import Path

# Longest string, in characters after placeholders are removed, and the most clauses, semicolons counted. Both are
# there to stop strings piling up without bound, not to press ordinary sentences shorter: a string that reads worse
# when cut is registered below instead.
LENGTH_LIMITS = {"zh": 80, "en": 200}
MAX_CLAUSES = 3

ANDROID_TABLE = re.compile(r"apps/android-native/app/src/main/res/values(?:-zh(?:-r\w+)?)?/strings\.xml")
CATALOGUE_TABLE = "crates/client-strings/catalogue.json"


def table_of(path: str) -> str | None:
    """The name of the table an entry's path belongs to, None when U25, U26 and U27 skip it."""
    if ANDROID_TABLE.fullmatch(path):
        return "android"
    if path == CATALOGUE_TABLE:
        return "catalogue"
    # TODO(kalijerry, remove after the Apple string-table reorganisation is merged): return "apple" for
    # apps/ios/Sources/*.xcstrings, then rewrite or register what U25, U26 and U27 report.
    return None


# (table, key) -> (rules the key is excused from, why it cannot be shorter). "U25" is the length limit, "U27" the
# clause limit. An entry fails the check once the key is gone or no longer over that limit.
LEGAL = "terms the user accepts: every fact and obligation stays"
EXCEPTIONS: dict[tuple[str, str], tuple[tuple[str, ...], str]] = {
    ("android", "background_location_disclosure"): (
        ("U25",), "store-required prominent disclosure of background location: data, use, when and how to revoke"),
    ("android", "terms_consent_data"): (("U25", "U27"), LEGAL + " (data handling)"),
    ("catalogue", "first_run.terms.data"): (("U25", "U27"), LEGAL + " (data handling)"),
    ("android", "plugin_review_warning"): (
        ("U25",), "consent before a plugin: what is decrypted, what scripts can read, change and send"),
    ("android", "rules_mine_note"): (("U25", "U27"), "syntax reference: every rule type and policy accepted"),
    ("android", "dns_servers_hint"): (("U25",), "syntax reference: every address scheme and option accepted"),
    ("catalogue", "rules.custom_dns.note"): (("U25",), "syntax reference: server, rule and hosts line formats"),
    ("android", "rules_data_note"): (
        ("U25",), "data disclosure: what is built in, its sources, and what is downloaded, how often and by which route"),
    ("android", "wifi_rules_note"): (
        ("U25", "U27"), "permission notice: background behaviour, the location permission and what lacking it changes"),
    ("catalogue", "settings.mode.note"): (
        ("U25", "U27"), "both modes and everything a switch keeps; shorter English drops one or needs a third sentence"),
    ("catalogue", "settings.remove_vpn_configuration.message"): (
        ("U25",), "destructive confirmation: everything disconnected, kept and lost"),
}

# Implementation words a user has no use for, in any language (matched after placeholders are removed). "内核" / "Core"
# and "核心服务" / "core service" are names the interface uses on purpose, and "进程" / "Process" is a field of a
# connection, so none of those are here.
INTERNAL_TERMS = tuple((re.compile(pattern, re.IGNORECASE), use) for pattern, use in (
    (r"引擎|(?<![A-Za-z])engines?(?![A-Za-z])", "内核 / core"),
    (r"隧道扩展|隧道擴充|隧道延伸|(?<![A-Za-z])(?:tunnel|network) extension|(?<![A-Za-z])packet tunnel", "VPN"),
    (r"回环|回環|(?<![A-Za-z])loopback", "本机 / this device"),
    (r"内存|記憶體|(?<![A-Za-z])memory(?![A-Za-z])", "say what is cleared and when"),
    (r"守护进程|守護行程|(?<![A-Za-z])daemon", "核心服务 / core service"),
    (r"套接字|(?<![A-Za-z])sockets?(?![A-Za-z])", "连接 / connection"),
    (r"协议栈|協定堆疊|(?<![A-Za-z])(?:netstack|protocol stack)", "omit"),
    (r"线程|執行緒|句柄|(?<![A-Za-z])threads?(?![A-Za-z])", "omit"),
    (r"沙盒|沙箱|(?<![A-Za-z])sandbox", "omit"),
    (r"命名管道|具名管道|(?<![A-Za-z])(?:named pipe|FFI|IPC|gRPC)(?![A-Za-z])", "omit"),
))


def check_length_and_terms(entries, strip, clause_count, exceptions=None) -> list[str]:
    """U25, U26 and U27 over `entries` (CopyEntry), and the exceptions that no longer apply. `strip` removes
    placeholders and `clause_count` counts clauses, semicolons included."""
    exceptions = EXCEPTIONS if exceptions is None else exceptions
    findings: list[str] = []
    over: set[tuple[str, str, str]] = set()
    seen: set[tuple[str, str, str]] = set()
    for entry in entries:
        table = table_of(entry.path)
        if table is None:
            continue
        text = strip(entry.text)
        clauses = clause_count(text)
        if clauses > MAX_CLAUSES:
            over.add((table, entry.key, "U27"))
        length = len(text.replace("\n", "").strip())
        limit = LENGTH_LIMITS[entry.lang]
        if length > limit:
            over.add((table, entry.key, "U25"))
        if (entry.path, entry.lang, text) in seen:
            continue
        seen.add((entry.path, entry.lang, text))
        if length > limit and "U25" not in exceptions.get((table, entry.key), ((), ""))[0]:
            findings.append(f"{entry.path}: U25 copy-length [{entry.key[:60]}] {length} characters, over {limit}; "
                            f"rewrite it if it still reads well, else register it\n    {entry.text[:160]}")
        if clauses > MAX_CLAUSES and "U27" not in exceptions.get((table, entry.key), ((), ""))[0]:
            findings.append(f"{entry.path}: U27 clause-count [{entry.key[:60]}] {clauses} clauses, over {MAX_CLAUSES}; "
                            f"keep what the control does and changes\n    {entry.text[:160]}")
        for pattern, use in INTERNAL_TERMS:
            match = pattern.search(text)
            if match:
                findings.append(f"{entry.path}: U26 internal-term [{entry.key[:60]}] \"{match.group(0)}\" names the "
                                f"implementation; write: {use}\n    {entry.text[:160]}")
    for (table, key), (rules, _) in exceptions.items():
        for rule in rules:
            if (table, key, rule) not in over:
                findings.append(f".github/scripts/ui_lint_parts/copy_limits.py: {rule} stale-exception [{table} {key}] "
                                "the key is gone or within the limit; remove it from EXCEPTIONS")
    return findings


ANDROID_SOURCES = "apps/android-native/app/src/"
ANDROID_STRINGS = ANDROID_SOURCES + "main/res/values/strings.xml"
ANDROID_NAME = re.compile(r"<(?:string|plurals|string-array)\s+name=\"([^\"]+)\"")
ANDROID_REFERENCE = re.compile(r"\bR\.(?:string|plurals|array)\.(\w+)|@(?:string|plurals|array)/(\w+)")


def check_unused(root: Path, files: list[str]) -> list[str]:
    """U28: an Android string nothing refers to. Android only: its references are the static `R.string.x` and
    `@string/x` (no `getIdentifier` outside the tests, which is itself checked). The catalogue's ids are also built at
    run time from codes, so a missing literal there does not mean unused."""
    if ANDROID_STRINGS not in files:
        return []
    used: set[str] = set()
    findings: list[str] = []
    for path in files:
        if not path.startswith(ANDROID_SOURCES) or not path.endswith((".kt", ".java", ".xml")):
            continue
        if "/test/" in path or "/androidTest/" in path:
            continue
        text = (root / path).read_text(encoding="utf-8")
        used.update(a or b for a, b in ANDROID_REFERENCE.findall(text))
        if path.endswith((".kt", ".java")) and "getIdentifier(" in text:
            findings.append(f"{path}: U28 unused-string getIdentifier looks a resource up by a built name, which "
                            "hides its use; refer to it as R.string.x")
    names = ANDROID_NAME.findall((root / ANDROID_STRINGS).read_text(encoding="utf-8"))
    findings.extend(f"{ANDROID_STRINGS}: U28 unused-string [{name}] nothing refers to it; delete it in all three "
                    "languages" for name in names if name not in used)
    return findings

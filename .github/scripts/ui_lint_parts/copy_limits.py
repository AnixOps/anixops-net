"""U25-U28: length, clauses, internal terms and unreferenced keys of the string tables (docs/ui-ux.md, "界面文案").

U25, U26 and U27 read the tables `table_of` names: the Android strings, the shared catalogue and the Apple string
tables (Localizable.xcstrings and InfoPlist.xcstrings under apps/ios).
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
APPLE_TABLE = re.compile(r"apps/ios/Sources/(?:[\w.-]+/)+\w+\.xcstrings")


def table_of(path: str) -> str | None:
    """The name of the table an entry's path belongs to, None when U25, U26 and U27 skip it."""
    if ANDROID_TABLE.fullmatch(path):
        return "android"
    if path == CATALOGUE_TABLE:
        return "catalogue"
    if APPLE_TABLE.fullmatch(path):
        return "apple"
    return None


# (table, key) -> (rules the key is excused from, why). "U25" is the length limit, "U26" an implementation word,
# "U27" the clause limit. An entry fails the check once the key is gone or no longer breaks that rule.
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
    # Apple keys are the Simplified Chinese source text; a long one is written in pieces.
    ("apple", "支持订阅链接、常见格式的订阅内容，Trojan、VMess、VLESS、Shadowsocks、Hysteria2、TUIC 链接，以及单个 Peer 的 WireGuard 配置。"):
        (("U25", "U27"), "syntax reference: every import format accepted"),
    ("apple", "粘贴订阅链接，或 ss://、vless://、trojan://、vmess://、hysteria2://、tuic:// 等链接和订阅内容，或导入 WireGuard 配置。"):
        (("U25",), "syntax reference: every link scheme accepted"),
    ("apple", "地址可写 1.1.1.1、udp://、tcp://、tls://（DoT）、https://（DoH）、quic://（DoQ）或 system（本机网络的 DNS）。IP 地址"
             "形式的 DoT/DoH/DoQ 需填写证书上的 TLS 名称。"):
        (("U25",), "syntax reference: every DNS address scheme accepted"),
    ("apple", "* 匹配任意字符（含点），? 匹配一个字符；*.example.com 匹配所有子域名，不含 example.com 本身。排除的域名永不解密，优先于其他解密规则。"):
        (("U25",), "syntax reference: wildcard rules and what an exclusion overrides"),
    ("apple", "只列出 HTTPS 解密（MITM）后的请求和明文 HTTP 请求。搜索支持表达式，如 host:api.example.com status:>=400 -method:GET。"):
        (("U25",), "syntax reference: what is listed and the search expressions"),
    ("apple", "只解密本人设备上的流量，或有权调试的应用、设备和网络的流量；不抓取、不解密他人的流量；解密后的内容可能含有密码和个人信息，只保存在本机，导出或分享前请先脱敏。详见用户协议第 4 节。"):
        (("U25", "U27"), LEGAL + " (what may be decrypted)"),
    ("apple", "流量仅在本机按规则转发到所配置的服务器，开发者无法查看也不收集。App 不含统计、广告或崩溃上报 SDK，数据只保存在本机。"):
        (("U25",), "data disclosure: where traffic goes, what is not collected, where data stays"),
    ("apple", "开启后，App 打开且已连接时，约每小时将 ANX 节点的连接计数发给提供这些节点的订阅服务商：发往订阅链接去掉参数和扩展名后加 /report 的地址，链接中的令牌随之发出，服务"
             "商可据此对应到本人账号；内容为 App 版本、平台、网络类型（Wi-Fi、蜂窝、有线）、统计时长，以及每个节点的名称、服务器地址和端口、协议、成功和各类失败次数、是否因被拒而暂停、"
             "时间偏差，不含所访问的网址。默认关闭，关闭时删除保存的计数。"):
        (("U25", "U27"), "consent to report counts: recipient, every field sent, default and deletion"),
    ("apple", "站点标识为本机按主机名生成的字母，不联网获取图标。上传、下载为该连接经 VPN 的字节数，目标域名不写入存储，下次连接或退出应用时清空。"):
        (("U25",), "data disclosure: site badges, byte counts and when host names are cleared"),
    ("apple", "查询域名时返回 198.18.0.0/15（IPv6 为 fc00::/18）内的临时地址，连接时还原为域名并按规则分流。局域网、NTP、STUN、Apple 推送和联网检测等域名"
             "仍返回真实地址，更改后部分应用需重新打开。"):
        (("U25",), "network behaviour: address ranges, what stays real, and apps that need reopening"),
    ("apple", "经该节点访问 1.1.1.1 和 www.gstatic.com 测延迟，从 speed.cloudflare.com 下载约 8 秒测速，最多 200 MB，消耗节点流量。仅在点"
             "击开始时运行，不经过 VPN。"):
        (("U25",), "network disclosure: hosts contacted, download size and the node traffic it uses"),
    ("apple", "将手机的 Wi-Fi 代理设为这台 Mac（同一 Wi-Fi）后，手机请求出现在请求页。仅接受局域网设备，默认需用户名和密码；断开连接时关闭。"):
        (("U25",), "permission notice: who may connect, the password and when it closes"),
    ("apple", "iPhone：在 Wi-Fi 代理设置中开启认证并填写上方用户名和密码。Android 的 Wi-Fi 代理无密码栏，浏览器首次访问时询问，其他应用可能无法连接。"):
        (("U25",), "setup instructions for both phone systems, with what does not work"),
    ("apple", "移除后将断开 VPN 并退出已加入的组网网络，组网需手动重新加入。应用设置、订阅、节点列表、组网网络和密钥会保留，仅存于 VPN 配置的节点需重新导入。"):
        (("U25",), "destructive confirmation: everything disconnected, kept and lost"),
    ("apple", "已连接的隧道自动重新连接并改用新证书。系统要求输入登录密码，撤销这台 Mac 对旧证书的信任；新证书需重新加入钥匙串并信任，其他设备上的旧证书需分别删除。"):
        (("U25",), "destructive confirmation: what happens to trust on this and other devices"),
    ("apple", "证书和私钥只保存在本机钥匙串；重新生成或更换根证书后，已连接的隧道自动重新连接，这台 Mac 撤销对旧证书的信任，其他设备需改装新证书。若“信任证书”未成功，在“钥匙串访问”中将该"
             "证书设为“始终信任”；Firefox 使用独立证书列表，需另行导入。"):
        (("U25", "U27"), "key storage, what replacing the root changes and manual trust steps"),
    ("apple", "粘贴 PEM 格式的 CA 证书和它的私钥。私钥需为 P-256（prime256v1）密钥，只保存在本机钥匙串；替换后已连接的隧道自动重新连接，这台 Mac 撤销对旧证书的信任（需要登录密码）。"):
        (("U25",), "consent to install a CA: key format, storage and what replacing changes"),
    ("apple", "请在“系统设置 › 通用 › 登录项与扩展 › 网络扩展”中允许 AnixOps Net，然后再连接"):
        (("U26",), "the names of macOS System Settings panes, as the system writes them"),
    ("apple", "内存"): (("U26",), "label of a diagnostic event category (developer diagnostics)"),
    ("apple", "内存占用"): (("U26",), "label of a measured value (developer diagnostics)"),
    ("apple", "NSSystemExtensionUsageDescription"):
        (("U26",), "permission text macOS shows when installing a system extension"),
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
            if not match:
                continue
            over.add((table, entry.key, "U26"))
            if "U26" not in exceptions.get((table, entry.key), ((), ""))[0]:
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

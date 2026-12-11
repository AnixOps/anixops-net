#!/usr/bin/env python3
"""iOS 应用及其扩展不得作为 "Designed for iPhone/iPad" 出现在 Apple 芯片 Mac 上。

apps/ios/project.yml 里每个 `platform: iOS` 且 `type` 为 `application` 或 `app-extension` 的 target，
必须在 `settings: base:` 中设置 `SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD: NO`（接受 NO、"NO"、'NO'）。
Mac 上提供的是原生的 NetworkCoreMac 应用。UI 测试 target 与 macOS target 不检查。

只用标准库：按缩进读取 project.yml 的 `targets:` 一节。`--self-test` 先用内联样例验证规则。
"""
import re
import sys

PROJECT = "apps/ios/project.yml"
SETTING = "SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD"
TYPES = ("application", "app-extension")


def indent_of(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


def parse_targets(text: str) -> dict:
    """target 名 -> {"type", "platform", "setting"}（setting 为 settings.base 下该键的原始值或 None）。"""
    targets, in_targets, name, tgt = {}, False, None, None
    settings_indent = base_indent = None
    for raw in text.splitlines():
        line = raw.split(" #")[0].rstrip() if not raw.lstrip().startswith("#") else ""
        if not line.strip():
            continue
        ind = indent_of(line)
        if ind == 0:
            in_targets = line.strip() == "targets:"
            name = tgt = None
            continue
        if not in_targets:
            continue
        body = line.strip()
        if ind == 2 and body.endswith(":"):
            name = body[:-1]
            tgt = targets[name] = {"type": None, "platform": None, "setting": None}
            settings_indent = base_indent = None
            continue
        if tgt is None:
            continue
        if ind == 4:
            settings_indent = base_indent = None
            m = re.match(r"(type|platform):\s*(\S+)\s*$", body)
            if m:
                tgt[m.group(1)] = m.group(2).strip("\"'")
            if body == "settings:":
                settings_indent = ind
            continue
        if settings_indent is not None and ind == 6:
            base_indent = ind if body == "base:" else None
            continue
        if base_indent is not None and ind == 8:
            m = re.match(SETTING + r":\s*(.*?)\s*$", body)
            if m:
                tgt["setting"] = m.group(1)
    return targets


def violations(text: str) -> list:
    bad = []
    for name, t in parse_targets(text).items():
        if t["platform"] != "iOS" or t["type"] not in TYPES:
            continue
        value = t["setting"]
        if value is None or value.strip("\"'") != "NO":
            shown = "未设置" if value is None else f"当前为 {value}"
            bad.append(
                f"{PROJECT}: target {name} 必须在 settings.base 中设置 {SETTING}: \"NO\"（{shown}），"
                "否则 iOS 版会作为 Designed for iPhone/iPad 出现在 Mac 的 TestFlight / App Store；Mac 版是原生的 NetworkCoreMac"
            )
    return bad


SAMPLE = """name: X
targets:
  App:
    type: application
    platform: iOS
    settings:
      base:
        FOO: bar
%s
  Tests:
    type: bundle.ui-testing
    platform: iOS
  MacApp:
    type: application
    platform: macOS
    settings:
      base:
        FOO: bar
"""


def self_test() -> None:
    cases = [
        ("缺失", SAMPLE % "", 1),
        ("NO", SAMPLE % "        SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD: NO", 0),
        ('"NO"', SAMPLE % '        SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD: "NO"', 0),
        ("'NO'", SAMPLE % "        SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD: 'NO'", 0),
        ("YES", SAMPLE % "        SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD: YES", 1),
    ]
    for label, text, expected in cases:
        got = len(violations(text))
        if got != expected:
            sys.exit(f"自测失败：{label} 期望 {expected} 个违规，实际 {got}")
    ext = SAMPLE % "        SUPPORTS_MAC_DESIGNED_FOR_IPHONE_IPAD: NO" + "  Ext:\n    type: app-extension\n    platform: iOS\n"
    if len(violations(ext)) != 1:
        sys.exit("自测失败：缺少设置的 app-extension 应报错")
    print("check-ios-not-on-mac 自测通过")


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        self_test()
        return 0
    with open(PROJECT, encoding="utf-8") as f:
        text = f.read()
    targets = parse_targets(text)
    shipped = [n for n, t in targets.items() if t["platform"] == "iOS" and t["type"] in TYPES]
    if not shipped:
        print(f"::error file={PROJECT}::没有找到 iOS 应用或扩展 target，检查脚本的解析可能已失效")
        return 1
    errors = violations(text)
    for e in errors:
        print(f"::error file={PROJECT}::{e}")
    if errors:
        return 1
    print(f"check-ios-not-on-mac: {len(shipped)} 个 iOS target 均已设置 {SETTING}=NO（{', '.join(shipped)}）")
    return 0


if __name__ == "__main__":
    sys.exit(main())

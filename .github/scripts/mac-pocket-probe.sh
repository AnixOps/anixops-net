#!/usr/bin/env bash
# Diagnostic (not a gate): opens the debug macOS app on a dark 组网 page behind the same flat backdrop as
# mac-screenshots.sh, then watches the window for a long time with mac-pocket-probe.py, to find out when and why the
# title bar effects (the sidebar's strip, the subtitle's brightness) change by themselves.
# Usage: mac-pocket-probe.sh <path to AnixOps Net.app> <output directory> <variant: control|prefs-off> <seconds>
set -euo pipefail

app="$1"
out="$2"
variant="$3"
seconds="$4"
name="AnixOps Net"
bundle="com.example.networkcore.macos"
mkdir -p "${out}"
job_start="${PROBE_JOB_START:-$(date +%s)}"

# The same helper as mac-screenshots.sh (a copy: that script is the gate and is not touched by the probe).
backdrop_dir="$(mktemp -d "${TMPDIR:-/tmp}/anixops-backdrop.XXXXXX")"
backdrop_pid=""
stop() {
    pkill -x "${name}" || true
    [ -n "${backdrop_pid}" ] && kill "${backdrop_pid}" 2>/dev/null || true
    rm -rf "${backdrop_dir}"
}
trap stop EXIT
cat > "${backdrop_dir}/backdrop.swift" <<'SWIFT'
import AppKit
import CoreGraphics

let readyFile = CommandLine.arguments[1]
let application = NSApplication.shared
application.setActivationPolicy(.accessory)

var windows: [NSWindow] = []
for screen in NSScreen.screens {
    let window = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false, screen: screen)
    window.setFrame(screen.frame, display: true)
    window.isReleasedWhenClosed = false
    window.level = .normal
    window.isOpaque = true
    window.hasShadow = false
    window.backgroundColor = NSColor(calibratedWhite: 0.5, alpha: 1)
    window.ignoresMouseEvents = true
    window.hidesOnDeactivate = false
    window.canHide = false
    window.collectionBehavior = [.canJoinAllSpaces, .stationary]
    window.orderBack(nil)
    windows.append(window)
}

let numbers = Set(windows.map { Int($0.windowNumber) })
var attempts = 0
Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { timer in
    attempts += 1
    let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    let visible = Set(listed.compactMap { $0[kCGWindowNumber as String] as? Int })
    if !windows.isEmpty && numbers.isSubset(of: visible) {
        timer.invalidate()
        try? "ready \(windows.count)\n".write(toFile: readyFile, atomically: true, encoding: .utf8)
    } else if attempts > 100 {
        exit(1)
    }
}
application.run()
SWIFT
swiftc -O -o "${backdrop_dir}/anixops-backdrop" "${backdrop_dir}/backdrop.swift"
"${backdrop_dir}/anixops-backdrop" "${backdrop_dir}/ready" &
backdrop_pid=$!
for _ in $(seq 1 60); do
    [ -s "${backdrop_dir}/ready" ] && break
    sleep 0.5
done
[ -s "${backdrop_dir}/ready" ] || { echo "::error::the backdrop window did not come up"; exit 1; }

{
    echo "variant=${variant}"
    sw_vers
    echo "--- universalaccess"
    defaults read com.apple.universalaccess 2>&1 || true
    echo "--- assertions"
    pmset -g assertions || true
    echo "--- displays"
    system_profiler SPDisplaysDataType 2>&1 | head -40 || true
    uptime
} > "${out}/system-once.txt" 2>&1

cat > "${out}/window-id.swift" <<'SWIFT'
import CoreGraphics
import Foundation

let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
for window in windows {
    let bounds = window[kCGWindowBounds as String] as? [String: Any]
    if window[kCGWindowOwnerName as String] as? String == CommandLine.arguments[1], window[kCGWindowLayer as String] as? Int == 0,
       (bounds?["Height"] as? Double ?? 0) > 200, let id = window[kCGWindowNumber as String] as? Int {
        print(id)
        break
    }
}
SWIFT

terms="$(grep -o '基准版本 [0-9.]*' "$(dirname "$0")/../../TERMS.md" | awk '{print $2}')"
pkill -x "${name}" || true
defaults delete "${bundle}" 2>/dev/null || true
rm -rf "${HOME}/Library/Saved Application State/${bundle}.savedState" \
    "${HOME}/Library/Containers/${bundle}/Data/Library/Preferences/${bundle}.plist" \
    "${HOME}/Library/Containers/${bundle}/Data/Library/Saved Application State/${bundle}.savedState"
ready="${out}/.ready.json"
rm -f "${ready}"
boot_epoch="$(sysctl -n kern.boottime | sed -n 's/.*sec = \([0-9]*\).*/\1/p')"
{ echo "boottime: $(sysctl -n kern.boottime) epoch=${boot_epoch}"; } >> "${out}/system-once.txt"
cat > "${out}/a11y.swift" <<'SWIFT'
import AppKit
let w = NSWorkspace.shared
print("reduceTransparency=\(w.accessibilityDisplayShouldReduceTransparency) reduceMotion=\(w.accessibilityDisplayShouldReduceMotion)")
SWIFT
swiftc -O -o "${out}/a11y" "${out}/a11y.swift"
{
    echo "--- accessibility before (variant ${variant})"
    defaults read com.apple.universalaccess reduceTransparency 2>&1 || true
    defaults read com.apple.universalaccess reduceMotion 2>&1 || true
    "${out}/a11y"
} >> "${out}/system-once.txt" 2>&1
if [ "${variant}" = prefs-off ]; then
    defaults write com.apple.universalaccess reduceTransparency -bool false
    defaults write com.apple.universalaccess reduceMotion -bool false
    killall cfprefsd || true
    sleep 2
    {
        echo "--- accessibility after the write"
        defaults read com.apple.universalaccess reduceTransparency 2>&1 || true
        defaults read com.apple.universalaccess reduceMotion 2>&1 || true
        "${out}/a11y"
    } >> "${out}/system-once.txt" 2>&1
    if ! "${out}/a11y" | grep -q 'reduceTransparency=false'; then
        echo "::warning::NSWorkspace still reports Reduce Transparency on after the write; the variant tests nothing"
    fi
fi
launched="$(date +%s)"
# The launch arguments of mac-screenshots.sh for the shot mesh-overview-dark.
open -n "${app}" --args -ApplePersistenceIgnoreState YES -NSQuitAlwaysKeepsWindows NO -NSTextInsertionPointBlinkPeriodOn 100000000 -NSTextInsertionPointBlinkPeriodOff 0 -AnixOpsReadyFile "${ready}" -AnixOpsDemo YES -AnixOpsGeometry mesh-overview-dark -AnixOpsGeometryForm NO -AnixOpsGeometrySheet NO -AnixOpsMode proxy -AnixOpsSection mesh -AnixOpsSettingsTab none -appearance dark \
    -AnixOpsPalette NO -AnixOpsImport NO -AnixOpsMesh overview -AnixOpsSubpage overview -AnixOpsMeshVariant "" -AnixOpsMeshSelect "" -AppleLanguages "(zh-Hans)" -terms-accepted-version "${terms}"
id=""
for _ in $(seq 1 10); do
    sleep 2
    id="$(swift "${out}/window-id.swift" "${name}" 2>/dev/null || true)"
    [ -n "${id}" ] && break
done
[ -n "${id}" ] || { echo "::error::no window of ${name}"; exit 1; }
for _ in $(seq 1 60); do
    [ -s "${ready}" ] && break
    sleep 0.5
done
cat "${ready}" > "${out}/ready.json" 2>/dev/null || echo "::warning::no ready file"
echo "window ${id}, variant ${variant}, watching for ${seconds} s"
"${SCREENSHOT_PYTHON:?SCREENSHOT_PYTHON must point to Python with Pillow}" "$(dirname "$0")/mac-pocket-probe.py" "${id}" "${out}" "${seconds}" "${job_start}" "${launched}" "${boot_epoch}"
{ echo "--- assertions (end)"; pmset -g assertions || true; } >> "${out}/system-once.txt" 2>&1

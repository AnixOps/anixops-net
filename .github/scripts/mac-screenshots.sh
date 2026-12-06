#!/usr/bin/env bash
# Opens the unsigned debug build of the macOS app with demo data and saves one picture per page.
# Usage: mac-screenshots.sh <path to AnixOps Net.app> <output directory> [language, default zh-Hans]
set -euo pipefail

app="$1"
out="$2"
name="AnixOps Net"
language="${3:-zh-Hans}"
mkdir -p "${out}"
rm -f "${out}/.complete"
# Pages are shot with the user agreement already accepted; the "terms" shot shows the first-start consent screen.
terms="$(grep -o '基准版本 [0-9.]*' "$(dirname "$0")/../../TERMS.md" | awk '{print $2}')"

finder="${out}/window-id.swift"
cat > "${finder}" <<'SWIFT'
import CoreGraphics
import Foundation

let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
for window in windows {
    let owner = window[kCGWindowOwnerName as String] as? String
    let layer = window[kCGWindowLayer as String] as? Int
    let bounds = window[kCGWindowBounds as String] as? [String: Any]
    let height = bounds?["Height"] as? Double ?? 0
    guard owner == CommandLine.arguments[1], layer == 0, let id = window[kCGWindowNumber as String] as? Int else {
        continue
    }
    // ANIXOPS_WINDOW=settings: the Settings window (fixed width, about 620 pt, narrower than the main window).
    if ProcessInfo.processInfo.environment["ANIXOPS_WINDOW"] == "settings" {
        let width = bounds?["Width"] as? Double ?? 0
        guard height > 100, width > 400, width < 800 else {
            continue
        }
        if CommandLine.arguments.count > 2, CommandLine.arguments[2] == "bounds" {
            print("\(Int(bounds?["X"] as? Double ?? 0)),\(Int(bounds?["Y"] as? Double ?? 0)),\(Int(width)),\(Int(height))")
        } else {
            print(id)
        }
        break
    }
    // `bounds`: the main window's rectangle as x,y,w,h, for a picture that also shows the sheet lying over it (a
    // sheet is a window of its own, so a picture of the main window by its number leaves the sheet out).
    if CommandLine.arguments.count > 2, CommandLine.arguments[2] == "bounds" {
        let width = bounds?["Width"] as? Double ?? 0
        if height > 200, width > 600 {
            let x = bounds?["X"] as? Double ?? 0
            let y = bounds?["Y"] as? Double ?? 0
            print("\(Int(x)),\(Int(y)),\(Int(width)),\(Int(height))")
            break
        }
    } else if height > 200 {
        print(id)
        break
    }
}
SWIFT

# The debug app writes the page's layout under the picture's name (MacGeometryDump.swift, for ui_geometry.py) into its
# temporary folder: inside the container when the app is sandboxed, the user's temporary folder otherwise.
layout_folders() {
    printf '%s\n' "${HOME}/Library/Containers/com.example.networkcore.macos/Data/tmp" "${TMPDIR:-/tmp}"
}

# Every picture starts from a clean state. The screenshot build, the UI tests and the app a person runs on this
# machine share one bundle identifier, so what an earlier launch left behind (the tables' column widths, the window's
# frame, the folded groups, Saved Application State) changed a table header's divider by a pixel from run to run on
# the persistent runner. `reset_state` deletes all of it before each launch.
bundle="com.example.networkcore.macos"
reset_state() {
    pkill -x "${name}" || true
    defaults delete "${bundle}" 2>/dev/null || true
    rm -rf "${HOME}/Library/Saved Application State/${bundle}.savedState" \
        "${HOME}/Library/Containers/${bundle}/Data/Library/Preferences/${bundle}.plist" \
        "${HOME}/Library/Containers/${bundle}/Data/Library/Saved Application State/${bundle}.savedState"
}

shoot() {
    # A fourth argument opens the command palette (`palette`) or the import sheet (`import`) over the page and
    # names the picture after it.
    # For the section `settings`, the fifth argument is a tab of the Settings window (`general`, `connection`,
    # `appearance`, `notifications`, `privacy`, `advanced`; none means `general`). It opens beside the main window
    # (`-AnixOpsSettingsTab`) and the picture is of that window. Otherwise a fifth argument opens a page of 组网 (`overview`, `members`,
    # `subnets`, `paths`, `own`, and the sheets `region`, `network`, `path-add`), and names the picture after it.
    # For the sections `proxies` and `rules` the fifth argument opens a child of the sidebar folder
    # (`-AnixOpsSubpage`): `groups` for 策略组, `mine`, `sets` and `dns` for 规则. The demo then has a subscription with
    # rules and policy groups. No fifth argument on `proxies` is the first subscription, with a node selected and the
    # inspector open.
    local section="$1" appearance="$2" mode="${3:-proxy}" overlay="${4:-}" subpage="${5:-}" variant="${6:-}"
    local file="${out}/${section}-${appearance}.png"
    if [ "${mode}" != proxy ]; then
        file="${out}/${mode}-${section}-${appearance}.png"
    fi
    if [ -n "${subpage}" ]; then
        file="${out}/${section}-${subpage}-${appearance}.png"
    fi
    # A sixth argument is a demo variant of the 组网 page (`rejected`: the region change request was refused; `unmanaged`: a member's address is not managed).
    if [ -n "${variant}" ]; then
        file="${out}/${section}-${subpage}-${variant}-${appearance}.png"
    fi
    local show_palette=NO show_import=NO sheet=NO
    # The Settings window is not a section of the main window: the main window opens on the overview and the
    # window finder looks for the narrow Settings window instead.
    local section_arg="${section}" settings_tab=none window=main
    if [ "${section}" = settings ]; then
        section_arg=home
        settings_tab="${subpage:-general}"
        window=settings
    fi
    if [ -n "${overlay}" ]; then
        file="${out}/${overlay}-${appearance}.png"
    fi
    case "${overlay}" in
        palette) show_palette=YES ;;
        import) show_import=YES ;;
    esac
    # The row 成员 and 子网 select at launch, so the picture shows the inspector (docs/mesh-ui.md); so does the
    # path `lon-host` of 路径 (the `edit` variant, which opens its editor in the inspector).
    local select=""
    case "${section}-${subpage}-${variant}" in
        mesh-members-*) select="ams-gw" ;;
        mesh-subnets-*) select="192.168.20.0/24" ;;
        mesh-paths-edit) select="lon-host" ;;
    esac
    # The sheets of 组网 over the page (添加网络, 添加路径) are pictured with the window's rectangle, as the import
    # sheet is: a sheet is a window of its own.
    case "${section}-${subpage}" in
        mesh-network | mesh-path-add) sheet=YES ;;
    esac
    local accepted="${terms}"
    if [ "${section}" = terms ]; then
        accepted="none"
    fi
    local shot geo_sheet=NO geo_form=NO folder
    shot="$(basename "${file}" .png)"
    # A sheet lying over the window is in the picture (the window's rectangle is shot) and its layout is the sheet's.
    if [ "${show_import}" = YES ] || [ "${sheet}" = YES ]; then
        geo_sheet=YES
        geo_form=YES
    fi
    while IFS= read -r folder; do
        rm -f "${folder}/${shot}.layout.json"
    done < <(layout_folders)
    rm -f "${out}/${shot}.layout.json"
    # The app writes this file once its window is the key window of the active app (MacScreenshotReady).
    local ready="${out}/.ready.json"
    rm -f "${ready}"
    reset_state
    # The text caret is always drawn: a blinking one is on or off at random in the picture.
    local launched
    launched="$(date +%s)"
    open -n "${app}" --args -ApplePersistenceIgnoreState YES -NSQuitAlwaysKeepsWindows NO -NSTextInsertionPointBlinkPeriodOn 100000000 -NSTextInsertionPointBlinkPeriodOff 0 -AnixOpsReadyFile "${ready}" -AnixOpsDemo YES -AnixOpsGeometry "${shot}" -AnixOpsGeometryForm "${geo_form}" -AnixOpsGeometrySheet "${geo_sheet}" -AnixOpsMode "${mode}" -AnixOpsSection "${section_arg}" -AnixOpsSettingsTab "${settings_tab}" -appearance "${appearance}" \
        -AnixOpsPalette "${show_palette}" -AnixOpsImport "${show_import}" -AnixOpsMesh "${subpage}" -AnixOpsSubpage "${subpage}" -AnixOpsMeshVariant "${variant}" -AnixOpsMeshSelect "${select}" -AppleLanguages "(${language})" -terms-accepted-version "${accepted}"
    local id=""
    export ANIXOPS_WINDOW="${window}"
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        sleep 2
        id="$(swift "${finder}" "${name}" 2>/dev/null || true)"
        if [ -n "${id}" ]; then
            break
        fi
    done
    # The window is up; give the page a moment to lay out and draw its charts, then wait until its bounds read the
    # same twice a second apart: a window caught while it still settles gives a picture of a random size.
    sleep 3
    local previous="" current=""
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        current="$(swift "${finder}" "${name}" bounds 2>/dev/null || true)"
        if [ -n "${current}" ] && [ "${current}" = "${previous}" ]; then
            break
        fi
        previous="${current}"
        sleep 1
    done
    # A window that is not key draws its title bar, traffic lights and sidebar in the inactive state, and two runs
    # then differ. Repeated equal shots would not catch it (an inactive window is stable too), so the app says
    # that it is key and active; without that the picture is not taken.
    for _ in $(seq 1 60); do
        [ -s "${ready}" ] && break
        sleep 0.5
    done
    if ! [ -s "${ready}" ] || ! grep -q '"appActive":true' "${ready}" || ! grep -q '"keyWindow":true' "${ready}"; then
        echo "::error::the window of ${section} (${appearance}) is not the key window of the active app; not taking a picture of a window in a random state" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    cat "${ready}" >&2
    if ! grep -q '"scrollAtRest":true' "${ready}"; then
        echo "::error::the sidebar or the page of ${section} (${appearance}) never came to rest at the top of its scroll view (a scroll-edge effect under the title bar would differ between runs); not taking the picture" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    # The window and the app are drawn in the requested appearance (the app sets it for the whole application,
    # but a window that has not taken it yet draws its title bar and sidebar material in the other one), and the main
    # window has the one size of every picture.
    if ! grep -q "\"appearance\":\"${appearance}\"" "${ready}" || ! grep -q "\"appAppearance\":\"${appearance}\"" "${ready}"; then
        echo "::error::the window of ${section} (${appearance}) is not drawn in the ${appearance} appearance (ready state: $(cat "${ready}")); not taking a picture of a window in a random state" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    # The accent of the window is the AccentColor asset's value for the requested appearance. The runner's system
    # accent is multicolour, which is when the asset applies (the Mac follows the system accent; a person who picked
    # another accent colour in System Settings sees that one). An app that lost the asset draws system blue in every
    # accent element (progress bars, default buttons, links), and the pictures then differ from main's all at once.
    local accent_expected accent_got
    accent_expected="$(python3 - "$(dirname "$0")/../../apps/ios/Sources/NetworkCoreMac/Resources/Assets.xcassets/AccentColor.colorset/Contents.json" "${appearance}" <<'PY'
import json, sys
path, appearance = sys.argv[1], sys.argv[2]
def number(value):
    return int(value, 16) if value.lower().startswith("0x") else round(float(value) * 255)
for entry in json.load(open(path))["colors"]:
    dark = any(a.get("value") == "dark" for a in entry.get("appearances", []))
    if dark == (appearance == "dark"):
        c = entry["color"]["components"]
        print("%02X%02X%02X" % tuple(number(c[k]) for k in ("red", "green", "blue")))
        break
PY
)"
    accent_got="$(sed -n 's/.*"accent":"\([0-9A-Fa-f]*\)".*/\1/p' "${ready}")"
    if [ -z "${accent_expected}" ] || [ "${accent_got}" != "${accent_expected}" ]; then
        echo "::error::the accent of the window of ${section} (${appearance}) is ${accent_got:-missing}, not the AccentColor asset's ${accent_expected:-unknown} (ready state: $(cat "${ready}")); the pictures would draw system blue instead of the brand accent" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    if ! grep -q '"sizeOK":true' "${ready}"; then
        echo "::error::the window of ${section} (${appearance}) does not have the size of the pictures (ready state: $(cat "${ready}")); not taking a picture of a window of a random size" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    # One line per picture, so runs can be compared shot by shot: the appearance of the window and of the app, the
    # window's size, and the seconds from the launch to the moment the app wrote the ready file.
    echo "shot $(basename "${file}"): appearance=$(sed -n 's/.*"appearance":"\([a-z]*\)".*/\1/p' "${ready}")/$(sed -n 's/.*"appAppearance":"\([a-z]*\)".*/\1/p' "${ready}") accent=$(sed -n 's/.*"accent":"\([0-9A-Fa-f]*\)".*/\1/p' "${ready}") size=$(sed -n 's/.*"width":\([0-9]*\).*/\1/p' "${ready}")x$(sed -n 's/.*"height":\([0-9]*\).*/\1/p' "${ready}") ready-after=$(( $(stat -f %m "${ready}") - launched ))s" >&2
    # The layout and the picture have to be the same frame. The app writes no layout until the page is at rest and
    # puts the ready file's token in every layout it writes (the page does not change after that: the sidebar and
    # the page are at rest and held so for a second). So the picture is taken only once a layout with the current
    # token exists: that layout is the page at rest, and the picture, taken after it, is of the same page.
    local token
    token="$(sed -n 's/.*"token" *: *"\([0-9A-Fa-f-]*\)".*/\1/p' "${ready}" | head -n 1)"
    if [ -z "${token}" ]; then
        echo "::error::the ready file of ${section} (${appearance}) has no token; cannot tie the layout to the picture" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    local matched=""
    for _ in $(seq 1 100); do
        while IFS= read -r folder; do
            if [ -f "${folder}/${shot}.layout.json" ] && grep -q "\"readyToken\" *: *\"${token}\"" "${folder}/${shot}.layout.json"; then
                matched=yes
                break
            fi
        done < <(layout_folders)
        [ -n "${matched}" ] && break
        sleep 0.2
    done
    if [ -z "${matched}" ]; then
        echo "::error::no layout of ${shot} with the ready token ${token} appeared within 20 s (the app writes it every 2 s once the page is at rest); not taking the picture" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    local rect=""
    if { [ "${show_import}" = YES ] || [ "${sheet}" = YES ]; } && [ -n "${id}" ]; then
        rect="$(swift "${finder}" "${name}" bounds 2>/dev/null || true)"
    fi
    if { [ "${shot}" = mesh-overview-dark ] || [ "${shot}" = mesh-paths-dark ] || [ "${shot}" = mesh-paths-edit-dark ]; } && [ -n "${id}" ]; then
        # Opening the path inspector can leave the native dark toolbar in
        # transition after the layout is ready. Compare the settled full frame.
        if ! "${SCREENSHOT_PYTHON:?SCREENSHOT_PYTHON must point to Python with Pillow}" "$(dirname "$0")/mac-settle-capture.py" "${file}" -x -o -l "${id}"; then
            echo "::error::the capture of ${shot} did not settle; see capture-diagnostics for the last frames" >&2
            pkill -x "${name}" || true
            exit 1
        fi
    elif [ -n "${rect}" ]; then
        screencapture -x -R "${rect}" "${file}"
    elif [ -n "${id}" ]; then
        screencapture -x -o -l "${id}" "${file}" || screencapture -x "${file}"
    else
        echo "no window found for ${section}; saving the whole screen" >&2
        screencapture -x "${file}"
        # A picture of the whole screen cannot be compared with a window (screenshot-compare.sh).
        touch "${out}/.incomplete"
    fi
    local found=""
    while IFS= read -r folder; do
        if [ -f "${folder}/${shot}.layout.json" ]; then
            cp "${folder}/${shot}.layout.json" "${out}/${shot}.layout.json"
            found=yes
            break
        fi
    done < <(layout_folders)
    if [ -z "${found}" ]; then
        # ui_geometry.py fails on a picture without a layout, naming it.
        echo "::warning::no layout was written for ${shot}" >&2
    fi
    pkill -x "${name}" || true
    sleep 1
}

# What the window server has BEHIND the app window is part of the picture: the macOS 26 sidebar and toolbar are
# Liquid Glass (NSContainerConcentricGlassEffectView, CABackdropLayer with a variable blur, the scroll pocket under
# the title bar), and they composite the desktop wallpaper and every other window behind the app window. Nothing in
# the runner's setup controls those (the wallpaper may be dynamic or still loading, the Finder draws the desktop), so
# the sidebar's top band came out gray 30 in one run and gray 20 in the next with identical view and layer trees.
# The helper below puts one borderless, opaque, solid window over every screen, behind everything, for the whole run:
# the backdrop of the glass is then always the same flat colour. It needs no automation permission (no System
# Events, no wallpaper change). The colour is a neutral mid gray, NSColor(calibratedWhite: 0.5): neither a light nor a
# dark pick favours one appearance, so light and dark glass both stay clearly different from their window and the
# result does not depend on a colour space conversion of an extreme value. The helper is a process of its own named
# `anixops-backdrop`, so window-id.swift (which matches the owner name "${name}") never returns its windows.
backdrop_dir="$(mktemp -d "${TMPDIR:-/tmp}/anixops-backdrop.XXXXXX")"
backdrop_pid=""
# Reduce Transparency (System Settings > Accessibility > Display) makes the window server draw sidebars, toolbars and
# glass as solid materials instead of blurring what is behind them. Even over the fixed backdrop the titlebar
# BackdropView (CABackdropLayer, NSContainerConcentricGlassEffectView) was blurred nondeterministically in some runs: an
# 11 or 21 px dark band at x 8-228, y 8-52 with identical view and layer trees (queue runs 47669899088, 47674279930,
# 47669953475, 47646393347). The setting is on for the whole script; the baselines are taken under it too.
# It is read by NSWorkspace.accessibilityDisplayShouldReduceTransparency, which a helper of its own prints, and the
# script fails when the value does not become true within 30 s: no picture is taken with glass.
transparency_domain="com.apple.universalaccess"
previous_transparency="$(defaults read "${transparency_domain}" reduceTransparency 2>/dev/null || echo unset)"
restore_transparency() {
    if [ "${previous_transparency}" = "unset" ]; then
        defaults delete "${transparency_domain}" reduceTransparency 2>/dev/null || true
    elif [ "${previous_transparency}" = "1" ]; then
        defaults write "${transparency_domain}" reduceTransparency -bool true 2>/dev/null || true
    else
        defaults write "${transparency_domain}" reduceTransparency -bool false 2>/dev/null || true
    fi
    killall cfprefsd 2>/dev/null || true
}
stop_backdrop() {
    if [ -n "${backdrop_pid}" ]; then
        kill "${backdrop_pid}" 2>/dev/null || true
    fi
    rm -rf "${backdrop_dir}"
    restore_transparency
}
trap stop_backdrop EXIT
cat > "${backdrop_dir}/transparency.swift" <<'SWIFT'
import AppKit

print(NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency ? "true" : "false")
SWIFT
if ! swiftc -O -o "${backdrop_dir}/anixops-transparency" "${backdrop_dir}/transparency.swift"; then
    echo "::error::the Reduce Transparency check helper did not compile; cannot tell whether the pictures show glass" >&2
    exit 1
fi
if ! defaults write "${transparency_domain}" reduceTransparency -bool true; then
    echo "::error::defaults write ${transparency_domain} reduceTransparency was refused on this runner" >&2
    exit 1
fi
killall cfprefsd 2>/dev/null || true
reduce_transparency="unknown"
for _ in $(seq 1 30); do
    reduce_transparency="$("${backdrop_dir}/anixops-transparency" 2>/dev/null || echo unknown)"
    [ "${reduce_transparency}" = "true" ] && break
    sleep 1
done
echo "reduce transparency: accessibilityDisplayShouldReduceTransparency=${reduce_transparency} (defaults: $(defaults read "${transparency_domain}" reduceTransparency 2>/dev/null || echo unreadable))" >&2
if [ "${reduce_transparency}" != "true" ]; then
    echo "::error::Reduce Transparency did not turn on within 30 s (accessibilityDisplayShouldReduceTransparency=${reduce_transparency}); the titlebar glass would be blurred by the window server again, so no pictures are taken" >&2
    exit 1
fi
cat > "${backdrop_dir}/backdrop.swift" <<'SWIFT'
import AppKit
import CoreGraphics

// Usage: anixops-backdrop <ready file>. Writes "ready <windows>" to the file once a window of this process is on
// screen for every screen, and runs until it is killed.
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

// The window server lists the windows only after a run-loop turn: check that every one of them is on screen before
// saying so.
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
        FileHandle.standardError.write(Data("backdrop windows never came on screen (\(windows.count) windows)\n".utf8))
        exit(1)
    }
}
application.run()
SWIFT
if ! swiftc -O -o "${backdrop_dir}/anixops-backdrop" "${backdrop_dir}/backdrop.swift"; then
    echo "::error::the backdrop helper did not compile; the pictures would show whatever the desktop behind the window is" >&2
    exit 1
fi
"${backdrop_dir}/anixops-backdrop" "${backdrop_dir}/ready" &
backdrop_pid=$!
for _ in $(seq 1 60); do
    [ -s "${backdrop_dir}/ready" ] && break
    kill -0 "${backdrop_pid}" 2>/dev/null || break
    sleep 0.5
done
if ! [ -s "${backdrop_dir}/ready" ] || ! kill -0 "${backdrop_pid}" 2>/dev/null; then
    echo "::error::the backdrop window did not come up within 30 s (or the helper exited); not taking pictures over a desktop that is not under control" >&2
    exit 1
fi
echo "backdrop: $(cat "${backdrop_dir}/ready") (solid gray 0.5 behind every window, pid ${backdrop_pid})" >&2
# A picture of the whole desktop with the backdrop up and the app not yet launched, for comparing runs. It goes into
# capture-diagnostics/ (uploaded with the pictures): screenshot-compare.sh and screenshot-complete.sh read only the
# *.png directly in the output directory, so it is not compared.
mkdir -p "${out}/capture-diagnostics"
sleep 1
screencapture -x "${out}/capture-diagnostics/desktop-before-app.png" || echo "::warning::could not save the desktop diagnostic" >&2

# A throw-away first launch: the first window on a fresh machine is laid out before the screen has settled
# (home-light came out 1024x677 once where every other run gives 1024x674). Its picture is deleted.
shoot home light
rm -f "${out}/home-light.png" "${out}/home-light.layout.json"
shoot home light
shoot home dark
# 代理: the first subscription as a table with a node selected and its inspector open; then 策略组 (the overlay slot
# only names the picture), and the three pages of 规则.
shoot proxies light
shoot proxies dark
shoot proxies light proxy policy-groups groups
shoot rules light proxy "" mine
shoot rules light proxy "" sets
shoot rules light proxy "" dns
shoot extensions light
# 扩展 with the first plugin selected and its inspector open (`-AnixOpsSubpage plugin`); the demo has made-up plugins.
shoot extensions light proxy "" plugin
shoot extensions light proxy "" mappings
shoot extensions light proxy "" decryption
shoot activity light
shoot requests light
shoot settings light
# The tabs of the Settings window (docs/ui-ux.md): 通用 is `settings-light`.
shoot settings light proxy "" connection
shoot settings light proxy "" appearance
shoot settings light proxy "" notifications
shoot settings light proxy "" advanced
shoot settings light proxy "" privacy
shoot terms light
# 组网 is a folder of the sidebar: 概览 (the page 组网 opens), 成员, 子网, 路径 and, with kernel 0.4, 本机
# (docs/mesh-ui.md). The fifth argument names the page.
shoot mesh light proxy "" overview
shoot mesh dark proxy "" overview
shoot mesh light proxy "" members
shoot mesh light proxy "" members unmanaged
shoot mesh light proxy "" subnets
shoot mesh dark proxy "" subnets
shoot mesh light proxy "" paths
shoot mesh dark proxy "" paths
# The paths page with a custom path selected: its editor in the inspector.
shoot mesh light proxy "" paths edit
shoot mesh dark proxy "" paths edit
# 组网 with kernel 0.4: this device (本机), the region change request sheet, and the refused request.
shoot mesh light proxy "" own
shoot mesh light proxy "" region
shoot mesh dark proxy "" region
# The sheets of a new network and of a new path, over the page.
shoot mesh light proxy "" network
shoot mesh dark proxy "" network
shoot mesh light proxy "" path-add
shoot mesh dark proxy "" path-add
shoot mesh light proxy "" own rejected
shoot mesh dark proxy "" own
shoot mesh dark proxy "" own rejected
shoot mesh dark proxy "" members
shoot mesh dark proxy "" members unmanaged
# Debug mode (requests · rewrite · exit · settings, opening on the requests table) and the first-launch mode choice.
shoot activity light debug
shoot activity dark debug
shoot exit light debug
shoot settings light debug
shoot home light choose
# The command palette (⌘K) over the overview.
shoot home light proxy palette
# The import sheet over the overview: in dark mode a sheet must stand apart from the black window behind it.
shoot home light proxy import
shoot home dark proxy import

rm -f "${finder}"
ls -l "${out}"
# The last action, and only when every shot above was taken (set -e stops the script before here otherwise, and a
# cancelled job never gets here): a directory without the marker is never used as a baseline.
"$(dirname "$0")/screenshot-complete.sh" write "${out}" \
    || { echo "::error::the macOS screenshots are incomplete"; exit 1; }

#!/usr/bin/env bash
# Opens the unsigned debug build of the macOS app with demo data and saves one picture per page.
# Usage: mac-screenshots.sh <path to AnixOps Net.app> <output directory> [language, default zh-Hans]
#        mac-screenshots.sh --with-environment <diagnostics directory> <command> [arguments ...]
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
    # names the picture after it; `home-empty` is the overview with nothing configured (`home-empty-light`).
    # For the section `settings`, the fifth argument is a tab of the Settings window (`general`, `connection`,
    # `appearance`, `notifications`, `privacy`, `advanced`; none means `general`). It opens beside the main window
    # (`-AnixOpsSettingsTab`) and the picture is of that window. Otherwise a fifth argument opens a page of 组网 (`overview`, `members`,
    # `subnets`, `paths`, `own`, and the sheets `region`, `network`, `edit`, `path-add`), and names the picture after it.
    # For the sections `proxies` and `rules` the fifth argument opens a child of the sidebar folder
    # (`-AnixOpsSubpage`): `groups` for 策略组, `mine`, `sets`, `dns` and `tools` for 规则. The demo then has a subscription with
    # rules and policy groups. No fifth argument on `proxies` is the first subscription, with a node selected and the
    # inspector open. A seventh argument overrides the language for that picture and adds it to the file name.
    local section="$1" appearance="$2" mode="${3:-proxy}" overlay="${4:-}" subpage="${5:-}" variant="${6:-}"
    local shot_language="${7:-${language}}"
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
    local show_palette=NO show_import=NO sheet=NO demo_variant=""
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
        # The overview with nothing configured (`-AnixOpsDemoVariant unconfigured`): the empty state, no subscription.
        home-empty) demo_variant=unconfigured ;;
        mesh-sync-failed|mesh-write-failed) demo_variant="${overlay}" ;;
    esac
    if [ -n "${7:-}" ]; then
        file="${file%.png}-${shot_language}.png"
    fi
    # The row 成员 and 子网 select at launch, so the picture shows the inspector (docs/mesh-ui.md); so does the
    # path `lon-host` of 路径 (the `edit` variant, which opens its editor in the inspector).
    local select=""
    case "${section}-${subpage}-${variant}" in
        mesh-members-*) select="ams-gw" ;;
        mesh-subnets-*) select="192.168.20.0/24" ;;
        mesh-paths-edit) select="lon-host" ;;
    esac
    # These sheets of 组网 are pictured using the window's rectangle, so the sheet appears over the page.
    case "${section}-${subpage}" in
        mesh-network | mesh-edit | mesh-path-add) sheet=YES ;;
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
        -AnixOpsPalette "${show_palette}" -AnixOpsImport "${show_import}" -AnixOpsMesh "${subpage}" -AnixOpsSubpage "${subpage}" -AnixOpsMeshVariant "${variant}" -AnixOpsMeshSelect "${select}" -AnixOpsDemoVariant "${demo_variant}" -AppleLanguages "(${shot_language})" -terms-accepted-version "${accepted}"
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
    local matched="" layout
    for _ in $(seq 1 100); do
        while IFS= read -r folder; do
            layout="${folder}/${shot}.layout.json"
            if [ -f "${layout}" ] && grep -q "\"readyToken\" *: *\"${token}\"" "${layout}"; then
                # The edit layout must include the Save control of the sheet ready to be photographed.
                if [ "${section}-${subpage}" = mesh-edit ] && ! grep -q '"name" *: *"mesh-edit-save"' "${layout}"; then
                    continue
                fi
                matched="${layout}"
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
    if [ "${section}-${subpage}" = mesh-edit ] && [ -z "${rect}" ]; then
        echo "::error::no main window rectangle for ${shot}; cannot capture the edit sheet over the page" >&2
        pkill -x "${name}" || true
        exit 1
    fi
    if { [ "${shot}" = mesh-overview-dark ] || [ "${shot}" = mesh-paths-dark ] || [ "${shot}" = mesh-paths-edit-dark ]; } && [ -n "${id}" ]; then
        # Opening the path inspector can leave the native dark toolbar in
        # transition after the layout is ready. Compare the settled full frame.
        # Warm-up: the first capture by window number makes the window server render the Liquid Glass once more, a
        # one-time step of 1-2 of 255 in the sidebar's shadow band (about 5,000 pixels) and of 3 edge pixels of the
        # toolbar capsule, a few seconds after that capture (probe runs 47759146896, 47760264047, 47761861046: 36 of
        # 42 launches changed, none after the fifth frame). One throw-away capture and a pause take most of it out
        # before the frames that are compared (probe run 47763014252: 3 of 24 launches still changed, all settled).
        screencapture -x -o -l "${id}" /dev/null || true
        sleep 5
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
    cp "${matched}" "${out}/${shot}.layout.json"
    pkill -x "${name}" || true
    sleep 1
}

# Reduce Transparency and Reduce Motion are off for the pictures. The macos-26 runner image stores both as 1 in
# com.apple.universalaccess, but universalaccessd applies them only about 7 minutes after boot ("System appearance
# change" in the WallpaperAgent log, then universalaccessd opens its HID connections, the window server compiles
# shaders). Until then the window server draws with transparency; afterwards the sidebar's scroll pocket turns into a
# flat strip and the toolbar subtitle gets dimmer, with identical view and layer trees. So whichever shot happened to
# be taken at that moment, in the run or in the baseline, differed (probe runs 47702731231 and 47705463536; failing
# runs 47669899088, 47674279930, 47669953475, 47646393347, 47698113476). The people who use the app have both off, so
# "off" is the state the pictures show. The values are written, the preference daemon restarted, and the state is
# read back through NSWorkspace; it must be off within 30 s, or the pictures are not taken (no retry).
a11y_dir="$(mktemp -d "${TMPDIR:-/tmp}/anixops-a11y.XXXXXX")"
cat > "${a11y_dir}/a11y.swift" <<'SWIFT'
import AppKit
let workspace = NSWorkspace.shared
print("reduceTransparency=\(workspace.accessibilityDisplayShouldReduceTransparency) reduceMotion=\(workspace.accessibilityDisplayShouldReduceMotion)")
SWIFT
if ! swiftc -O -o "${a11y_dir}/a11y" "${a11y_dir}/a11y.swift"; then
    echo "::error::the accessibility state helper did not compile; cannot tell whether Reduce Transparency is off" >&2
    exit 1
fi
echo "accessibility before: defaults reduceTransparency=$(defaults read com.apple.universalaccess reduceTransparency 2>/dev/null || echo unset) reduceMotion=$(defaults read com.apple.universalaccess reduceMotion 2>/dev/null || echo unset); system $("${a11y_dir}/a11y")" >&2
defaults write com.apple.universalaccess reduceTransparency -bool false
defaults write com.apple.universalaccess reduceMotion -bool false
killall cfprefsd 2>/dev/null || true
a11y_state=""
for _ in $(seq 1 30); do
    a11y_state="$("${a11y_dir}/a11y")"
    [ "${a11y_state}" = "reduceTransparency=false reduceMotion=false" ] && break
    sleep 1
done
rm -rf "${a11y_dir}"
if [ "${a11y_state}" != "reduceTransparency=false reduceMotion=false" ]; then
    echo "::error::Reduce Transparency / Reduce Motion are not off after 30 s (${a11y_state}); the pictures would change when the system applies them mid-run" >&2
    exit 1
fi
echo "accessibility after: ${a11y_state}" >&2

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
stop_backdrop() {
    if [ -n "${backdrop_pid}" ]; then
        kill "${backdrop_pid}" 2>/dev/null || true
    fi
    rm -rf "${backdrop_dir}"
}
trap stop_backdrop EXIT
cat > "${backdrop_dir}/backdrop.swift" <<'SWIFT'
import AppKit
import CoreGraphics

// Usage: anixops-backdrop <ready file>. Writes "ready <windows>" to the file once a window of this process is on
// screen for every screen, and runs until it is killed.
let readyFile = CommandLine.arguments[1]
let application = NSApplication.shared
application.setActivationPolicy(.accessory)

if let width = ProcessInfo.processInfo.environment["MAC_SCREENSHOT_MIN_WIDTH"].flatMap(Int.init) {
    let display = CGMainDisplayID()
    if (NSScreen.main?.visibleFrame.width ?? 0) < CGFloat(width) {
        let modes = CGDisplayCopyAllDisplayModes(display, nil) as? [CGDisplayMode] ?? []
        let mode = modes.filter { $0.width >= width && $0.height >= 720 }
            .min { ($0.width, $0.height, $0.pixelWidth) < ($1.width, $1.height, $1.pixelWidth) }
        if let mode {
            let result = CGDisplaySetDisplayMode(display, mode, nil)
            print("desktop mode request: \(mode.width) × \(mode.height) pt, result \(result.rawValue)")
            RunLoop.current.run(until: Date().addingTimeInterval(1))
        }
    }
    guard let screen = NSScreen.main, screen.visibleFrame.width >= CGFloat(width), screen.visibleFrame.height >= 674 else {
        FileHandle.standardError.write(Data("desktop does not fit a \(width) × 674 pt window\n".utf8))
        exit(1)
    }
    print("desktop: \(screen.frame) at \(screen.backingScaleFactor)x")
}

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

# The sidebar matrix uses the same WindowServer setup and keeps the backdrop for the duration of its test.
if [ "${app}" = --with-environment ]; then
    "${@:3}"
    exit
fi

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
shoot rules light proxy "" tools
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
shoot mesh light proxy "" overview acquiring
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
# The sheets to add or edit a network or add a path, over the page.
shoot mesh light proxy "" network
shoot mesh dark proxy "" network
shoot mesh light proxy "" edit
shoot mesh dark proxy "" edit
shoot mesh light proxy "" edit "" en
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
# The overview with nothing configured: the system empty state (暂无节点 / 导入节点) and the status bar without a
# subscription.
shoot home light proxy home-empty
shoot home dark proxy home-empty
shoot home light proxy mesh-sync-failed
shoot home dark proxy mesh-sync-failed
shoot home light proxy mesh-write-failed
shoot home dark proxy mesh-write-failed
# The import sheet over the overview: in dark mode a sheet must stand apart from the black window behind it.
shoot home light proxy import
shoot home dark proxy import

rm -f "${finder}"
ls -l "${out}"
# The last action, and only when every shot above was taken (set -e stops the script before here otherwise, and a
# cancelled job never gets here): a directory without the marker is never used as a baseline.
"$(dirname "$0")/screenshot-complete.sh" write "${out}" \
    || { echo "::error::the macOS screenshots are incomplete"; exit 1; }

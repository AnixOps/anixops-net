#!/usr/bin/env bash
# Opens the unsigned debug build of the macOS app with demo data and saves one picture per page.
# Usage: mac-screenshots.sh <path to AnixOps Net.app> <output directory> [language, default zh-Hans]
set -euo pipefail

app="$1"
out="$2"
name="AnixOps Net"
language="${3:-zh-Hans}"
mkdir -p "${out}"
# The size every picture has. The app asks for 1240x800 (NetworkCoreMacApp `.defaultSize`) and macOS clamps that to
# the screen's visible frame (screen minus menu bar and Dock). On a fresh runner that frame is still settling when
# the first window opens, so the first picture (home light) could be taken at 677 instead of 674 points high.
# The size is therefore set explicitly and waited for, never assumed (see `settle_window`).
width=1024
height=674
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

# Waits until two reads of the window's bounds, a second apart, are equal and are width x height. If the size is off
# it asks the app to resize its window (System Events; needs the accessibility permission the runner already
# grants for screencapture automation) and reads again. Fails the script, loudly, if the size never matches:
# a picture of another size cannot be compared with the baseline (screenshot-compare.sh).
settle_window() {
    local section="$1" previous="" current="" wanted="${width},${height}" size
    for _ in $(seq 1 20); do
        current="$(swift "${finder}" "${name}" bounds 2>/dev/null || true)"
        size="$(echo "${current}" | awk -F, 'NF == 4 {print $3 "," $4}')"
        if [ "${size}" = "${wanted}" ] && [ "${current}" = "${previous}" ]; then
            return 0
        fi
        if [ -n "${size}" ] && [ "${size}" != "${wanted}" ]; then
            osascript -e "tell application \"System Events\" to tell process \"${name}\" to set size of window 1 to {${width}, ${height}}" >/dev/null 2>&1 || true
        fi
        previous="${current}"
        sleep 1
    done
    echo "window of ${section} is ${size:-unknown} (last bounds '${current}'), expected ${wanted}; not taking the picture" >&2
    return 1
}

shoot() {
    # A fourth argument opens the command palette (`palette`) or the import sheet (`import`) over the page and
    # names the picture after it.
    # A fifth argument opens a settings sub-page (`advanced`, `privacy`), or a page of 组网 (`overview`, `members`,
    # `subnets`, `paths`, `own`), and names the picture after it.
    local section="$1" appearance="$2" mode="${3:-proxy}" overlay="${4:-}" subpage="${5:-}" variant="${6:-}"
    local file="${out}/${section}-${appearance}.png"
    if [ "${mode}" != proxy ]; then
        file="${out}/${mode}-${section}-${appearance}.png"
    fi
    if [ -n "${subpage}" ]; then
        file="${out}/${section}-${subpage}-${appearance}.png"
    fi
    # A sixth argument is a demo variant of the 组网 page (`rejected`: the region change request was refused).
    if [ -n "${variant}" ]; then
        file="${out}/${section}-${subpage}-${variant}-${appearance}.png"
    fi
    local show_palette=NO show_import=NO
    if [ -n "${overlay}" ]; then
        file="${out}/${overlay}-${appearance}.png"
    fi
    case "${overlay}" in
        palette) show_palette=YES ;;
        import) show_import=YES ;;
    esac
    # The row 成员 and 子网 select at launch, so the picture shows the inspector (docs/mesh-ui.md).
    local select=""
    case "${section}-${subpage}" in
        mesh-members) select="ams-gw" ;;
        mesh-subnets) select="192.168.20.0/24" ;;
    esac
    local accepted="${terms}"
    if [ "${section}" = terms ]; then
        accepted="none"
    fi
    # The text caret is always drawn: a blinking one is on or off at random in the picture.
    open -n "${app}" --args -NSTextInsertionPointBlinkPeriodOn 100000000 -NSTextInsertionPointBlinkPeriodOff 0 -AnixOpsDemo YES -AnixOpsMode "${mode}" -AnixOpsSection "${section}" -appearance "${appearance}" \
        -AnixOpsPalette "${show_palette}" -AnixOpsImport "${show_import}" -AnixOpsSettingsPage "${subpage}" -AnixOpsMesh "${subpage}" -AnixOpsMeshVariant "${variant}" -AnixOpsMeshSelect "${select}" -AppleLanguages "(${language})" -terms-accepted-version "${accepted}"
    local id=""
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        sleep 2
        id="$(swift "${finder}" "${name}" 2>/dev/null || true)"
        if [ -n "${id}" ]; then
            break
        fi
    done
    # The window is up; give the page a moment to lay out and draw its charts.
    sleep 3
    if [ -n "${id}" ]; then
        settle_window "${section}-${appearance}${overlay:+-${overlay}}${subpage:+-${subpage}}"
        # The window may have been redrawn by the resize: let the page lay out again.
        sleep 1
    fi
    local rect=""
    if [ "${show_import}" = YES ] && [ -n "${id}" ]; then
        rect="$(swift "${finder}" "${name}" bounds 2>/dev/null || true)"
    fi
    if [ -n "${rect}" ]; then
        screencapture -x -R "${rect}" "${file}"
    elif [ -n "${id}" ]; then
        screencapture -x -o -l "${id}" "${file}" || screencapture -x "${file}"
    else
        echo "no window found for ${section}; saving the whole screen" >&2
        screencapture -x "${file}"
        # A picture of the whole screen cannot be compared with a window (screenshot-compare.sh).
        touch "${out}/.incomplete"
    fi
    pkill -x "${name}" || true
    sleep 1
}

shoot home light
shoot home dark
shoot proxies light
shoot proxies dark
shoot rules light
shoot extensions light
shoot activity light
shoot requests light
shoot settings light
# The sub-pages one level below the settings (docs/ui-ux.md).
shoot settings light proxy "" advanced
shoot settings light proxy "" privacy
shoot terms light
# 组网 is a folder of the sidebar: 概览 (the page 组网 opens), 成员, 子网, 路径 and, with kernel 0.4, 本机
# (docs/mesh-ui.md). The fifth argument names the page.
shoot mesh light proxy "" overview
shoot mesh dark proxy "" overview
shoot mesh light proxy "" members
shoot mesh light proxy "" subnets
shoot mesh dark proxy "" subnets
shoot mesh light proxy "" paths
# 组网 with kernel 0.4: this device (本机), the region change request sheet, and the refused request.
shoot mesh light proxy "" own
shoot mesh light proxy "" region
shoot mesh light proxy "" own rejected
shoot mesh dark proxy "" own
shoot mesh dark proxy "" own rejected
shoot mesh dark proxy "" members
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

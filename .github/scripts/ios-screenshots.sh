#!/usr/bin/env bash
# Runs the unsigned simulator build of the iPhone app with demo data in a simulator made for this run and saves
# one picture per tab.
# Usage: ios-screenshots.sh <path to NetworkCoreApp.app> <output directory> [language, default zh-Hans]
# Environment: IOS_SHOT_PART = all (default) | 1 | 2. CI shoots the two halves on two machines at once, because one
# machine needs about 16 minutes for all 18 pictures. Part 1 is the proxy and debug pages, part 2 the 组网 pages and
# the dark pictures. Each part has its own simulator and writes its own `.complete`; ci.yml merges the two halves.
#
# The pictures are compared pixel by pixel (screenshot-compare.sh), so nothing in them may depend on when or
# where they were taken: the status bar is overridden (9:41, full battery), the demo data has a fixed clock, and
# the device type is named here rather than left to whatever the machine has booted.
set -euo pipefail

app="$1"
out="$2"
language="${3:-zh-Hans}"
part="${IOS_SHOT_PART:-all}"
case "${part}" in
    all | 1 | 2) ;;
    *)
        echo "IOS_SHOT_PART must be all, 1 or 2, not ${part}" >&2
        exit 2
        ;;
esac
mkdir -p "${out}"
rm -f "${out}/.complete"
terms="$(grep -o '基准版本 [0-9.]*' "$(dirname "$0")/../../TERMS.md" | awk '{print $2}')"
bundle="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "${app}/Info.plist")"

# The newest plain iPhone this Xcode knows, by name; a change of model changes every picture's size, which the
# comparison reports as "resized" and asks to be acknowledged once.
type=""
for name in "iPhone 17" "iPhone 16" "iPhone 15"; do
    if xcrun simctl list devicetypes | grep -q "^${name} ("; then
        type="${name}"
        break
    fi
done
if [ -z "${type}" ]; then
    echo "no known iPhone simulator on this machine" >&2
    touch "${out}/.incomplete"
    exit 1
fi

device="$(xcrun simctl create anixops-screenshots "${type}")"
cleanup() {
    xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
    xcrun simctl delete "${device}" > /dev/null 2>&1 || true
}
trap cleanup EXIT
# Anything that goes wrong from here leaves pictures that cannot be compared.
trap 'touch "${out}/.incomplete"' ERR

xcrun simctl bootstatus "${device}" -b
xcrun simctl status_bar "${device}" override --time "9:41" --dataNetwork wifi --wifiMode active --wifiBars 3 \
    --cellularMode active --cellularBars 4 --operatorName "" --batteryState charged --batteryLevel 100
xcrun simctl install "${device}" "${app}"
# The app's data folder: where the app writes the layouts (the container is made on install and kept for the run).
data="$(xcrun simctl get_app_container "${device}" "${bundle}" data)"

# True while the app's process is running on the simulator.
app_running() {
    xcrun simctl spawn "${device}" launchctl list 2> /dev/null | grep -q "UIKitApplication:${bundle}\\["
}

# The first launch after the appearance changed has shown a different picture on some runs (the system material
# under the tab bar was not the one of the new appearance), while every later launch in that appearance was right.
# `simctl ui appearance` reads back the setting, not the state of the system's materials. So after a real change one
# launch is made and thrown away: the app is brought up, the read-back must still say the wanted appearance, it
# stays in the foreground for a fixed time, then it is stopped. Any failure here stops the run.
warm_up_after_change() {
    local wanted="$1" waited=0
    echo "appearance changed to ${wanted}: warm-up launch before the first picture"
    xcrun simctl launch "${device}" "${bundle}" -AnixOpsDemo YES -AppleLanguages "(${language})" -terms-accepted-version "${terms}" > /dev/null
    until app_running; do
        waited=$((waited + 1))
        if [ "${waited}" -gt 60 ]; then
            echo "the warm-up launch after the change to ${wanted} never came up" >&2
            return 1
        fi
        sleep 1
    done
    if [ "$(xcrun simctl ui "${device}" appearance 2> /dev/null)" != "${wanted}" ]; then
        echo "the simulator left the ${wanted} appearance during the warm-up launch" >&2
        return 1
    fi
    sleep 3
    if [ "$(xcrun simctl ui "${device}" appearance 2> /dev/null)" != "${wanted}" ]; then
        echo "the simulator left the ${wanted} appearance during the warm-up launch" >&2
        return 1
    fi
    xcrun simctl terminate "${device}" "${bundle}" > /dev/null 2>&1 || true
    sleep 1
}

# Puts the simulator into the light or dark appearance and waits until it says that it is there: now and then
# the simulator does not take the change, and every picture after it would be of the other appearance. When the
# appearance really changes, the first launch in it is a warm-up (above) and not a picture.
look() {
    local wanted="$1" changed=no
    if [ "$(xcrun simctl ui "${device}" appearance 2> /dev/null)" != "${wanted}" ]; then
        changed=yes
    fi
    local ok=no
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        if [ "$(xcrun simctl ui "${device}" appearance 2> /dev/null)" = "${wanted}" ]; then
            ok=yes
            break
        fi
        xcrun simctl ui "${device}" appearance "${wanted}" || true
        sleep 1
    done
    if [ "${ok}" != yes ]; then
        echo "the simulator did not change to the ${wanted} appearance" >&2
        return 1
    fi
    if [ "${changed}" = yes ]; then
        warm_up_after_change "${wanted}"
    fi
}

shoot() {
    # A fourth argument opens a settings sub-page (`advanced`, `privacy`) and names the picture after it; a fifth
    # pushes the 组网 page from the overview on one of its views (`members`, `subnets`, `paths`).
    local section="$1" appearance="$2" mode="${3:-proxy}" subpage="${4:-}" mesh="${5:-}" variant="${6:-}"
    local file="${out}/${section}-${appearance}.png"
    if [ "${mode}" != proxy ]; then
        file="${out}/${mode}-${section}-${appearance}.png"
    fi
    if [ -n "${subpage}" ]; then
        file="${out}/${section}-${subpage}-${appearance}.png"
    fi
    if [ -n "${mesh}" ]; then
        file="${out}/mesh-${mesh}-${appearance}.png"
    fi
    # A sixth argument is a demo variant of the 组网 page (`rejected`: the region change request was refused; `unmanaged`: a member's address is not managed).
    if [ -n "${mesh}" ] && [ -n "${variant}" ]; then
        file="${out}/mesh-${mesh}-${variant}-${appearance}.png"
    fi
    look "${appearance}"
    # The app writes the page's layout under the picture's name (UIGeometryDump.swift), for ui_geometry.py. The
    # region sheet is a form sent with a button: the check measures the sheet alone.
    local name form=NO
    name="$(basename "${file}" .png)"
    if [ "${mesh}" = region ]; then
        form=YES
    fi
    rm -f "${data:-/nonexistent}/Documents/${name}.layout.json"
    xcrun simctl launch "${device}" "${bundle}" -AnixOpsGeometry "${name}" -AnixOpsGeometryForm "${form}" -AnixOpsDemo YES -AnixOpsMode "${mode}" -AnixOpsSection "${section}" \
        -AnixOpsSettingsPage "${subpage}" -AnixOpsMesh "${mesh}" -AnixOpsMeshVariant "${variant}" -AppleLanguages "(${language})" -terms-accepted-version "${terms}" > /dev/null
    # The app is up; give the page time to lay out, load its demo data and finish its first transitions. A fixed
    # wait alone sometimes caught the white launch screen or a passing system banner, so the picture is taken again
    # every 4 seconds until three in a row are the same and it is not the blank launch screen (which compresses to
    # under 100 KB; every page with demo data is well above 150 KB). Three alike span 8 seconds, longer than a
    # system banner stays up (about 5 s): a fresh simulator posts "Ready for Apple Intelligence" at some point in
    # the run, and two pictures 2 s apart could both catch it.
    sleep 6
    local previous="" current="" size=0 tries=0 same=0
    while :; do
        xcrun simctl io "${device}" screenshot --type=png "${file}" > /dev/null 2>&1
        current="$(shasum "${file}" | cut -d' ' -f1)"
        size="$(stat -f%z "${file}")"
        if [ "${current}" = "${previous}" ] && [ "${size}" -gt 120000 ]; then
            same=$((same + 1))
        else
            same=0
        fi
        if [ "${same}" -ge 2 ]; then
            echo "shot ${file##*/}: appearance=${appearance} pictures=$((tries + 1)) settled=yes"
            break
        fi
        tries=$((tries + 1))
        if [ "${tries}" -ge 15 ]; then
            echo "shot ${file##*/}: appearance=${appearance} pictures=${tries} settled=no"
            # A picture that never held still is not a picture to compare: fail, on every event.
            echo "::error::${file##*/} did not settle after ${tries} pictures (no two in a row were the same)"
            touch "${out}/.incomplete"
            exit 1
        fi
        previous="${current}"
        sleep 4
    done
    # The layout the app wrote while the picture settled; a picture without one fails the geometry check.
    local layout="${data}/Documents/${name}.layout.json"
    if [ -f "${layout}" ]; then
        cp "${layout}" "${out}/${name}.layout.json"
    else
        echo "::warning::${name}: the app wrote no layout"
    fi
    xcrun simctl terminate "${device}" "${bundle}" > /dev/null 2>&1 || true
    sleep 1
}

# Every light picture first, then the dark ones: the appearance changes once, and never back. Within a part the
# same order holds; part 2 holds all the dark pictures, so part 1 never needs the dark appearance.
if [ "${part}" = all ] || [ "${part}" = 1 ]; then
    shoot home light
    shoot proxies light
    shoot rules light
    shoot extensions light
    shoot settings light
    # The sub-pages one level below the settings (docs/ui-ux.md).
    shoot settings light proxy advanced
    shoot settings light proxy privacy
    # Debug mode: requests · rewrite · exit · settings.
    shoot requests light debug
    shoot exit light debug
fi
if [ "${part}" = all ] || [ "${part}" = 2 ]; then
    # 组网, pushed from the overview: members · subnets · paths (docs/mesh-ui.md).
    shoot home light proxy "" members
    shoot home light proxy "" subnets
    shoot home light proxy "" paths
    # The region change request sheet (kernel 0.4), and the members with the refused request on the 地区 row.
    shoot home light proxy "" region
    shoot home light proxy "" members rejected
    shoot home light proxy "" members unmanaged
    shoot home dark
    shoot home dark proxy "" members
    shoot requests dark debug
fi

# The last action, and only when every shot above was taken (the ERR trap and set -e stop the script before here
# otherwise, and a cancelled job never gets here): a directory without the marker is never used as a baseline.
"$(dirname "$0")/screenshot-complete.sh" write "${out}"

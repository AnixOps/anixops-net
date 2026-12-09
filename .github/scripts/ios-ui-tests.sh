#!/usr/bin/env bash
# Runs the iPhone app's UI tests (apps/ios/UITests: the entry checks of docs/ui-ux.md, 入口不变量) in a simulator
# made for this run, against the demo data, unsigned like the screenshots.
# Usage: ios-ui-tests.sh <path to NetworkCoreApp.app> <products directory> <result bundle path> [test ...]
#   The products directory is the one `xcodebuild build-for-testing` filled (it holds the .xctestrun file); the tests
#   run from it without building. Each [test] is an -only-testing filter, e.g.
#   NetworkCoreAppUITests/AccessibilityAuditTests/testDarkTheme, so CI can run parts side by side. A [test] that
#   starts with ! is a -skip-testing filter instead (e.g. !NetworkCoreAppUITests/EntryInvariantTests/testSlow), so
#   one part can take a whole class minus the methods another part runs.
set -euo pipefail

app="$1"
products="$2"
result="$3"
shift 3
only=()
for test in "$@"; do
    if [[ "${test}" == '!'* ]]; then
        only+=("-skip-testing:${test#!}")
    else
        only+=("-only-testing:${test}")
    fi
done
xctestrun="$(find "${products}" -maxdepth 1 -name 'NetworkCoreApp_iphonesimulator*.xctestrun' | head -n 1)"
if [ -z "${xctestrun}" ]; then
    echo "::error::no NetworkCoreApp .xctestrun in ${products}; build-for-testing first"
    exit 1
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
terms="$(grep -o '基准版本 [0-9.]*' "${root}/TERMS.md" | awk '{print $2}')"
if [ -z "${terms}" ]; then
    echo "::error::no 基准版本 in TERMS.md; the tests could not get past the consent screen"
    exit 1
fi

# Keep the timeout in the parent and stop the whole xcrun command group if it expires.
bounded() {
    python3 -I -c '
import os
import signal
import subprocess
import sys

with subprocess.Popen(sys.argv[2:], start_new_session=True) as process:
    try:
        status = process.wait(timeout=int(sys.argv[1]))
    except subprocess.TimeoutExpired as error:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        print(error, file=sys.stderr)
        sys.exit(124)
sys.exit(status if status >= 0 else 128 - status)
' "$@"
}

# The first simctl call starts CoreSimulatorService and can hang on a booting VM: one bounded call, with one restart of
# the daemon if it hangs (setup recovery, not a test retry); see ios-sim-service.sh.
source "${root}/.github/scripts/ios-sim-service.sh"
types_file="$(mktemp)"
if ! ios_sim_service_devicetypes "${types_file}"; then
    echo "::error::${IOS_SIM_SERVICE_ERROR}"
    exit 1
fi
device_types="$(cat "${types_file}")"

# The same iPhone as the screenshots, so a layout that hides an entry on that size is caught.
type=""
for name in "iPhone 17" "iPhone 16" "iPhone 15"; do
    if grep -q "^${name} (" <<< "${device_types}"; then
        type="${name}"
        break
    fi
done
if [ -z "${type}" ]; then
    echo "::error::no known iPhone simulator on this machine"
    exit 1
fi

device="$(xcrun simctl create anixops-ui-tests "${type}")"
cleanup() {
    bounded 30 xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
    bounded 30 xcrun simctl delete "${device}" > /dev/null 2>&1 || true
}
trap cleanup EXIT
# Run 47619273934: the app launched and idled, then the FIRST XCTest accessibility snapshot timed out after ~46 s. A
# fresh simulator loads the app's accessibility runtime lazily on that first query, which under host load (load average
# 500-690 on these runners) exceeds XCTest's snapshot timeout. These are the preferences accessibility harnesses
# (Appium/idb simulator setup) set in com.apple.Accessibility: with them on, apps load the runtime at launch, so the
# layout probe launch below warms it before any XCTest query.
# They are written into the simulator's own preferences file BEFORE it boots, so its cfprefsd reads them at start-up.
# Run 47634809813 wrote them with `simctl spawn defaults write` after boot instead: right after boot under that load the
# first spawn did not return within 30 s. Writing the file needs no process in the simulator, so nothing waits on it.
python3 -I - "${device}" <<'PY'
import json, os, plistlib, subprocess, sys
device = sys.argv[1]
listing = json.loads(subprocess.run(["xcrun", "simctl", "list", "devices", "-j"], check=True, capture_output=True,
                                    timeout=120).stdout)
data = next((d.get("dataPath") for ds in listing["devices"].values() for d in ds if d["udid"] == device), None)
if not data:
    print(f"::error::simctl list has no dataPath for simulator {device}; cannot enable its accessibility preferences")
    sys.exit(1)
path = os.path.join(data, "Library", "Preferences", "com.apple.Accessibility.plist")
os.makedirs(os.path.dirname(path), exist_ok=True)
prefs = {}
if os.path.exists(path):
    with open(path, "rb") as f:
        prefs = plistlib.load(f)
for key in ("ApplicationAccessibilityEnabled", "AccessibilityEnabled"):
    prefs[key] = True
with open(path, "wb") as f:
    plistlib.dump(prefs, f, fmt=plistlib.FMT_BINARY)
print(f"simulator accessibility: wrote {path}")
PY
# Boot without waiting and remove the simulator's background jobs (widgets, posters, Spotlight, Siri, Health, ...) before
# they start: the first `simctl launch` used to wait behind them. See ios-sim-quiet.sh.
source "${root}/.github/scripts/ios-sim-quiet.sh"
quiet_boot_log="$(mktemp)"
ios_sim_boot_quiet "${device}" "${quiet_boot_log}"
xcrun simctl bootstatus "${device}" -b
# Read the file back after boot. Most boots keep the values written above, but a booted simulator can rewrite the
# file during its first-boot setup: net #470 job 146138572651 read ApplicationAccessibilityEnabled back as false. When
# it did, set the keys again through the running simulator (its cfprefsd now owns the domain, so the file alone would
# not reach it) and confirm through the same cfprefsd. Right after boot the host is at its busiest (load 400+ on these
# runners) and the first `simctl spawn` took over 30 s in merge queue run 47634809813, so these steps get 180 s each.
axprefs_status=0
python3 -I - "${device}" <<'PY' || axprefs_status=$?
import json, os, plistlib, subprocess, sys
device = sys.argv[1]
listing = json.loads(subprocess.run(["xcrun", "simctl", "list", "devices", "-j"], check=True, capture_output=True,
                                    timeout=120).stdout)
data = next(d["dataPath"] for ds in listing["devices"].values() for d in ds if d["udid"] == device)
path = os.path.join(data, "Library", "Preferences", "com.apple.Accessibility.plist")
with open(path, "rb") as f:
    prefs = plistlib.load(f)
reset = False
for key in ("ApplicationAccessibilityEnabled", "AccessibilityEnabled"):
    print(f"simulator accessibility: {path} {key} = {prefs.get(key)!r} after boot")
    reset = reset or prefs.get(key) is not True
sys.exit(3 if reset else 0)
PY
if [ "${axprefs_status}" -eq 3 ]; then
    echo "simulator accessibility: the booted simulator reset the preferences; setting them through the simulator"
    for key in ApplicationAccessibilityEnabled AccessibilityEnabled; do
        began=${SECONDS}
        if ! bounded 180 xcrun simctl spawn "${device}" defaults write com.apple.Accessibility "${key}" -bool true; then
            echo "::error::could not set ${key} in the booted simulator's com.apple.Accessibility (load $(sysctl -n vm.loadavg 2>/dev/null)); without it the first XCTest accessibility snapshot loads the runtime lazily and can time out"
            exit 1
        fi
        value="$(bounded 180 xcrun simctl spawn "${device}" defaults read com.apple.Accessibility "${key}" 2>&1 || true)"
        if [ "${value}" != "1" ]; then
            echo "::error::${key} in the booted simulator's com.apple.Accessibility reads back as '${value}' instead of 1"
            exit 1
        fi
        echo "simulator accessibility: com.apple.Accessibility ${key} = ${value} (set in the booted simulator in $((SECONDS - began)) s)"
    done
elif [ "${axprefs_status}" -ne 0 ]; then
    echo "::error::could not read the simulator's accessibility preferences after boot (status ${axprefs_status})"
    exit 1
fi
# The test target has no target application (apps/ios/project.yml): the app built for this commit is installed
# here and the tests launch it by bundle identifier.
xcrun simctl install "${device}" "${app}"
bundle="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "${app}/Info.plist")"
# The real XCTest warm-up below still covers test-runner installation, automation and accessibility.
# xcodebuild hands TEST_RUNNER_-prefixed variables to the test process without the prefix.
# Parallel testing stays off so no simulator clones are made: the warm-up must warm the one simulator the tests use.
warm_up_result="${result%.xcresult}-warm-up.xcresult"
# Evidence for a launch that hangs (run 46496815792: the app reached idle, then its first accessibility snapshot timed
# out; the xcresult alone does not say what the app was doing). Small text files, uploaded with the result bundles:
# stack samples of the app process taken while it runs, simulator screenshots, and the app's unified log afterwards.
diagnostics="${result%.xcresult}-diagnostics"
mkdir -p "${diagnostics}"
exec_name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "${app}/Info.plist")"
warm_up_started=""

# Record the build product and installed executable separately: XCTest may
# replace the installed app during launch, after the successful simctl probe.
capture_executable_metadata() {
    local phase="$1" installed path
    {
        echo "phase=${phase}"
        if [ "${phase}" = failure ]; then
            bounded 10 sw_vers || true
            bounded 10 xcodebuild -version || true
            bounded 10 xcrun simctl list runtimes || true
        fi
        for path in "${app}" "${app}/${exec_name}"; do
            stat -f '%N mode=%Sp owner=%Su group=%Sg size=%z' "${path}" || true
        done
        file "${app}/${exec_name}" || true
        shasum -a 256 "${app}/${exec_name}" || true
        bounded 5 codesign -dvvv "${app}" 2>&1 || true
        if [ "${phase}" = failure ]; then
            bounded 15 codesign --verify --deep --strict --verbose=2 "${app}" 2>&1 || true
        fi
        if installed="$(bounded 5 xcrun simctl get_app_container "${device}" "${bundle}" app)"; then
            echo "installed_app=${installed}"
            for path in "${installed}" "${installed}/${exec_name}"; do
                stat -f '%N mode=%Sp owner=%Su group=%Sg size=%z' "${path}" || true
            done
            file "${installed}/${exec_name}" || true
            shasum -a 256 "${installed}/${exec_name}" || true
            bounded 5 codesign -dvvv "${installed}" 2>&1 || true
            if [ "${phase}" = failure ]; then
                bounded 15 codesign --verify --deep --strict --verbose=2 "${installed}" 2>&1 || true
            fi
        fi
    } > "${diagnostics}/executable-${phase}.txt" 2>&1
}

# Samples the app's main thread at +20 s, +45 s and +70 s of each launch (the failing run timed out at about +36 s).
sample_launches() {
    local seen=" "
    while true; do
        local pid
        pid="$(pgrep -f "CoreSimulator/Devices/${device}/.*/${exec_name}.app/${exec_name}" | head -n 1 || true)"
        if [ -n "${pid}" ] && [[ "${seen}" != *" ${pid} "* ]]; then
            seen="${seen}${pid} "
            (
                for at in 20 25 25; do
                    sleep "${at}"
                    kill -0 "${pid}" 2> /dev/null || exit 0
                    stamp="$(date +%H%M%S)"
                    sample "${pid}" 3 -file "${diagnostics}/sample-${pid}-${stamp}.txt" > /dev/null 2>&1 || true
                    xcrun simctl io "${device}" screenshot "${diagnostics}/screen-${pid}-${stamp}.png" > /dev/null 2>&1 || true
                done
            ) &
        fi
        sleep 2
    done
}

# The app's log and any crash report, after a failed run.
capture_diagnostics() {
    echo "time=$(date +%H%M%S) loadavg: $(sysctl -n vm.loadavg 2>&1)" > "${diagnostics}/host-loadavg-failure.txt" || true
    capture_executable_metadata failure || true
    bounded 30 xcrun simctl spawn "${device}" log show --last 15m --style compact \
        --predicate "processImagePath CONTAINS \"${exec_name}\" OR process == \"${exec_name}\"" \
        > "${diagnostics}/app-log.txt" 2>&1 || true
    bounded 30 xcrun simctl spawn "${device}" log show --last 15m --style compact \
        --predicate 'process == "backboardd" OR process == "SpringBoard" OR process == "testmanagerd" OR process == "runningboardd"' \
        > "${diagnostics}/system-log.txt" 2>&1 || true
    cp "${HOME}/Library/Logs/DiagnosticReports/${exec_name}"* "${diagnostics}/" 2> /dev/null || true
    bounded 30 xcrun simctl list > "${diagnostics}/simctl-list.txt" 2>&1 || true
    if [ -n "${warm_up_started}" ]; then
        # Host-side launch services and debugger are outside the simulator's
        # unified log. Start before the original XCTest, not after it fails.
        bounded 60 /usr/bin/log show --start "${warm_up_started}" --style compact \
            --predicate "process == \"xcodebuild\" OR process == \"xctest\" OR process == \"testmanagerd\" OR process == \"DTServiceHub\" OR process == \"debugserver\" OR process BEGINSWITH \"CoreSimulator\" OR (process == \"launchd\" AND eventMessage CONTAINS \"${bundle}\")" \
            > "${diagnostics}/host-launch-log.txt" 2>&1 || true
        if [ -d "${warm_up_result}" ]; then
            bounded 30 xcrun xcresulttool get test-results tests --path "${warm_up_result}" --format json \
                > "${diagnostics}/warm-up-tests.json" 2> "${diagnostics}/warm-up-tests-error.txt" || true
            bounded 30 xcrun xcresulttool get object --legacy --path "${warm_up_result}" --format json \
                > "${diagnostics}/warm-up-result.json" 2> "${diagnostics}/warm-up-result-error.txt" || true
        fi
    fi
}

# Even after install returns, CoreSimulator may not answer the container query immediately. Resolve the installed
# bundle's real data directory within the same readiness budget as launch. XCTest still waits for the geometry probe.
source "${root}/.github/scripts/ios-ui-container-readiness.sh"
launch_budget=240
launch_deadline=$((SECONDS + launch_budget))
ios_ui_resolve_data_container "${device}" "${bundle}" "${launch_deadline}"
if [ -z "${data_container}" ]; then
    capture_diagnostics
    echo "::error::cannot find the simulator data container for ${bundle}"
    exit 1
fi

# SpringBoard can still refuse launches after bootstatus. Allow bounded retries of those requests. A successful
# simctl reply only gives a PID: run 47217354032 still had to build its cold gradient shader in the first XCTest.
# Keep the probe alive until the existing debug geometry dump contains the demo home page, with the same launch
# locale as AppLaunch. A unique name for each attempt prevents a previous launch from satisfying the check.
attempt=0
launched=false
while :; do
    remaining=$((launch_deadline - SECONDS))
    if (( remaining <= 0 )); then
        break
    fi
    attempt=$((attempt + 1))
    layout_name="ui-tests-warm-up-${device}-${attempt}"
    if launch_out="$(bounded "$((remaining < 60 ? remaining : 60))" xcrun simctl launch --terminate-running-process "${device}" "${bundle}" \
        -AnixOpsDemo YES -AnixOpsMode proxy -AnixOpsSection home -AppleLanguages '(zh-Hans)' \
        -terms-accepted-version "${terms}" -AnixOpsGeometry "${layout_name}" 2>&1)"; then
        echo "launch readiness: ${bundle} launched on attempt ${attempt} (${launch_out})"
        launched=true
        break
    fi
    echo "launch readiness: attempt ${attempt} failed: ${launch_out}"
    remaining=$((launch_deadline - SECONDS))
    if (( remaining > 0 )); then
        sleep "$((remaining < 5 ? remaining : 5))"
    fi
done
if [ "${launched}" != true ]; then
    capture_diagnostics
    echo "::error::the simulator could not launch ${bundle} within ${launch_budget} s after boot (${attempt} attempts); last answer: ${launch_out:-none}"
    exit 1
fi

layout="${data_container}/Documents/${layout_name}.layout.json"
layout_budget=60
layout_started="${SECONDS}"
layout_ready=false
while (( SECONDS - layout_started < layout_budget )); do
    if [ -s "${layout}" ] && jq -e --arg page "${layout_name}" '
        .schema == 1 and .platform == "ios" and .page == $page and
        any(.nodes[]; .role == "page-content" and .name == "home" and
            (.frame[2:4] | length == 2 and all(.[]; type == "number" and . > 0)))
    ' "${layout}" > /dev/null; then
        layout_ready=true
        break
    fi
    sleep 1
done
if [ "${layout_ready}" != true ]; then
    cp "${layout}" "${diagnostics}/launch-layout.json" 2> /dev/null || true
    capture_diagnostics
    echo "::error::${bundle} launched but did not lay out the demo home page within ${layout_budget} s"
    exit 1
fi
echo "launch readiness: demo home layout ready after $((SECONDS - layout_started)) s"
if ! bounded 150 python3 -I "${root}/.github/scripts/ios-stop-layout-probe.py" \
    "${device}" "${bundle}" "${data_container}" "${app}/${exec_name}" "${launch_out}"; then
    capture_diagnostics
    echo "::error::could not terminate the layout probe before the XCTest warm-up"
    exit 1
fi

# Run 47584008481 (PR #467), WarmUpTests: the simulator and app were ready (simctl launch answered, demo home laid out
# 7 s later, app not running when XCTest started), yet the Xcode-side launch did nothing for 58 s, logged
# "IDELaunchParametersSnapshot: no debugger version" (DebuggerLLDB.DebuggerVersionStore.StoreError) at +58 s, and timed
# out 30 s later. In passing runs the same line appears 2 s after "Launch" and the launch finishes in about 12 s. So the
# time goes into the host's first use of the debugger (LLDB) after the runner started, not into the simulator. Do that
# first use here, bounded and measured, so the XCTest launch finds it warm.
warm_host_debugger() {
    local started="${SECONDS}" status=0
    echo "debugger readiness: load $(uptime | sed 's/.*load averages*: *//')"
    bounded 120 xcrun lldb --batch -o 'version' > "${diagnostics}/debugger-warm.txt" 2>&1 || status=$?
    echo "debugger readiness: lldb answered with status ${status} after $((SECONDS - started)) s"
    if [ "${status}" -ne 0 ]; then
        cat "${diagnostics}/debugger-warm.txt" || true
        echo "::error::the host debugger (xcrun lldb) did not answer within 120 s (status ${status}); Xcode launches under XCTest depend on it"
        return 1
    fi
}
if ! warm_host_debugger; then
    capture_diagnostics
    exit 1
fi

# While the XCTest launch runs, sample the host side too. Run 47584008481 showed only an idle-looking gap in xcodebuild's
# log; a stack of xcodebuild at +25 s and +55 s, plus the busiest host processes and the load, says what it waits on.
sample_host() {
    local at pid stamp
    for at in 25 30; do
        sleep "${at}"
        pid="$(pgrep -f 'xcodebuild test-without-building' | head -n 1 || true)"
        stamp="$(date +%H%M%S)"
        {
            echo "time=${stamp} uptime: $(uptime)"
            ps -axo pid,ppid,pcpu,etime,comm -r | head -n 15
        } > "${diagnostics}/host-load-${stamp}.txt" 2>&1 || true
        if [ -n "${pid}" ]; then
            sample "${pid}" 3 -file "${diagnostics}/sample-xcodebuild-${stamp}.txt" > /dev/null 2>&1 || true
        fi
    done
}

capture_executable_metadata before-xctest || true
echo "time=$(date +%H%M%S) loadavg: $(sysctl -n vm.loadavg 2>&1)" > "${diagnostics}/host-loadavg-warm-up-start.txt" || true
warm_up_started="$(date '+%Y-%m-%d %H:%M:%S')"
sample_launches &
sampler=$!
sample_host &
host_sampler=$!
trap 'kill "${sampler}" "${host_sampler}" > /dev/null 2>&1 || true; cleanup' EXIT
if ! TEST_RUNNER_ANIXOPS_TERMS="${terms}" TEST_RUNNER_ANIXOPS_BUNDLE="${bundle}" xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination "id=${device}" \
    -parallel-testing-enabled NO \
    -resultBundlePath "${warm_up_result}" \
    -only-testing:NetworkCoreAppUITests/WarmUpTests; then
    capture_diagnostics
    echo "::error::the app cannot launch under XCTest on a fresh simulator (WarmUpTests failed); see ${warm_up_result} and ${diagnostics}"
    exit 1
fi
kill "${sampler}" "${host_sampler}" > /dev/null 2>&1 || true

if ! TEST_RUNNER_ANIXOPS_TERMS="${terms}" TEST_RUNNER_ANIXOPS_BUNDLE="${bundle}" xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination "id=${device}" \
    -parallel-testing-enabled NO \
    -resultBundlePath "${result}" \
    -skip-testing:NetworkCoreAppUITests/WarmUpTests \
    ${only[@]+"${only[@]}"}; then
    capture_diagnostics
    exit 1
fi

#!/usr/bin/env bash
# Runs the iPhone app's UI tests (apps/ios/UITests: the entry checks of docs/ui-ux.md, 入口不变量) in a simulator
# made for this run, against the demo data, unsigned like the screenshots.
# Usage: ios-ui-tests.sh <path to NetworkCoreApp.app> <products directory> <result bundle path> [test ...]
#   The products directory is the one `xcodebuild build-for-testing` filled (it holds the .xctestrun file); the tests
#   run from it without building. Each [test] is an -only-testing filter, e.g.
#   NetworkCoreAppUITests/AccessibilityAuditTests/testDarkTheme, so CI can run parts side by side.
set -euo pipefail

app="$1"
products="$2"
result="$3"
shift 3
only=()
for test in "$@"; do
    only+=("-only-testing:${test}")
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

# The same iPhone as the screenshots, so a layout that hides an entry on that size is caught.
type=""
for name in "iPhone 17" "iPhone 16" "iPhone 15"; do
    if xcrun simctl list devicetypes | grep -q "^${name} ("; then
        type="${name}"
        break
    fi
done
if [ -z "${type}" ]; then
    echo "::error::no known iPhone simulator on this machine"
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

device="$(xcrun simctl create anixops-ui-tests "${type}")"
cleanup() {
    bounded 30 xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
    bounded 30 xcrun simctl delete "${device}" > /dev/null 2>&1 || true
}
trap cleanup EXIT
xcrun simctl bootstatus "${device}" -b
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
launch_budget=240
launch_deadline=$((SECONDS + launch_budget))
data_container=""
for container_attempt in 1 2 3; do
    remaining=$((launch_deadline - SECONDS))
    if (( remaining <= 0 )); then
        break
    fi
    if candidate="$(bounded "$((remaining < 20 ? remaining : 20))" xcrun simctl get_app_container "${device}" "${bundle}" data)" &&
        [ -d "${candidate}" ]; then
        data_container="${candidate}"
        break
    fi
    echo "container readiness: ${bundle} data directory unavailable on attempt ${container_attempt}"
    if (( container_attempt < 3 && launch_deadline - SECONDS > 5 )); then
        sleep 5
    fi
done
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
if ! bounded 22 python3 -I "${root}/.github/scripts/ios-stop-layout-probe.py" \
    "${device}" "${bundle}" "${data_container}" "${app}/${exec_name}" "${launch_out}"; then
    capture_diagnostics
    echo "::error::could not terminate the layout probe before the XCTest warm-up"
    exit 1
fi

capture_executable_metadata before-xctest || true
warm_up_started="$(date '+%Y-%m-%d %H:%M:%S')"
sample_launches &
sampler=$!
trap 'kill "${sampler}" > /dev/null 2>&1 || true; cleanup' EXIT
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
kill "${sampler}" > /dev/null 2>&1 || true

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

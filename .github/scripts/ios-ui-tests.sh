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

device="$(xcrun simctl create anixops-ui-tests "${type}")"
cleanup() {
    xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
    xcrun simctl delete "${device}" > /dev/null 2>&1 || true
}
trap cleanup EXIT
xcrun simctl bootstatus "${device}" -b
# The test target has no target application (apps/ios/project.yml): the app built for this commit is installed
# here and the tests launch it by bundle identifier.
xcrun simctl install "${device}" "${app}"
bundle="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "${app}/Info.plist")"
# No simctl launch warm-up here any more: it launched the app outside XCTest and then slept blindly, so it never
# exercised what the first test pays for on a cold VM (test-runner install, automation session, accessibility
# connection; the first XCTest launch took up to 250 s and its first accessibility snapshot ~27 s even after it).
# The warm-up is the real test NetworkCoreAppUITests/WarmUpTests, run first below in its own invocation.
# xcodebuild hands TEST_RUNNER_-prefixed variables to the test process without the prefix.
# Parallel testing stays off so no simulator clones are made: the warm-up must warm the one simulator the tests use.
warm_up_result="${result%.xcresult}-warm-up.xcresult"
# Evidence for a launch that hangs (run 46496815792: the app reached idle, then its first accessibility snapshot timed
# out; the xcresult alone does not say what the app was doing). Small text files, uploaded with the result bundles:
# stack samples of the app process taken while it runs, simulator screenshots, and the app's unified log afterwards.
diagnostics="${result%.xcresult}-diagnostics"
mkdir -p "${diagnostics}"
exec_name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "${app}/Info.plist")"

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
    xcrun simctl spawn "${device}" log show --last 15m --style compact \
        --predicate "processImagePath CONTAINS \"${exec_name}\" OR process == \"${exec_name}\"" \
        > "${diagnostics}/app-log.txt" 2>&1 || true
    xcrun simctl spawn "${device}" log show --last 15m --style compact \
        --predicate 'process == "backboardd" OR process == "SpringBoard" OR process == "testmanagerd" OR process == "runningboardd"' \
        > "${diagnostics}/system-log.txt" 2>&1 || true
    cp "${HOME}/Library/Logs/DiagnosticReports/${exec_name}"* "${diagnostics}/" 2> /dev/null || true
    xcrun simctl list > "${diagnostics}/simctl-list.txt" 2>&1 || true
}

# `simctl bootstatus -b` returns when the boot is done, but SpringBoard and RunningBoard can still be settling after a
# long data migration (run 46500354433: 2 min 6 s of migration, then the first launch was refused with
# FBSOpenApplicationServiceErrorDomain "RequestDenied" / RBSRequestErrorDomain 5 "Launch failed", and 87 s of the
# warm-up's wall clock passed before the test even started; run 46496815792: the first accessibility snapshot timed
# out). So the first launch is not left to the test: launch the installed app through simctl, check the real result,
# retry within a fixed budget, terminate it, and fail loudly if it never launches. This is a readiness check, not a
# sleep: it returns the moment the simulator accepts a launch.
launch_budget=240
launch_deadline=$(( $(date +%s) + launch_budget ))
attempt=0
ready=false
while [ "$(date +%s)" -lt "${launch_deadline}" ]; do
    attempt=$((attempt + 1))
    # perl's alarm bounds one attempt: macOS has no timeout(1), and a launch into a settling SpringBoard can hang.
    if launch_out="$(perl -e 'alarm 60; exec @ARGV' xcrun simctl launch --terminate-running-process "${device}" "${bundle}" \
        -AnixOpsDemo YES -AnixOpsMode proxy -AnixOpsSection home -terms-accepted-version "${terms}" 2>&1)"; then
        echo "launch readiness: ${bundle} launched on attempt ${attempt} (${launch_out})"
        xcrun simctl terminate "${device}" "${bundle}" > /dev/null 2>&1 || true
        ready=true
        break
    fi
    echo "launch readiness: attempt ${attempt} refused: ${launch_out}"
    sleep 5
done
if [ "${ready}" != true ]; then
    capture_diagnostics
    echo "::error::the simulator refused to launch ${bundle} for ${launch_budget} s after boot (${attempt} attempts); last answer: ${launch_out:-none}"
    exit 1
fi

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

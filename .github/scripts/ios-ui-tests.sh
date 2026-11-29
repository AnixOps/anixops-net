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
# A fresh simulator keeps doing first-boot work after bootstatus returns (LaunchServices registration, dyld caches,
# the accessibility services), and the first launch of an app pays for its install. XCTest's launch time limit covers
# that cold first launch, so the cold launch is made here, outside the tests: launch the app, wait until its process
# is really running, then terminate it and wait until it is gone. Bounded retries; if it never comes up, fail here
# with a clear message instead of in the first test.
app_running() {
    xcrun simctl spawn "${device}" launchctl list 2> /dev/null | grep -q "UIKitApplication:${bundle}\\["
}
warm_up_launch() {
    local waited
    xcrun simctl launch "${device}" "${bundle}" -AnixOpsDemo YES -terms-accepted-version "${terms}" > /dev/null || return 1
    waited=0
    until app_running; do
        waited=$((waited + 1))
        if [ "${waited}" -gt 60 ]; then
            return 1
        fi
        sleep 1
    done
    # Let the first frame and the launch-time services settle before the process is stopped.
    sleep 5
    xcrun simctl terminate "${device}" "${bundle}" || true
    waited=0
    while app_running; do
        waited=$((waited + 1))
        if [ "${waited}" -gt 30 ]; then
            return 1
        fi
        sleep 1
    done
}
warmed=0
for attempt in 1 2 3; do
    if warm_up_launch; then
        warmed=1
        break
    fi
    echo "::warning::warm-up launch ${attempt}/3 of ${bundle} did not come up on ${device}"
    xcrun simctl terminate "${device}" "${bundle}" > /dev/null 2>&1 || true
    sleep 10
done
if [ "${warmed}" -ne 1 ]; then
    echo "::error::${bundle} never launched on a booted simulator after 3 warm-up attempts; the simulator or the app install is broken, not a test"
    exit 1
fi

# xcodebuild hands TEST_RUNNER_-prefixed variables to the test process without the prefix.
TEST_RUNNER_ANIXOPS_TERMS="${terms}" TEST_RUNNER_ANIXOPS_BUNDLE="${bundle}" xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination "id=${device}" \
    -resultBundlePath "${result}" \
    ${only[@]+"${only[@]}"}

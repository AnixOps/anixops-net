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
if ! TEST_RUNNER_ANIXOPS_TERMS="${terms}" TEST_RUNNER_ANIXOPS_BUNDLE="${bundle}" xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination "id=${device}" \
    -parallel-testing-enabled NO \
    -resultBundlePath "${warm_up_result}" \
    -only-testing:NetworkCoreAppUITests/WarmUpTests; then
    echo "::error::the app cannot launch under XCTest on a fresh simulator (WarmUpTests failed); see ${warm_up_result}"
    exit 1
fi

TEST_RUNNER_ANIXOPS_TERMS="${terms}" TEST_RUNNER_ANIXOPS_BUNDLE="${bundle}" xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination "id=${device}" \
    -parallel-testing-enabled NO \
    -resultBundlePath "${result}" \
    -skip-testing:NetworkCoreAppUITests/WarmUpTests \
    ${only[@]+"${only[@]}"}

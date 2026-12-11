#!/usr/bin/env bash
# Runs the Mac app's UI tests (apps/ios/UITests/NetworkCoreMac: the entry checks of docs/ui-ux.md, 入口不变量)
# against the demo data, unsigned like the screenshots.
# Usage: mac-ui-tests.sh <path to AnixOps Net.app> <products directory> <result bundle path> [test ...]
#   The products directory is the one `xcodebuild build-for-testing` filled (it holds the .xctestrun file); the tests
#   run from it without building. Each [test] is an -only-testing filter, e.g.
#   NetworkCoreMacUITests/MacEntryInvariantTests. SystemColourContrastTests is always skipped here: it needs Increase
#   Contrast turned on, and mac-contrast-tests.sh runs it on its own.
set -euo pipefail

app="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
products="$2"
result="$3"
shift 3
only=()
for test in "$@"; do
    only+=("-only-testing:${test}")
done
xctestrun="$(find "${products}" -maxdepth 1 -name 'NetworkCoreMac_macosx*.xctestrun' | head -n 1)"
if [ -z "${xctestrun}" ]; then
    echo "::error::no NetworkCoreMac .xctestrun in ${products}; build-for-testing first"
    exit 1
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
terms="$(grep -o '基准版本 [0-9.]*' "${root}/TERMS.md" | awk '{print $2}')"
if [ -z "${terms}" ]; then
    echo "::error::no 基准版本 in TERMS.md; the tests could not get past the consent screen"
    exit 1
fi

# A copy left running by the screenshots would answer instead of the one the tests launch.
pkill -x "AnixOps Net" || true
# Start from a clean state, as the screenshots do (mac-screenshots.sh, reset_state): stored column layouts and
# window frames of earlier launches must not decide what a test sees.
bundle="com.example.networkcore.macos"
defaults delete "${bundle}" 2>/dev/null || true
rm -rf "${HOME}/Library/Saved Application State/${bundle}.savedState"

# The test target has no target application (apps/ios/project.yml): the tests launch the app built for this
# commit by its path. xcodebuild hands TEST_RUNNER_-prefixed variables to the test process without the prefix.
# The forensic repro tests (AuditReproUITests, issue #377) run on their own, through a filter, not with the product's.
skip=()
if [ "${#only[@]}" -eq 0 ]; then
    skip+=("-skip-testing:AuditReproUITests")
fi
# The feature-parity gate (ParityGateTests) is its own job (apple-mac-parity); it runs only when asked for by name.
parity_skip=("-skip-testing:NetworkCoreMacUITests/ParityGateTests")
for test in "$@"; do
    case "${test}" in *ParityGateTests*) parity_skip=() ;; esac
done
status=0
TEST_RUNNER_ANIXOPS_TERMS="${terms}" TEST_RUNNER_ANIXOPS_APP="${app}" \
    TEST_RUNNER_ANIXOPS_SIDEBAR_LANGUAGE="${TEST_RUNNER_ANIXOPS_SIDEBAR_LANGUAGE:-en}" \
    TEST_RUNNER_ANIXOPS_SIDEBAR_APPEARANCE="${TEST_RUNNER_ANIXOPS_SIDEBAR_APPEARANCE:-light}" \
    xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination 'platform=macOS' \
    -resultBundlePath "${result}" \
    -skip-testing:NetworkCoreMacUITests/SystemColourContrastTests \
    ${skip[@]+"${skip[@]}"} \
    ${parity_skip[@]+"${parity_skip[@]}"} \
    ${only[@]+"${only[@]}"} || status=$?

# Pictures the tests attach (the accessibility audit attaches every page and every element it reports); they
# are exported as plain files with a manifest.json naming each one, next to the result bundle, for the upload.
if [ -d "${result}" ]; then
    xcrun xcresulttool export attachments --path "${result}" --output-path "${result%.xcresult}-attachments" \
        || echo "::warning::could not export the test attachments"
fi
exit "${status}"

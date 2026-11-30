#!/usr/bin/env bash
# Runs SystemColourContrastTests of the Mac UI test target (docs/ui-ux.md, 颜色对比度) with Increase Contrast turned on
# for the runner user, and turns it back off afterwards, whatever the result. Increase Contrast is a system setting on
# macOS, not an appearance name, so the label colours only take their high contrast values while it is on. It is on
# only for this invocation, run after the other UI tests, so no other test or screenshot sees it.
# Usage: mac-contrast-tests.sh <products directory> <result bundle path>
set -euo pipefail

products="$1"
result="$2"
xctestrun="$(find "${products}" -maxdepth 1 -name 'NetworkCoreMac_macosx*.xctestrun' | head -n 1)"
if [ -z "${xctestrun}" ]; then
    echo "::error::no NetworkCoreMac .xctestrun in ${products}; build-for-testing first"
    exit 1
fi

domain="com.apple.universalaccess"
previous="$(defaults read "${domain}" increaseContrast 2>/dev/null || echo unset)"
restore() {
    if [ "${previous}" = "unset" ]; then
        defaults delete "${domain}" increaseContrast 2>/dev/null || true
    elif [ "${previous}" = "1" ]; then
        defaults write "${domain}" increaseContrast -bool true || true
    else
        defaults write "${domain}" increaseContrast -bool false || true
    fi
    killall cfprefsd 2>/dev/null || true
    echo "Increase Contrast restored (was: ${previous})"
}
trap restore EXIT

if ! defaults write "${domain}" increaseContrast -bool true; then
    echo "::error::defaults write ${domain} increaseContrast was refused on this runner"
    exit 1
fi
killall cfprefsd 2>/dev/null || true
sleep 2
now="$(defaults read "${domain}" increaseContrast 2>/dev/null || echo unreadable)"
echo "increaseContrast after the write: ${now}"
if [ "${now}" != "1" ]; then
    echo "::error::Increase Contrast could not be turned on for the runner user (read back: ${now})"
    exit 1
fi

status=0
xcodebuild test-without-building \
    -xctestrun "${xctestrun}" \
    -destination 'platform=macOS' \
    -resultBundlePath "${result}" \
    -only-testing:NetworkCoreMacUITests/SystemColourContrastTests || status=$?
exit "${status}"

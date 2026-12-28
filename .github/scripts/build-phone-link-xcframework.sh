#!/usr/bin/env bash
# Builds crates/phone-link-ffi as apps/ios/Generated/AnixOpsPhoneLink.xcframework, linked by the containing apps only
# (never an extension or the widget; check-extension-isolation.sh). The work is build-client-view-xcframework.sh's,
# see there for the slices and ANIXOPS_PHONE_PREBUILT_DIR. Runs only in GitHub Actions on macOS.
#
# Usage: build-phone-link-xcframework.sh build-target <triple> <out-dir>
#        build-phone-link-xcframework.sh package [all|device|macos|host]
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
ANIXOPS_FRAMEWORK=phone-link exec bash "${root}/.github/scripts/build-client-view-xcframework.sh" "$@"

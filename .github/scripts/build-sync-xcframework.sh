#!/usr/bin/env bash
# Builds crates/client-sync-ffi as apps/ios/Generated/AnixOpsSync.xcframework, which is to be linked by the containing
# apps only (never an extension or the widget; check-extension-isolation.sh). No app links it yet, so the release
# workflows do not call this; CI does, to compile it for every Apple target and record its size
# (docs/architecture/cloud-sync-apple.md §9 step 4). The work is build-client-view-xcframework.sh's, see there for the
# slices and ANIXOPS_SYNC_PREBUILT_DIR. Runs only in GitHub Actions on macOS.
#
# Usage: build-sync-xcframework.sh build-target <triple> <out-dir>
#        build-sync-xcframework.sh package [all|device|macos|host]
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
ANIXOPS_FRAMEWORK=sync exec bash "${root}/.github/scripts/build-client-view-xcframework.sh" "$@"

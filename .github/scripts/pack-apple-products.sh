#!/usr/bin/env bash
# The XCTest runners look for their .xctestrun at the root of Products.
# Retain the whole platform directory, executable modes and symlinks.
set -euo pipefail
out="${RUNNER_TEMP:?}"
cd "${1:?expected the Xcode Build directory}"
tar -cf - Products/Debug-iphonesimulator Products/NetworkCoreApp_iphonesimulator*.xctestrun \
  | gzip -1 > "${out}/ios-products.tgz"
tar -cf - Products/Debug Products/NetworkCoreMac_macosx*.xctestrun \
  | gzip -1 > "${out}/macos-products.tgz"

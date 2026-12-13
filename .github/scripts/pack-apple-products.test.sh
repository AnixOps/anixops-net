#!/usr/bin/env bash
# Exercise the same archive layout on Linux even when the PR defers macOS.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT
products="${tmp}/Build/Products"
mkdir -p "${products}/Debug/AnixOps Net.app" "${products}/Debug-iphonesimulator/NetworkCoreApp.app"
touch "${products}/NetworkCoreMac_macosx26.xctestrun" "${products}/NetworkCoreApp_iphonesimulator26.xctestrun"
touch "${products}/Debug/AnixOps Net.app/cli"
chmod +x "${products}/Debug/AnixOps Net.app/cli"
ln -s cli "${products}/Debug/AnixOps Net.app/link"
export RUNNER_TEMP="${tmp}"
bash "${here}/pack-apple-products.sh" "${tmp}/Build"
for platform in ios macos; do
  mkdir "${tmp}/${platform}"
  tar -C "${tmp}/${platform}" -xzf "${tmp}/${platform}-products.tgz"
done
test -d "${tmp}/ios/Products/Debug-iphonesimulator/NetworkCoreApp.app"
test -f "${tmp}/ios/Products/NetworkCoreApp_iphonesimulator26.xctestrun"
test ! -e "${tmp}/ios/Products/Debug"
test -L "${tmp}/macos/Products/Debug/AnixOps Net.app/link"
test -x "${tmp}/macos/Products/Debug/AnixOps Net.app/link"
test -f "${tmp}/macos/Products/NetworkCoreMac_macosx26.xctestrun"
test ! -e "${tmp}/macos/Products/Debug-iphonesimulator"
rm "${products}/NetworkCoreMac_macosx26.xctestrun"
if bash "${here}/pack-apple-products.sh" "${tmp}/Build" 2>/dev/null; then
  echo "::error::accepted a missing XCTest manifest"
  exit 1
fi

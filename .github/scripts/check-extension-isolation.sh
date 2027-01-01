#!/usr/bin/env bash
# The shared-layer library (AnixOpsView.framework, NetworkCoreView) belongs to the apps only. The Packet Tunnel
# extension, the macOS system extension and the widget run under a system memory limit and must not carry it
# (docs/architecture/apple-client-view.md 2.5). The phone link (AnixOpsPhoneLink.framework, NetworkCorePhoneLink)
# belongs to the iOS app only: it listens for paired computers in the app process, never in an extension
# (docs/mcp-mobile.md). Configuration sync (AnixOpsSync.framework, NetworkCoreSync) belongs to the apps only: its key
# derivation needs more memory than an extension has (docs/architecture/cloud-sync-apple.md 7); no app links it yet,
# so nothing is asserted about the app's copy. A failure here fails the Apple job; there is no skip.
#
# Usage: check-extension-isolation.sh source
#          Static: project.yml dependencies and sources of the extension targets, and the Swift sources they share.
#        check-extension-isolation.sh product <ios|macos> <app bundle>
#          Built product: no extension bundle contains or links any of the libraries, the app contains exactly one copy of
#          the shared layer, the iOS app exactly one of the phone link and the Mac app none.
#          Prints the byte size of every Mach-O it looks at (the recorded footprint; there is no stored baseline yet).
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
project="${root}/apps/ios/project.yml"
sources="${root}/apps/ios/Sources"
extension_targets=(NetworkCorePacketTunnel NetworkCoreMacTunnel NetworkCoreWidget)
# Source directories that extension targets compile, directly or through a shared copy.
shared_dirs=(NetworkCorePacketTunnel NetworkCoreMacTunnel NetworkCoreWidget NetworkCoreShared NetworkCoreBridge)
pattern='NetworkCoreView|AnixOpsView|anixops_view_|NetworkCorePhoneLink|AnixOpsPhone|anixops_phone_|NetworkCoreSync|AnixOpsSync|anixops_sync_'

fail() {
  echo "::error::$*"
  exit 1
}

check_source() {
  [[ -f "${project}" ]] || fail "missing ${project}"
  local target block
  for target in "${extension_targets[@]}"; do
    block="$(awk -v name="  ${target}:" '$0 == name {found=1; next} found && /^  [A-Za-z]/ {exit} found {print}' "${project}")"
    [[ -n "${block}" ]] || fail "target ${target} not found in apps/ios/project.yml"
    if grep -Eq "${pattern}" <<< "${block}"; then
      fail "${target} depends on an app-only library (apps/ios/project.yml)"
    fi
    # The extension must not compile a file of the app that imports the library either.
    if grep -E 'path: .*NetworkCoreView|path: .*NetworkCorePhoneLink|path: .*NetworkCoreSync|path: .*NetworkCoreAppHost$|path: .*NetworkCoreApp$' <<< "${block}"; then
      fail "${target} compiles a whole app directory (apps/ios/project.yml)"
    fi
    local file
    while IFS= read -r file; do
      if [[ -f "${root}/apps/ios/${file}" ]] && grep -Eq "${pattern}" "${root}/apps/ios/${file}"; then
        fail "${target} compiles ${file}, which uses an app-only library"
      fi
    done < <(grep -oE 'path: Sources/[^ ]+\.swift' <<< "${block}" | sed 's/^path: //' || true)
  done
  local dir
  for dir in "${shared_dirs[@]}"; do
    [[ -d "${sources}/${dir}" ]] || continue
    if grep -rEn "${pattern}" "${sources}/${dir}"; then
      fail "Sources/${dir} refers to an app-only library"
    fi
  done
  # NetworkCoreBridge is linked by every extension: it must not depend on the library, in the package manifest either.
  block="$(awk '/name: "NetworkCoreBridge",/{f=1} f{print} f&&/\),/{exit}' "${root}/apps/ios/Package.swift")"
  if grep -Eq "${pattern}" <<< "${block}"; then
    fail "NetworkCoreBridge depends on an app-only library (apps/ios/Package.swift)"
  fi
  echo "extension isolation (source): ${extension_targets[*]} and ${shared_dirs[*]} do not use the app-only libraries"
}

# Mach-O files of a bundle, one per line: the main executable and anything next to it with the same prefix.
macho_files() {
  local dir="$1" name="$2"
  find "${dir}" -maxdepth 1 -type f -name "${name}*" -print
}

size_of() {
  stat -f '%z' "$1"
}

check_extension() {
  local bundle="$1" executables="$2" name="$3"
  [[ -d "${bundle}" ]] || fail "missing built extension ${bundle}"
  # Output captured or read to the end, never piped to `grep -q`: a match would end the pipe early and pipefail could
  # hide it.
  if [[ -n "$(find "${bundle}" \( -iname 'AnixOpsView*' -o -iname 'libanixops_view*' \) -print)" ]]; then
    fail "${bundle} contains the shared-layer library"
  fi
  if [[ -n "$(find "${bundle}" \( -iname 'AnixOpsPhone*' -o -iname 'libanixops_phone*' \) -print)" ]]; then
    fail "${bundle} contains the phone link library"
  fi
  if [[ -n "$(find "${bundle}" \( -iname 'AnixOpsSync*' -o -iname 'libanixops_sync*' \) -print)" ]]; then
    fail "${bundle} contains the configuration sync library"
  fi
  local file total=0
  while IFS= read -r file; do
    if otool -L "${file}" 2>/dev/null | awk '/AnixOpsView/ { found = 1 } END { exit !found }'; then
      fail "${file} links AnixOpsView"
    fi
    if nm "${file}" 2>/dev/null | awk '/_anixops_view_/ { found = 1 } END { exit !found }'; then
      fail "${file} has shared-layer symbols"
    fi
    if otool -L "${file}" 2>/dev/null | awk '/AnixOpsPhone/ { found = 1 } END { exit !found }'; then
      fail "${file} links AnixOpsPhoneLink"
    fi
    if nm "${file}" 2>/dev/null | awk '/_anixops_phone_/ { found = 1 } END { exit !found }'; then
      fail "${file} has phone link symbols"
    fi
    if otool -L "${file}" 2>/dev/null | awk '/AnixOpsSync/ { found = 1 } END { exit !found }'; then
      fail "${file} links AnixOpsSync"
    fi
    if nm "${file}" 2>/dev/null | awk '/_anixops_sync_/ { found = 1 } END { exit !found }'; then
      fail "${file} has configuration sync symbols"
    fi
    echo "  ${file##*/}: $(size_of "${file}") bytes"
    total=$((total + $(size_of "${file}")))
  done < <(macho_files "${executables}" "${name}")
  [[ "${total}" -gt 0 ]] || fail "no executable found for ${bundle}"
  echo "extension ${bundle##*/}: ${total} bytes in total, no app-only library"
}

check_product() {
  local platform="$1" app="$2"
  [[ -d "${app}" ]] || fail "missing built app ${app}"
  local frameworks main_dir
  if [[ "${platform}" == macos ]]; then
    frameworks="${app}/Contents/Frameworks"
    main_dir="${app}/Contents/MacOS"
    local bundle
    for bundle in "${app}"/Contents/Library/SystemExtensions/*.systemextension; do
      [[ -d "${bundle}" ]] || fail "no system extension in ${app}"
      # The executable is named by CFBundleExecutable (the bundle ID), not by the bundle's folder name.
      check_extension "${bundle}" "${bundle}/Contents/MacOS" \
        "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "${bundle}/Contents/Info.plist")" || exit 1
    done
  else
    frameworks="${app}/Frameworks"
    main_dir="${app}"
  fi
  local appex name
  for appex in "${app}"/PlugIns/*.appex "${app}"/Contents/PlugIns/*.appex; do
    [[ -d "${appex}" ]] || continue
    name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "${appex}/Info.plist")"
    if [[ "${platform}" == macos ]]; then
      check_extension "${appex}" "${appex}/Contents/MacOS" "${name}"
    else
      check_extension "${appex}" "${appex}" "${name}"
    fi
  done
  local copies
  copies="$(find "${app}" -name 'AnixOpsView.framework' -type d -not -path '*/PlugIns/*' -not -path '*/SystemExtensions/*' | wc -l | tr -d ' ')"
  if [[ "${copies}" != 1 ]]; then
    find "${app}" -maxdepth 4 -name '*.framework' -print
    fail "the app must contain exactly one AnixOpsView.framework, found ${copies}"
  fi
  [[ -d "${frameworks}/AnixOpsView.framework" ]] || fail "AnixOpsView.framework is not in ${frameworks}"
  local binary="${frameworks}/AnixOpsView.framework/AnixOpsView"
  [[ "${platform}" == macos ]] && binary="${frameworks}/AnixOpsView.framework/Versions/A/AnixOpsView"
  # The phone link: one copy in the iOS app, none in the Mac app (a Mac is the computer side of the link).
  local phone_copies phone_expected=1
  [[ "${platform}" == macos ]] && phone_expected=0
  phone_copies="$(find "${app}" -name 'AnixOpsPhoneLink.framework' -type d -not -path '*/PlugIns/*' -not -path '*/SystemExtensions/*' | wc -l | tr -d ' ')"
  if [[ "${phone_copies}" != "${phone_expected}" ]]; then
    find "${app}" -maxdepth 4 -name '*.framework' -print
    fail "the ${platform} app must contain ${phone_expected} AnixOpsPhoneLink.framework, found ${phone_copies}"
  fi
  if [[ "${platform}" == ios && ! -d "${frameworks}/AnixOpsPhoneLink.framework" ]]; then
    fail "AnixOpsPhoneLink.framework is not in ${frameworks}"
  fi
  local framework_size main_size=0 file
  framework_size="$(size_of "${binary}")"
  while IFS= read -r file; do
    main_size=$((main_size + $(size_of "${file}")))
  done < <(find "${main_dir}" -maxdepth 1 -type f \( -name 'NetworkCoreApp*' -o -name 'AnixOps Net*' \) -print)
  echo "app (${platform}): main program ${main_size} bytes, AnixOpsView.framework ${framework_size} bytes, together $((main_size + framework_size)) bytes"
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    {
      echo "### Shared-layer library footprint (${platform}, Debug build)"
      echo "- app main program: ${main_size} bytes"
      echo "- AnixOpsView.framework: ${framework_size} bytes"
      echo "- extensions: no copy, no link, no symbols (shared layer, phone link and configuration sync)"
    } >> "${GITHUB_STEP_SUMMARY}"
  fi
}

case "${1:-}" in
  source) check_source ;;
  product)
    [[ "${2:-}" == ios || "${2:-}" == macos ]] || fail "usage: check-extension-isolation.sh product <ios|macos> <app bundle>"
    check_product "$2" "${3:?usage: check-extension-isolation.sh product <ios|macos> <app bundle>}"
    ;;
  *) fail "usage: check-extension-isolation.sh source | product <ios|macos> <app bundle>" ;;
esac

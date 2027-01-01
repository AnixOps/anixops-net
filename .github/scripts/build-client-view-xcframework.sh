#!/usr/bin/env bash
# Builds crates/client-view-ffi (the shared layer's C interface, docs/architecture/apple-client-view.md 2.3) as a
# dynamic framework and packages it as apps/ios/Generated/AnixOpsView.xcframework, which Package.swift declares as the
# binary target AnixOpsViewRust. The dynamic framework carries its own Rust standard library, so it cannot clash with
# the static engine library the apps also link. Runs only in GitHub Actions on macOS; the output is never committed.
#
# Usage: build-client-view-xcframework.sh build-target <triple> <out-dir>
#        build-client-view-xcframework.sh package [all|device|macos|host]
#   build-target: only cargo-builds the library for one target and copies libanixops_view_ffi.dylib to
#                 <out-dir>/<triple>/release/. CI runs it in every leg of apple-ios-runtime; it needs no kernel checkout.
#   package all:  iPhone, simulator and universal macOS slices (the Xcode jobs).
#   package device|macos: the iPhone slice, or the universal macOS slice (the release workflows, which call this through
#                 build-ios-runtime-xcframework.sh).
#   package host: a macOS slice for the runner's own architecture (the Swift package job, which runs `swift test`).
#
# ANIXOPS_VIEW_PREBUILT_DIR (optional): package <dir>/<triple>/release/libanixops_view_ffi.dylib instead of building.
#
# ANIXOPS_FRAMEWORK=phone-link (set by build-phone-link-xcframework.sh) builds crates/phone-link-ffi (the phone's side
# of the MCP link, docs/mcp-mobile.md) the same way, as apps/ios/Generated/AnixOpsPhoneLink.xcframework (binary target
# AnixOpsPhoneRust); its prebuilt directory is ANIXOPS_PHONE_PREBUILT_DIR and its library libanixops_phone_link.dylib.
#
# ANIXOPS_FRAMEWORK=sync (set by build-sync-xcframework.sh) builds crates/client-sync-ffi (configuration sync,
# docs/architecture/cloud-sync-apple.md) as apps/ios/Generated/AnixOpsSync.xcframework and records its size; no app
# links it yet. Its prebuilt directory is ANIXOPS_SYNC_PREBUILT_DIR and its library libanixops_sync.dylib.
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
framework="${ANIXOPS_FRAMEWORK:-view}"
case "${framework}" in
  view)
    lib=libanixops_view_ffi.dylib
    crate=client-view-ffi
    name=AnixOpsView
    bundle_id=com.example.networkcore.view
    header_name=anixops_view.h
    prebuilt_var=ANIXOPS_VIEW_PREBUILT_DIR
    ;;
  phone-link)
    lib=libanixops_phone_link.dylib
    crate=phone-link-ffi
    name=AnixOpsPhoneLink
    bundle_id=com.example.networkcore.phone-link
    header_name=anixops_phone.h
    prebuilt_var=ANIXOPS_PHONE_PREBUILT_DIR
    symbol_prefix=anixops_phone_
    ;;
  sync)
    lib=libanixops_sync.dylib
    crate=client-sync-ffi
    name=AnixOpsSync
    bundle_id=com.example.networkcore.sync
    header_name=anixops_sync.h
    prebuilt_var=ANIXOPS_SYNC_PREBUILT_DIR
    symbol_prefix=anixops_sync_
    ;;
  *)
    echo "::error::ANIXOPS_FRAMEWORK must be view, phone-link or sync"
    exit 2
    ;;
esac
header="${root}/crates/${crate}/include/${header_name}"

device_target=aarch64-apple-ios
sim_targets=(aarch64-apple-ios-sim x86_64-apple-ios)
mac_targets=(aarch64-apple-darwin x86_64-apple-darwin)

# Matches the apps' deployment targets. Small and thin-LTO, for this crate only (the workspace profile is untouched).
export IPHONEOS_DEPLOYMENT_TARGET=17.0
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_PROFILE_RELEASE_LTO=thin
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_DEBUG=0
export CARGO_PROFILE_RELEASE_OPT_LEVEL=s
# The crate must be able to turn a panic into an error answer (it uses catch_unwind), so abort is never set here.
export CARGO_PROFILE_RELEASE_PANIC=unwind

build_one() {
  local target="$1"
  rustup target add "${target}"
  cargo build --locked --release --manifest-path "${root}/Cargo.toml" -p "${crate}" --lib --target "${target}"
}

built_lib() {
  echo "${root}/target/$1/release/${lib}"
}

mode="${1:-}"
case "${mode}" in
  build-target)
    target="${2:?usage: build-client-view-xcframework.sh build-target <triple> <out-dir>}"
    dest="${3:?usage: build-client-view-xcframework.sh build-target <triple> <out-dir>}"
    build_one "${target}"
    mkdir -p "${dest}/${target}/release"
    cp "$(built_lib "${target}")" "${dest}/${target}/release/${lib}"
    ls -l "${dest}/${target}/release/${lib}"
    exit 0
    ;;
  package) ;;
  *)
    echo "::error::usage: build-client-view-xcframework.sh build-target <triple> <out-dir> | package [all|device|macos|host]"
    exit 2
    ;;
esac

slices="${2:-all}"
case "${slices}" in
  all) targets=("${device_target}" "${sim_targets[@]}" "${mac_targets[@]}") ;;
  device) targets=("${device_target}") ;;
  macos) targets=("${mac_targets[@]}") ;;
  host)
    case "$(uname -m)" in
      arm64) mac_targets=(aarch64-apple-darwin) ;;
      *) mac_targets=(x86_64-apple-darwin) ;;
    esac
    targets=("${mac_targets[@]}")
    ;;
  *)
    echo "::error::package slices must be all, device, macos or host"
    exit 2
    ;;
esac

# source_lib <triple>: the library of one target, from the prebuilt directory or from a build here.
source_lib() {
  local target="$1"
  local prebuilt_dir="${!prebuilt_var:-}"
  if [[ -n "${prebuilt_dir}" ]]; then
    local prebuilt="${prebuilt_dir}/${target}/release/${lib}"
    [[ -f "${prebuilt}" ]] || { echo "::error::prebuilt ${lib} missing for ${target} in ${prebuilt_dir}"; exit 1; }
    echo "${prebuilt}"
  else
    build_one "${target}" >&2
    built_lib "${target}"
  fi
}

work="${RUNNER_TEMP:-${root}/target}/anixops-${framework}-framework"
out="${root}/apps/ios/Generated/${name}.xcframework"
rm -rf "${work}" "${out}"
mkdir -p "${work}" "$(dirname "${out}")"

# join <slice> <triple>...: one dylib for the slice, a universal one when it has several architectures.
join() {
  local slice="$1"
  shift
  local inputs=() target
  for target in "$@"; do
    inputs+=("$(source_lib "${target}")")
  done
  mkdir -p "${work}/${slice}"
  if [[ "${#inputs[@]}" -gt 1 ]]; then
    lipo -create "${inputs[@]}" -output "${work}/${slice}/${lib}"
  else
    cp "${inputs[0]}" "${work}/${slice}/${lib}"
  fi
}

write_plist() {
  local path="$1" platform="$2" minimum
  if [[ "${platform}" == macos ]]; then
    minimum='<key>LSMinimumSystemVersion</key><string>14.0</string>'
  else
    minimum='<key>MinimumOSVersion</key><string>17.0</string>'
  fi
  cat > "${path}" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleExecutable</key><string>${name}</string>
  <key>CFBundleIdentifier</key><string>${bundle_id}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${name}</string>
  <key>CFBundlePackageType</key><string>FMWK</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  ${minimum}
</dict>
</plist>
PLIST
}

write_modulemap() {
  printf 'framework module %s {\n    header "%s"\n    export *\n}\n' "${name}" "${header_name}" > "$1"
}

# check_exports <slice> <binary>: the functions the framework must export, no more and no fewer.
check_exports() {
  local slice="$1" binary="$2" found="${work}/$1-exports.txt" expected="${work}/$1-expected.txt"
  if [[ "${framework}" == view ]]; then
    printf '%s\n' _anixops_mesh_connection _anixops_view_abi_version _anixops_view_free _anixops_view_invoke \
      | LC_ALL=C sort > "${expected}"
  else
    # Every function the header declares.
    sed -nE 's/^[A-Za-z0-9_]+ \*?('"${symbol_prefix}"'[a-z_]+)\(.*/_\1/p' "${header}" | LC_ALL=C sort > "${expected}"
    if [[ ! -s "${expected}" ]]; then
      echo "::error::no function declarations read from ${header}"
      exit 1
    fi
  fi
  nm -gU "${binary}" | awk '$NF ~ /^_anixops_/ { print $NF }' | LC_ALL=C sort > "${found}"
  if ! diff "${expected}" "${found}"; then
    echo "::error::${slice}: ${name} does not export exactly the expected functions (< expected, > exported)"
    exit 1
  fi
}

# frame <slice> <ios|macos>: ${name}.framework from ${work}/<slice>/<lib>. iOS frameworks are flat, macOS ones versioned.
frame() {
  local slice="$1" platform="$2"
  local fw="${work}/${slice}/${name}.framework" binary="${work}/${slice}/${lib}"
  local content id
  strip -x "${binary}"
  if [[ "${platform}" == macos ]]; then
    content="${fw}/Versions/A"
    id="@rpath/${name}.framework/Versions/A/${name}"
    mkdir -p "${content}/Headers" "${content}/Modules" "${content}/Resources"
    write_plist "${content}/Resources/Info.plist" macos
    ln -s A "${fw}/Versions/Current"
    ln -s "Versions/Current/${name}" "${fw}/${name}"
    ln -s Versions/Current/Headers "${fw}/Headers"
    ln -s Versions/Current/Modules "${fw}/Modules"
    ln -s Versions/Current/Resources "${fw}/Resources"
  else
    content="${fw}"
    id="@rpath/${name}.framework/${name}"
    mkdir -p "${content}/Headers" "${content}/Modules"
    write_plist "${content}/Info.plist" ios
  fi
  cp "${binary}" "${content}/${name}"
  install_name_tool -id "${id}" "${content}/${name}"
  cp "${header}" "${content}/Headers/${header_name}"
  write_modulemap "${content}/Modules/module.modulemap"
  # Ad hoc: install_name_tool and strip invalidate the linker's signature, and Xcode signs again when it embeds.
  codesign --force --sign - "${fw}"

  # The measured size, and what the library needs from the system (reviewed for the App Store privacy manifest, see
  # docs/manual-intervention.md).
  ls -l "${content}/${name}"
  size -m "${content}/${name}" | tail -n 3
  check_exports "${slice}" "${content}/${name}"
  echo "${slice}: undefined symbols that name a system API (privacy manifest review):"
  nm -u "${content}/${name}" | grep -w -E '_(stat|fstat|lstat|statfs|getattrlist|mach_absolute_time|clock_gettime|getrusage|sysctl|fcntl|open|read)' | sort -u || true
  # No dependency on another dylib of ours: the library must stand alone.
  # The first line is the file's own name. awk reads to the end: `grep -q` in a pipe could hide a match (pipefail).
  if otool -L "${content}/${name}" \
    | awk 'NR > 1 && tolower($0) ~ /networkcore|anixops_engine|engine_embedded/ { found = 1 } END { exit !found }'; then
    echo "::error::${slice}: ${name} links the engine runtime"
    exit 1
  fi
  # docs/architecture/cloud-sync-apple.md §7: the size is an open question, so it is recorded, not limited. The library
  # is not dead-stripped further when an app embeds it, so this is about what the app grows by.
  if [[ "${framework}" == sync ]]; then
    local line
    line="${name}.framework ${slice} ($(lipo -archs "${content}/${name}")): $(wc -c < "${content}/${name}" | tr -d ' ') bytes"
    echo "size: ${line}"
    if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
      echo "- ${line}" >> "${GITHUB_STEP_SUMMARY}"
    fi
  fi
  args+=(-framework "${fw}")
}

args=()
if [[ "${framework}" == sync && -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  echo "### AnixOpsSync framework size (Release, stripped; not linked by any app yet)" >> "${GITHUB_STEP_SUMMARY}"
fi
if [[ "${slices}" == all || "${slices}" == device ]]; then
  join device "${device_target}"
  frame device ios
fi
if [[ "${slices}" == all ]]; then
  join simulator "${sim_targets[@]}"
  frame simulator ios
fi
if [[ "${slices}" != device ]]; then
  join macos "${mac_targets[@]}"
  frame macos macos
fi

xcodebuild -create-xcframework "${args[@]}" -output "${out}"
echo "Built ${out} (${slices})"
du -sh "${work}"/*/"${name}.framework"

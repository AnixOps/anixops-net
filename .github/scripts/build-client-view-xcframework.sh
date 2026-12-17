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
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
lib=libanixops_view_ffi.dylib
crate=client-view-ffi
name=AnixOpsView
bundle_id=com.example.networkcore.view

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
  if [[ -n "${ANIXOPS_VIEW_PREBUILT_DIR:-}" ]]; then
    local prebuilt="${ANIXOPS_VIEW_PREBUILT_DIR}/${target}/release/${lib}"
    [[ -f "${prebuilt}" ]] || { echo "::error::prebuilt ${lib} missing for ${target} in ${ANIXOPS_VIEW_PREBUILT_DIR}"; exit 1; }
    echo "${prebuilt}"
  else
    build_one "${target}" >&2
    built_lib "${target}"
  fi
}

work="${RUNNER_TEMP:-${root}/target}/anixops-view-framework"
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
  printf 'framework module %s {\n    header "anixops_view.h"\n    export *\n}\n' "${name}" > "$1"
}

# frame <slice> <ios|macos>: AnixOpsView.framework from ${work}/<slice>/<lib>. iOS frameworks are flat, macOS ones versioned.
frame() {
  local slice="$1" platform="$2"
  local fw="${work}/${slice}/${name}.framework" binary="${work}/${slice}/${lib}" header="${root}/crates/client-view-ffi/include/anixops_view.h"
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
  cp "${header}" "${content}/Headers/anixops_view.h"
  write_modulemap "${content}/Modules/module.modulemap"
  # Ad hoc: install_name_tool and strip invalidate the linker's signature, and Xcode signs again when it embeds.
  codesign --force --sign - "${fw}"

  # The measured size, and what the library needs from the system (reviewed for the App Store privacy manifest, see
  # docs/manual-intervention.md).
  ls -l "${content}/${name}"
  size -m "${content}/${name}" | tail -n 3
  nm -gU "${content}/${name}" | grep -E ' _anixops_(view_(abi_version|invoke|free)|mesh_connection)$' | sort > "${work}/${slice}-exports.txt"
  if [[ "$(wc -l < "${work}/${slice}-exports.txt" | tr -d ' ')" != 4 ]]; then
    echo "::error::${slice}: ${name} does not export exactly the four expected functions"
    cat "${work}/${slice}-exports.txt"
    exit 1
  fi
  echo "${slice}: undefined symbols that name a system API (privacy manifest review):"
  nm -u "${content}/${name}" | grep -w -E '_(stat|fstat|lstat|statfs|getattrlist|mach_absolute_time|clock_gettime|getrusage|sysctl|fcntl|open|read)' | sort -u || true
  # No dependency on another dylib of ours: the library must stand alone.
  if otool -L "${content}/${name}" | tail -n +2 | grep -q -i -E 'networkcore|anixops_engine|engine_embedded'; then
    echo "::error::${slice}: ${name} links the engine runtime"
    exit 1
  fi
  args+=(-framework "${fw}")
}

args=()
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

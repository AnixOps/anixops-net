#!/usr/bin/env bash
# Builds engine-embedded (which includes node-import) as one static XCFramework. The iOS and
# macOS packet tunnels run the tunnel with it; the containing apps use it for subscription import
# and the HTTP delay test. Runs only in GitHub Actions on macos-26; the output is never committed.
# The crate comes from the kernel commit pinned in Cargo.toml and is built inside that kernel
# checkout with the kernel's own Cargo.lock (see kernel-root.sh).
#
# Usage: build-ios-runtime-xcframework.sh [device|macos|all]
#        build-ios-runtime-xcframework.sh build-target <triple> <out-dir>
#   device: iPhone slice only (archive and upload)
#   macos:  universal macOS slice only (Developer ID archive)
#   all:    iPhone, simulator and universal macOS slices (default, CI Xcode build)
#   build-target: only cargo-builds engine-embedded for one target (same flags as above, no packaging) and copies
#           libengine_embedded.a to <out-dir>/<triple>/release/. CI runs one leg per target in parallel (the
#           apple-ios-runtime job) and the Xcode jobs package the downloaded libraries through
#           NETWORKCORE_RUNTIME_PREBUILT_DIR; building the five targets serially in each of those jobs took
#           26 min per job on a Rust cache miss (run 47646194170).
#
# NETWORKCORE_RUNTIME_PREBUILT_DIR (optional): skip the cargo build and package
# <dir>/<target>/release/libengine_embedded.a instead. A downstream build uses it for a runtime
# library that links engine-embedded from the same kernel commit and adds outbounds with
# engine_embedded::protocols::register_extra_outbound; the C ABI and headers stay the kernel's.
#
# Output: apps/ios/Generated/NetworkCoreRuntime.xcframework, whose headers expose two Clang
# modules: NetworkCoreRuntimeC (tunnel runtime and delay test) and NetworkCoreImportC (the
# node-import C ABI, whose symbols the engine-embedded library carries).
# The packaging modes also build apps/ios/Generated/AnixOpsView.xcframework (crates/client-view-ffi, see
# build-client-view-xcframework.sh) and AnixOpsPhoneLink.xcframework (crates/phone-link-ffi, see
# build-phone-link-xcframework.sh) for the same slices.
set -euo pipefail

slices="${1:-all}"
case "${slices}" in
  device | macos | all) ;;
  build-target)
    single_target="${2:?usage: build-ios-runtime-xcframework.sh build-target <triple> <out-dir>}"
    single_out="${3:?usage: build-ios-runtime-xcframework.sh build-target <triple> <out-dir>}"
    ;;
  *)
    echo "::error::usage: build-ios-runtime-xcframework.sh [device|macos|all|build-target <triple> <out-dir>]"
    exit 2
    ;;
esac

root="$(git rev-parse --show-toplevel)"
kernel="$(bash "${root}/.github/scripts/kernel-root.sh")"
# One target dir per kernel commit: a restored cache from an older pin can otherwise leave stale
# artifacts of unchanged-looking kernel crates next to the new checkout.
target_dir="${root}/target/kernel-$(basename "${kernel}")"
echo "Kernel checkout: ${kernel}"
# The app refuses a runtime whose handshake differs from its own constants; fail here, not on a device.
bash "${root}/.github/scripts/ios-runtime-handshake.sh" "${kernel}"

device_target=aarch64-apple-ios
sim_targets=(aarch64-apple-ios-sim x86_64-apple-ios)
mac_targets=(aarch64-apple-darwin x86_64-apple-darwin)
case "${slices}" in
  device) targets=("${device_target}") ;;
  macos) targets=("${mac_targets[@]}") ;;
  all) targets=("${device_target}" "${sim_targets[@]}" "${mac_targets[@]}") ;;
  build-target) targets=("${single_target}") ;;
esac

# Needed on every path that runs cargo; with prebuilt runtime libraries the framework build adds its own targets.
rustup target add "${targets[@]}"

# Matches the apps' deployment targets; release settings keep the extension binary small.
export IPHONEOS_DEPLOYMENT_TARGET=17.0
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_PROFILE_RELEASE_LTO=thin
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_DEBUG=0
# rquickjs (MITM scripts) ships no iOS bindings; bindgen generates them against the matching SDK.
if [[ "${slices}" != macos && "${single_target:-}" != *-apple-darwin ]]; then
  export BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios="-isysroot $(xcrun --sdk iphoneos --show-sdk-path)"
  simulator_sdk="$(xcrun --sdk iphonesimulator --show-sdk-path)"
  export BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios_sim="-isysroot ${simulator_sdk}"
  export BINDGEN_EXTRA_CLANG_ARGS_x86_64_apple_ios="-isysroot ${simulator_sdk}"
fi

# The engine lists `mesh_auto_address` (a user-added network may leave its virtual address empty) only in a build with
# `profile-auto-address`. The kernel is built on its own here, so the workspace's feature list (Cargo.toml) does not
# reach it: both cargo builds below pass the feature.
if [[ "${slices}" == build-target ]]; then
  cargo build --locked --release --manifest-path "${kernel}/Cargo.toml" --target-dir "${target_dir}" \
    -p engine-embedded --lib --features profile-auto-address --target "${single_target}"
  mkdir -p "${single_out}/${single_target}/release"
  cp "${target_dir}/${single_target}/release/libengine_embedded.a" "${single_out}/${single_target}/release/"
  ls -l "${single_out}/${single_target}/release/"
  # The macOS legs also build the MCP program, so the Xcode jobs need no cargo build at all.
  if [[ "${single_target}" == *-apple-darwin ]]; then
    bash "${root}/.github/scripts/build-macos-mcp.sh" build-target "${single_target}" "${single_out}"
  fi
  exit 0
fi

if [[ -n "${NETWORKCORE_RUNTIME_PREBUILT_DIR:-}" ]]; then
  target_dir="${NETWORKCORE_RUNTIME_PREBUILT_DIR}"
  for target in "${targets[@]}"; do
    if [[ ! -f "${target_dir}/${target}/release/libengine_embedded.a" ]]; then
      echo "::error::prebuilt runtime library missing for ${target} in ${target_dir}"
      exit 1
    fi
  done
  echo "Using prebuilt runtime libraries from ${target_dir}"
else
  for target in "${targets[@]}"; do
    cargo build --locked --release --manifest-path "${kernel}/Cargo.toml" --target-dir "${target_dir}" \
      -p engine-embedded --lib --features profile-auto-address --target "${target}"
  done
fi

# package <artifact dir> <library file> <xcframework name> <header path>:<module>...
package() {
  local artifact_dir="$1" lib="$2" name="$3"
  shift 3
  local out="${root}/apps/ios/Generated/${name}.xcframework"
  local work="${RUNNER_TEMP:-${root}/target}/networkcore-ios-${name}"
  rm -rf "${work}" "${out}"
  mkdir -p "$(dirname "${out}")"
  # Each module map sits in a directory named after its module, so the module maps of one
  # XCFramework (and of any other linked one, which Xcode copies into the same include/) never collide.
  local spec header module
  for spec in "$@"; do
    IFS=: read -r header module <<< "${spec}"
    mkdir -p "${work}/headers/${module}"
    cp "${header}" "${work}/headers/${module}/"
    printf 'module %s {\n    header "%s"\n    export *\n}\n' "${module}" "${header##*/}" > "${work}/headers/${module}/module.modulemap"
  done

  local args=()
  if [[ "${slices}" != macos ]]; then
    mkdir -p "${work}/device"
    cp "${artifact_dir}/${device_target}/release/${lib}" "${work}/device/${lib}"
    args+=(-library "${work}/device/${lib}" -headers "${work}/headers")
  fi

  if [[ "${slices}" == all ]]; then
    mkdir -p "${work}/simulator"
    local sim_libs=()
    for target in "${sim_targets[@]}"; do
      sim_libs+=("${artifact_dir}/${target}/release/${lib}")
    done
    lipo -create "${sim_libs[@]}" -output "${work}/simulator/${lib}"
    args+=(-library "${work}/simulator/${lib}" -headers "${work}/headers")
  fi

  if [[ "${slices}" != device ]]; then
    mkdir -p "${work}/macos"
    local mac_libs=()
    for target in "${mac_targets[@]}"; do
      mac_libs+=("${artifact_dir}/${target}/release/${lib}")
    done
    lipo -create "${mac_libs[@]}" -output "${work}/macos/${lib}"
    args+=(-library "${work}/macos/${lib}" -headers "${work}/headers")
  fi

  xcodebuild -create-xcframework "${args[@]}" -output "${out}"

  # Linkage of the C ABI is checked on the built binaries by the CI Xcode job; Xcode's nm cannot
  # always read archives produced by Rust's newer LLVM.
  du -sh "${work}"/*/"${lib}"
  echo "Built ${out} (${slices})"
}

package "${target_dir}" libengine_embedded.a NetworkCoreRuntime \
  "${kernel}/crates/engine-embedded/include/networkcore_ios_runtime.h:NetworkCoreRuntimeC" \
  "${kernel}/crates/node-import/include/networkcore_import.h:NetworkCoreImportC"

# The shared-layer framework (AnixOpsView.xcframework, which also exports the network connection decision) is
# packaged here too, so every flow that packages the runtime, the release workflows of downstream builds included,
# gets everything the apps link from this one script. The per-target libraries come from ANIXOPS_VIEW_PREBUILT_DIR,
# or from NETWORKCORE_RUNTIME_PREBUILT_DIR when it holds all of them (the apple-ios-runtime job puts both libraries
# there); otherwise the framework is built from source.
view_prebuilt="${ANIXOPS_VIEW_PREBUILT_DIR:-}"
if [[ -z "${view_prebuilt}" && -n "${NETWORKCORE_RUNTIME_PREBUILT_DIR:-}" ]]; then
  view_prebuilt="${NETWORKCORE_RUNTIME_PREBUILT_DIR}"
  for target in "${targets[@]}"; do
    [[ -f "${view_prebuilt}/${target}/release/libanixops_view_ffi.dylib" ]] || view_prebuilt=""
  done
fi
ANIXOPS_VIEW_PREBUILT_DIR="${view_prebuilt}" bash "${root}/.github/scripts/build-client-view-xcframework.sh" package "${slices}"

# The phone link (AnixOpsPhoneLink.xcframework, the apps' side of the MCP link) is found the same way.
phone_prebuilt="${ANIXOPS_PHONE_PREBUILT_DIR:-}"
if [[ -z "${phone_prebuilt}" && -n "${NETWORKCORE_RUNTIME_PREBUILT_DIR:-}" ]]; then
  phone_prebuilt="${NETWORKCORE_RUNTIME_PREBUILT_DIR}"
  for target in "${targets[@]}"; do
    [[ -f "${phone_prebuilt}/${target}/release/libanixops_phone_link.dylib" ]] || phone_prebuilt=""
  done
fi
ANIXOPS_PHONE_PREBUILT_DIR="${phone_prebuilt}" bash "${root}/.github/scripts/build-phone-link-xcframework.sh" package "${slices}"

# The macOS app also bundles the MCP program (docs/mcp-desktop.md).
if [[ "${slices}" != device ]]; then
  # With prebuilt runtime libraries the prebuilt MCP binaries sit in the same directory.
  NETWORKCORE_MCP_PREBUILT_DIR="${NETWORKCORE_MCP_PREBUILT_DIR:-${NETWORKCORE_RUNTIME_PREBUILT_DIR:-}}" \
    bash "${root}/.github/scripts/build-macos-mcp.sh"
fi

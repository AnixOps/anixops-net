#!/usr/bin/env bash
# Builds engine-embedded (which includes node-import) as one static XCFramework. The iOS and
# macOS packet tunnels run the tunnel with it; the containing apps use it for subscription import
# and the HTTP delay test. Runs only in GitHub Actions on macos-26; the output is never committed.
# The crate comes from the kernel commit pinned in Cargo.toml and is built inside that kernel
# checkout with the kernel's own Cargo.lock (see kernel-root.sh).
#
# Usage: build-ios-runtime-xcframework.sh [device|macos|all]
#   device: iPhone slice only (archive and upload)
#   macos:  universal macOS slice only (Developer ID archive)
#   all:    iPhone, simulator and universal macOS slices (default, CI Xcode build)
#
# NETWORKCORE_RUNTIME_PREBUILT_DIR (optional): skip the cargo build and package
# <dir>/<target>/release/libengine_embedded.a instead. A downstream build uses it for a runtime
# library that links engine-embedded from the same kernel commit and adds outbounds with
# engine_embedded::protocols::register_extra_outbound; the C ABI and headers stay the kernel's.
#
# Output: apps/ios/Generated/NetworkCoreRuntime.xcframework, whose headers expose two Clang
# modules: NetworkCoreRuntimeC (tunnel runtime and delay test) and NetworkCoreImportC (the
# node-import C ABI, whose symbols the engine-embedded library carries).
set -euo pipefail

slices="${1:-all}"
case "${slices}" in
  device | macos | all) ;;
  *)
    echo "::error::usage: build-ios-runtime-xcframework.sh [device|macos|all]"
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
esac

rustup target add "${targets[@]}"

# Matches the apps' deployment targets; release settings keep the extension binary small.
export IPHONEOS_DEPLOYMENT_TARGET=17.0
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_PROFILE_RELEASE_LTO=thin
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_DEBUG=0
# rquickjs (MITM scripts) ships no iOS bindings; bindgen generates them against the matching SDK.
if [[ "${slices}" != macos ]]; then
  export BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios="-isysroot $(xcrun --sdk iphoneos --show-sdk-path)"
  simulator_sdk="$(xcrun --sdk iphonesimulator --show-sdk-path)"
  export BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios_sim="-isysroot ${simulator_sdk}"
  export BINDGEN_EXTRA_CLANG_ARGS_x86_64_apple_ios="-isysroot ${simulator_sdk}"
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
      -p engine-embedded --lib --target "${target}"
  done
fi

# Verify the actual thin archives, including downstream prebuilt input. The Rust checkout
# handshake alone cannot tell whether the binary belongs to feature set 8.
(
  probe="$(mktemp -d)"
  trap 'rm -rf "${probe}"' EXIT
  for target in "${targets[@]}"; do
    case "${target}" in
      aarch64-apple-ios) sdk=iphoneos; triple="arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}" ;;
      aarch64-apple-ios-sim) sdk=iphonesimulator; triple="arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}-simulator" ;;
      x86_64-apple-ios) sdk=iphonesimulator; triple="x86_64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}-simulator" ;;
      aarch64-apple-darwin) sdk=macosx; triple="arm64-apple-macos${MACOSX_DEPLOYMENT_TARGET}" ;;
      x86_64-apple-darwin) sdk=macosx; triple="x86_64-apple-macos${MACOSX_DEPLOYMENT_TARGET}" ;;
      *) echo "::error::no runtime probe for ${target}"; exit 1 ;;
    esac
    xcrun --sdk "${sdk}" clang -std=c11 -Werror=implicit-function-declaration \
      -isysroot "$(xcrun --sdk "${sdk}" --show-sdk-path)" -target "${triple}" \
      -I"${kernel}/crates/engine-embedded/include" "${root}/.github/scripts/ios-runtime-feature8-probe.c" \
      "${target_dir}/${target}/release/libengine_embedded.a" -Wl,-dead_strip \
      -framework Foundation -framework CoreFoundation -framework Security -framework SystemConfiguration \
      -framework Network -lc++ -lresolv -lz -o "${probe}/${target}"
    if [[ "${sdk}" == macosx && "${triple%%-*}" == "$(uname -m)" ]]; then
      "${probe}/${target}"
    fi
  done
)

# package <library file> <xcframework name> <crate dir>:<header>:<module>...
package() {
  local lib="$1" name="$2"
  shift 2
  local out="${root}/apps/ios/Generated/${name}.xcframework"
  local work="${RUNNER_TEMP:-${root}/target}/networkcore-ios-${name}"
  rm -rf "${work}" "${out}"
  mkdir -p "$(dirname "${out}")"
  # Each module map sits in a directory named after its module, so the module maps of one
  # XCFramework (and of any other linked one, which Xcode copies into the same include/) never collide.
  local spec crate header module
  for spec in "$@"; do
    IFS=: read -r crate header module <<< "${spec}"
    mkdir -p "${work}/headers/${module}"
    cp "${kernel}/crates/${crate}/include/${header}" "${work}/headers/${module}/"
    printf 'module %s {\n    header "%s"\n    export *\n}\n' "${module}" "${header}" > "${work}/headers/${module}/module.modulemap"
  done

  local args=()
  if [[ "${slices}" != macos ]]; then
    mkdir -p "${work}/device"
    cp "${target_dir}/${device_target}/release/${lib}" "${work}/device/${lib}"
    args+=(-library "${work}/device/${lib}" -headers "${work}/headers")
  fi

  if [[ "${slices}" == all ]]; then
    mkdir -p "${work}/simulator"
    local sim_libs=()
    for target in "${sim_targets[@]}"; do
      sim_libs+=("${target_dir}/${target}/release/${lib}")
    done
    lipo -create "${sim_libs[@]}" -output "${work}/simulator/${lib}"
    args+=(-library "${work}/simulator/${lib}" -headers "${work}/headers")
  fi

  if [[ "${slices}" != device ]]; then
    mkdir -p "${work}/macos"
    local mac_libs=()
    for target in "${mac_targets[@]}"; do
      mac_libs+=("${target_dir}/${target}/release/${lib}")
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

package libengine_embedded.a NetworkCoreRuntime \
  engine-embedded:networkcore_ios_runtime.h:NetworkCoreRuntimeC \
  node-import:networkcore_import.h:NetworkCoreImportC

# The macOS app also bundles the MCP program (docs/mcp-desktop.md).
if [[ "${slices}" != device ]]; then
  bash "${root}/.github/scripts/build-macos-mcp.sh"
fi

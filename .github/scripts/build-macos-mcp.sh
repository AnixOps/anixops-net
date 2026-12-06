#!/usr/bin/env bash
# Builds anixops-mcp (crates/client-mcp, docs/mcp-desktop.md) for both Mac architectures and joins them into one
# universal binary at apps/ios/Generated/anixops-mcp. The macOS app copies it into Contents/MacOS and signs it
# (apps/ios/Tools/embed-mcp.sh). Runs only in GitHub Actions on macOS; the output is never committed.
# build-ios-runtime-xcframework.sh calls it for every build that has a macOS slice.
#
# Usage: build-macos-mcp.sh [build-target <triple> <out-dir>]
#   (no arguments): build both architectures (unless NETWORKCORE_MCP_PREBUILT_DIR is set) and join them.
#   build-target:   only cargo-builds one architecture with the same flags and copies the binary to
#                   <out-dir>/<triple>/release/anixops-mcp. CI runs it in the darwin legs of apple-ios-runtime.
#
# NETWORKCORE_MCP_PREBUILT_DIR (optional): skip cargo and join <dir>/<target>/release/anixops-mcp instead.
# The Xcode jobs use it so a Rust cache miss does not rebuild client-mcp serially in each job
# (run 47646194170: 26 min per job).
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
targets=(aarch64-apple-darwin x86_64-apple-darwin)
out="${root}/apps/ios/Generated/anixops-mcp"

export MACOSX_DEPLOYMENT_TARGET=14.0

build_one() {
  cargo build --locked --release --manifest-path "${root}/Cargo.toml" -p client-mcp --bin anixops-mcp \
    --target "$1"
}

if [[ "${1:-}" == build-target ]]; then
  target="${2:?usage: build-macos-mcp.sh build-target <triple> <out-dir>}"
  dest="${3:?usage: build-macos-mcp.sh build-target <triple> <out-dir>}"
  rustup target add "${target}"
  build_one "${target}"
  mkdir -p "${dest}/${target}/release"
  cp "${root}/target/${target}/release/anixops-mcp" "${dest}/${target}/release/anixops-mcp"
  ls -l "${dest}/${target}/release/anixops-mcp"
  exit 0
fi

binaries=()
if [[ -n "${NETWORKCORE_MCP_PREBUILT_DIR:-}" ]]; then
  for target in "${targets[@]}"; do
    if [[ ! -f "${NETWORKCORE_MCP_PREBUILT_DIR}/${target}/release/anixops-mcp" ]]; then
      echo "::error::prebuilt anixops-mcp missing for ${target} in ${NETWORKCORE_MCP_PREBUILT_DIR}"
      exit 1
    fi
    binaries+=("${NETWORKCORE_MCP_PREBUILT_DIR}/${target}/release/anixops-mcp")
  done
  echo "Using prebuilt anixops-mcp from ${NETWORKCORE_MCP_PREBUILT_DIR}"
else
  rustup target add "${targets[@]}"
  for target in "${targets[@]}"; do
    build_one "${target}"
    binaries+=("${root}/target/${target}/release/anixops-mcp")
  done
fi

mkdir -p "$(dirname "${out}")"
lipo -create "${binaries[@]}" -output "${out}"
chmod 755 "${out}"
lipo -archs "${out}"
echo "Built ${out}"

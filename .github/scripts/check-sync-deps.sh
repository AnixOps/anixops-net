#!/usr/bin/env bash
# The Apple apps link configuration sync beside their own engine library, so client-sync-host and client-sync-ffi must
# not depend, directly or transitively, on client-core or on any crate of the kernel repository
# (docs/architecture/cloud-sync-apple.md §2). Reads Cargo.lock's resolution for every target; builds nothing.
#
# Usage: check-sync-deps.sh [package...]   (default: the two crates above)
set -euo pipefail

if [[ "$#" -eq 0 ]]; then
  set -- client-sync-host client-sync-ffi
fi

for package in "$@"; do
  tree="$(cargo tree --locked -p "${package}" -e normal,build --target all --prefix none)"
  # An empty or foreign tree must not pass as clean.
  if ! grep -q "^${package} v" <<< "${tree}"; then
    echo "::error::cargo tree did not list ${package}"
    exit 1
  fi
  # quinn-proto is the kernel repository's patched copy of a registry crate (root Cargo.toml), not a kernel crate.
  found="$(grep -E '^client-core v|networkcore_anixops' <<< "${tree}" | grep -v '^quinn-proto v' | sort -u || true)"
  if [[ -n "${found}" ]]; then
    echo "::error::${package} depends on engine or kernel crates (docs/architecture/cloud-sync-apple.md §2); see cargo tree -i <crate> -p ${package}"
    echo "${found}"
    exit 1
  fi
  echo "${package}: no engine or kernel crate in its dependency tree"
done

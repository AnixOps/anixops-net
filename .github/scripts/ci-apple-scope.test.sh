#!/usr/bin/env bash
# Pins ci-apple-scope.sh: platform-only paths scope the Apple preview to one platform; every shared or unknown path
# keeps both.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
failures=0

# expect <both|mac|ios> <path>...
expect() {
  local want="$1" got
  shift
  got="$(printf '%s\n' "$@" | bash "${here}/ci-apple-scope.sh")"
  if [[ "${got}" != "${want}" ]]; then
    echo "::error::$*: expected ${want}, got ${got}"
    failures=$((failures + 1))
  fi
}

expect mac apps/ios/Sources/NetworkCoreMac/AppUpdater.swift
expect mac apps/ios/Sources/NetworkCoreMacTunnel/main.swift
expect mac apps/ios/UITests/NetworkCoreMac/SidebarTests.swift
expect mac apps/ios/Sources/NetworkCoreMac/A.swift apps/ios/UITests/NetworkCoreMac/B.swift
expect ios apps/ios/UITests/NetworkCoreApp/EntryTests.swift
expect ios apps/ios/Sources/NetworkCoreWidget/NetworkCoreWidgets.swift
# A change that touches both platforms' own files needs both.
expect both apps/ios/Sources/NetworkCoreMac/A.swift apps/ios/Sources/NetworkCoreWidget/W.swift
# Shared Swift, shared UI tests, the project, the parity manifest, scripts and workflows: both.
expect both apps/ios/Sources/NetworkCoreApp/Home.swift
expect both apps/ios/Sources/NetworkCoreAppHost/Mesh.swift
expect both apps/ios/Sources/NetworkCoreShared/Shared.swift
expect both apps/ios/Sources/NetworkCorePacketTunnel/Tunnel.swift
expect both apps/ios/UITests/Shared/Helpers.swift
expect both apps/ios/project.yml
expect both apps/ios/Sources/AuditRepro/main.swift
expect both docs/parity/manifest.json
expect both .github/workflows/ci.yml
expect both .github/scripts/mac-ui-tests.sh
expect both crates/client-view/src/mesh_connection.rs
expect both apps/ios/Sources/NetworkCoreMac/A.swift apps/ios/Sources/NetworkCoreApp/Home.swift
expect both apps/ios/Sources/NetworkCoreMac/A.swift .github/workflows/ci.yml
expect both apps/ios/Sources/NetworkCoreWidget/W.swift Cargo.lock
expect both some/unknown/path.txt
# Paths no Apple job reads do not widen the scope (docs, other platforms).
expect mac apps/ios/Sources/NetworkCoreMac/A.swift docs/release-strategy.md
expect ios apps/ios/Sources/NetworkCoreWidget/W.swift apps/windows-native/Foo.cs
# Nothing platform-specific: both.
expect both docs/release-strategy.md
expect both ""

if [[ "${failures}" -ne 0 ]]; then
  exit 1
fi
echo "ci-apple-scope: all cases pass"

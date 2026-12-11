#!/usr/bin/env bash
# Pins ci-path-rules.sh.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
failures=0
check() { # <mode> <want 0|1> <paths...>
  local mode="$1" want="$2" got
  shift 2
  printf '%s\n' "$@" | bash "${here}/ci-path-rules.sh" "${mode}"
  got=$?
  if [[ "${got}" != "${want}" ]]; then
    echo "::error::${mode} $*: expected exit ${want}, got ${got}"
    failures=$((failures + 1))
  fi
}
check apple-ui 0 apps/ios/Sources/NetworkCoreAppHost/TunnelController.swift
check apple-ui 0 apps/macos/App/Main.swift
check apple-ui 0 docs/parity/features.json
check apple-ui 0 docs/a.md apps/ios/x.swift
check apple-ui 1 docs/release-gate-parity.md
check apple-ui 1 apps/android-native/app/build.gradle.kts crates/client-core/src/lib.rs
check apple-ui 0 .github/scripts/mac-ui-tests.sh
check apple-ui 0 .github/scripts/mac-sidebar-screenshots.py
check release-candidate 0 docs/release-notes/v1.4.0.md
check release-candidate 0 docs/a.md docs/release-notes/v1.4.0-rc.1.md
check release-candidate 0 .github/release-platforms.json
check release-candidate 1 docs/release-strategy.md README.md
check release-candidate 1 apps/ios/project.yml
printf 'x\n' | bash "${here}/ci-path-rules.sh" bogus 2> /dev/null
[[ $? == 2 ]] || { echo "::error::unknown mode must exit 2"; failures=$((failures + 1)); }
if ((failures > 0)); then exit 1; fi
echo "ci-path-rules: all cases pass"

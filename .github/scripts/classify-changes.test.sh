#!/usr/bin/env bash
# Pins what classify-changes.sh selects for representative paths, so a rule that stops covering an input fails here
# instead of silently skipping the jobs that read it.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
failures=0
all_jobs="android_native apple linux_native rust windows windows_native"

selected() {
  printf '%s\n' "$@" | bash "${here}/classify-changes.sh" | awk -F= '$2 == "true" { print $1 }' | sort | xargs
}

# expect <path> <jobs that must be selected, any order; "none" or "all">
expect() {
  local path="$1" want="$2" got
  got="$(selected "${path}")"
  case "${want}" in
    all) want="${all_jobs}" ;;
    none) want="" ;;
    *) want="$(printf '%s\n' ${want} | sort | xargs)" ;;
  esac
  if [[ "${got}" != "${want}" ]]; then
    echo "::error::${path}: expected [${want}], classified [${got}]"
    failures=$((failures + 1))
  fi
}

shared_rust="rust windows android_native windows_native linux_native"

# Rust tool configuration: every Rust job reads it (F15).
expect deny.toml all
expect .cargo/config.toml all
expect rust-toolchain.toml all
expect Cargo.lock all
expect .github/workflows/release.yml all
# The screenshot geometry checker is a script of the workflows: every job runs, the platform ones read it.
expect .github/scripts/ui_geometry.py all
# Platform-specific scripts select only the jobs that invoke them.
expect .github/scripts/linux-native-a11y.py linux_native
expect .github/scripts/linux-mesh-paths-e2e.py linux_native
expect .github/scripts/linux_native_mesh_dialogs.py linux_native
for part in __init__ common network_proxies subscriptions_groups settings_connections activity_extensions; do
  expect ".github/scripts/linux_native_a11y_parts/${part}.py" linux_native
done
expect .github/scripts/linux-native-screenshots.sh linux_native
expect .github/scripts/linux-mcp-e2e.py linux_native
expect .github/scripts/linux-cli-e2e.py linux_native
expect .github/scripts/linux-mesh-only-e2e.py linux_native
expect .github/scripts/native-msi-lifecycle.ps1 windows_native
for apple_script in mac-screenshots.sh mac-ui-tests.sh mac-ui-shards.sh ios-screenshots.sh ios-ui-tests.sh ios-sim-quiet.sh merge-group-prs.sh \
  verify-ios-package-manifest.sh appcast-tamper-check.sh appcast-anixkit-interop.sh; do
  expect ".github/scripts/${apple_script}" apple
done
# Scripts shared by several platforms, used by release workflows or called by other scripts still run everything.
expect .github/scripts/screenshot-compare.sh all
expect .github/scripts/screenshot-complete.sh all
expect .github/scripts/apt-install.sh all
expect .github/scripts/fetch-wintun.ps1 all
expect .github/scripts/check-windows-icons.ps1 all
expect .github/scripts/rc_compat.rs all
expect .github/scripts/build-ios-runtime-xcframework.sh all
expect .github/scripts/android-signing-gate.sh all
expect .github/scripts/classify-changes.sh all
# The code-limit checks (changes job) and their configuration are CI inputs: every job runs.
for limit_file in code-limits.toml artifact-budget.toml scripts/code_limits.py scripts/check-file-size.py scripts/check-todo-markers.py scripts/check-ios-not-on-mac.py \
  scripts/pr-size.py scripts/check-function-size.py scripts/check-artifact-budget.py scripts/check-module-deps.py \
  scripts/check-dependency-register.py; do
  expect ".github/${limit_file}" all
done
# The dependency register is documentation (the checks that read it always run in the changes job).
expect docs/dependency-register.md none
# A script no rule names fails closed.
expect .github/scripts/brand-new-script.sh all
expect .github/scripts/brand-new-linux-native-check.py all
# Unknown inputs fail closed.
expect examples/mitm/demo.sgmodule all
expect some-new-config.toml all
expect new-folder/file.txt all
# Narrow mappings.
expect crates/client-core/src/client.rs "${shared_rust}"
expect crates/client-core/README.md "${shared_rust}"
expect crates/client-mesh-device/src/lib.rs "${shared_rust}"
# Shared samples the Swift package tests read also run the Apple jobs.
expect crates/client-view/fixtures/cases.json "android_native apple linux_native rust windows windows_native"
expect crates/client-mcp/policy.json "android_native apple linux_native rust windows windows_native"
expect crates/client-view/src/mesh.rs "${shared_rust}"
expect crates/client-view/src/mesh_connection.rs all
expect crates/client-view/include/mesh_connection.h all
expect crates/client-view-ffi/src/lib.rs all
expect crates/client-view-ffi/include/anixops_view.h all
expect crates/subnet-scan/src/probe.rs all
expect crates/phone-link-ffi/src/lib.rs all
expect crates/phone-link-ffi/include/anixops_phone.h all
# Configuration sync, which the Apple apps are to link.
expect crates/client-sync/src/lib.rs all
expect crates/client-sync-webdav/src/lib.rs all
expect crates/client-sync-host/src/mapping.rs all
expect crates/client-sync-ffi/include/anixops_sync.h all
expect crates/desktop-dns/src/rules.rs all
expect crates/subscription-meta/src/lib.rs all
expect apps/ios/Sources/NetworkCoreAppHost/TunnelController.swift apple
expect apps/android-native/app/build.gradle.kts "rust android_native"
expect apps/windows-native/src/App.cs windows_native
expect TERMS.md "apple android_native"
expect PRIVACY.md "apple android_native"
# The parity manifest is read by the native jobs; its scripts are shared with the release workflow.
expect docs/parity/features.json "windows_native linux_native android_native apple"
# The license text is embedded by the notices job and packaged by the Windows installer.
expect LICENSE "rust windows_native"
expect .github/scripts/parity_gate.py all
expect .github/scripts/parity-gate-linux.py all
# Documentation only.
expect docs/release-gate-parity.md none
expect docs/ui-ux.md none
expect README.md none

# Several paths select the union.
got="$(selected docs/a.md apps/ios/x.swift)"
if [[ "${got}" != "apple" ]]; then
  echo "::error::docs plus an iOS file should select only apple, selected [${got}]"
  failures=$((failures + 1))
fi

if (( failures > 0 )); then
  echo "${failures} classification check(s) failed"
  exit 1
fi
echo "Path classification checks passed"

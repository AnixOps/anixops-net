#!/usr/bin/env bash
# Which jobs a pull request needs, from the paths it changes (one per line on stdin). Prints `name=true|false`
# lines for $GITHUB_OUTPUT.
#
# Fails closed: a path no rule below names runs every job. Only paths no build, test or packaging step reads are
# skipped, and they are listed by name. A new input that a job reads (a tool's configuration, a new folder) is
# therefore checked until someone maps it to a narrower set of jobs. Before, unnamed paths were ignored, which let
# changes to deny.toml and .cargo/config.toml skip the jobs that read them (third-party review F15).
# Platform-specific scripts under .github/scripts/ select only their platform's jobs (listed by file below).
# .github/scripts/classify-changes.test.sh pins the mapping for representative paths.
set -euo pipefail

rust=false; windows=false; apple=false; android_native=false
windows_native=false; linux_native=false
all() { rust=true; windows=true; apple=true; android_native=true; windows_native=true; linux_native=true; }

while IFS= read -r path; do
  case "${path}" in
    "") ;;
    # Platform-specific scripts: an explicit per-file list (no globs, so a new script falls through to the
    # `.github/*` rule below and runs everything). Each file is named only when every workflow that invokes it
    # (ci.yml, release workflows, other scripts) belongs to the one platform group; scripts shared by several
    # platforms, used by a release workflow, or called by another script (the iOS runtime build chain, the
    # screenshot comparison, ui_geometry.py, the Windows shims, apt-install.sh) stay in the run-everything rule.
    # Jobs that always run (the `changes` job's checks, ui-rules, ci-summary) need no flag.
    .github/scripts/linux-native-a11y.py | .github/scripts/linux_native_mesh_dialogs.py \
      | .github/scripts/linux_native_connected_shots.py \
      | .github/scripts/linux-native-screenshots.sh | .github/scripts/linux-mcp-e2e.py \
      | .github/scripts/linux-cli-e2e.py | .github/scripts/linux-mesh-only-e2e.py | .github/scripts/linux-gateway-e2e.py \
      | .github/scripts/linux-mesh-paths-e2e.py \
      | .github/scripts/linux_native_a11y_parts/__init__.py | .github/scripts/linux_native_a11y_parts/common.py \
      | .github/scripts/linux_native_a11y_parts/network_proxies.py | .github/scripts/linux_native_a11y_parts/subscriptions_groups.py \
      | .github/scripts/linux_native_a11y_parts/settings_connections.py | .github/scripts/linux_native_a11y_parts/activity_extensions.py)
      linux_native=true ;;
    .github/scripts/native-msi-lifecycle.ps1) windows_native=true ;;
    # The Apple jobs (macOS screenshots and UI tests, iOS screenshots and UI tests, Swift package job).
    .github/scripts/mac-screenshots.sh | .github/scripts/mac-sidebar-screenshots.py | .github/scripts/mac-ui-tests.sh | .github/scripts/mac-ui-shards.sh | .github/scripts/ios-screenshots.sh \
      | .github/scripts/ios-ui-tests.sh | .github/scripts/ios-sim-quiet.sh | .github/scripts/merge-group-prs.sh \
      | .github/scripts/verify-ios-package-manifest.sh | .github/scripts/appcast-tamper-check.sh \
      | .github/scripts/appcast-anixkit-interop.sh)
      apple=true ;;
    # Workspace, lockfile, workflows and scripts, and the Rust tool configuration every Rust job reads:
    # cargo-deny's rules (rust-deps) and cargo's own settings (every build).
    Cargo.toml | Cargo.lock | .github/* | deny.toml | .cargo/* | rust-toolchain | rust-toolchain.toml) all ;;
    # AnixOps Design, vendored: every client's colours are generated from it.
    third_party/anixops-design/*) all ;;
    installer/windows-native/*) windows_native=true ;;
    installer/linux/*) linux_native=true ;;
    # The Linux daemon; the workspace job builds and tests it, and the native window is run against it.
    apps/linux-daemon/*) rust=true; linux_native=true ;;
    # The Windows service; the Windows job builds and tests it, and the native app is tested against it.
    apps/windows-service/*) rust=true; windows=true; windows_native=true ;;
    # The list of pages: the native Linux window's tests check that it has the same ones.
    apps/windows-native/src/AnixOps.Net.Presentation/Section.cs) rust=true; windows_native=true ;;
    # The native Windows app (C#); its tests read the message samples under crates/client-ipc.
    apps/windows-native/*) windows_native=true ;;
    # The native Linux window (GTK 4 and libadwaita); the workspace job tests its pages and options.
    apps/linux-native/*) rust=true; linux_native=true ;;
    # The native Android app (Compose over crates/client-core through JNI); its colours come from the
    # client tokens.
    apps/android-native/*) rust=true; android_native=true ;;
    apps/ios/Design/*) apple=true; android_native=true; windows_native=true; linux_native=true ;;
    crates/client-ipc/fixtures/* | crates/client-service/fixtures/*)
      rust=true; windows=true; android_native=true; windows_native=true ;;
    # Shared files read by Swift package tests, the mesh connection decision linked by the Apple apps, and the C
    # interfaces built for them (client-view-ffi, phone-link-ffi), and configuration sync with its C interface for
    # the Apple apps (docs/architecture/cloud-sync-apple.md).
    crates/client-view/fixtures/* | crates/client-health/src/* | crates/client-mcp/policy.json \
      | crates/client-view/src/mesh_connection.rs | crates/client-view/include/mesh_connection.h | crates/client-view-ffi/* \
      | crates/subnet-scan/* \
      | crates/phone-link-ffi/* \
      | crates/client-sync/* | crates/client-sync-webdav/* | crates/client-sync-host/* | crates/client-sync-ffi/* \
      | crates/desktop-dns/* | crates/subscription-meta/* \
      | crates/client-mcp/src/control_channel.rs | crates/client-mcp/tests/fixtures/*)
      rust=true; windows=true; android_native=true; windows_native=true
      linux_native=true; apple=true ;;
    # The native Windows app is tested against the real service, which is built from these; the
    # native Linux window takes its wording from crates/client-strings.
    crates/*)
      rust=true; windows=true; android_native=true; windows_native=true
      linux_native=true ;;
    apps/ios/*) apple=true ;;
    TERMS.md | PRIVACY.md) apple=true; android_native=true ;;
    # The feature-parity manifest: the native Windows and Linux jobs walk the apps against it (docs/release-gate-parity.md),
    # and android-native-smoke, apple-ios-parity and apple-mac-parity plan and score their runs from it (parity-ci.sh).
    docs/parity/*) windows_native=true; linux_native=true; android_native=true; apple=true ;;
    # The repository's own license text: the third-party notices job (rust, android_native or apple) embeds it as the
    # Apache text, and the Windows installer packages it.
    LICENSE) rust=true; windows_native=true ;;
    # Documentation and repository metadata no job reads. A README.md inside a crate or app is not here: the
    # build can read it (rustdoc include_str!).
    docs/* | .gitignore) ;;
    */*) all ;;
    *.md) ;;
    *) all ;;
  esac
done

echo "rust=${rust}"
echo "windows=${windows}"
echo "apple=${apple}"
echo "android_native=${android_native}"
echo "windows_native=${windows_native}"
echo "linux_native=${linux_native}"

#!/usr/bin/env bash
# Which Apple platform's post-merge jobs a change needs, for a pull request preview (label ci:apple) and a dispatch on a
# feature branch. Reads the changed paths (one per line) on stdin and prints `mac`, `ios` or `both`.
#
# Fails closed: only paths that project.yml compiles into exactly one platform's targets are platform-only. Anything
# else that classify-changes.sh treats as Apple-relevant (shared Swift in NetworkCoreApp / NetworkCoreAppHost /
# NetworkCoreShared / NetworkCorePacketTunnel, UITests/Shared, Rust crates the apps link, scripts, workflows, the parity
# manifest, an unknown path) selects both. Paths no Apple job reads (documentation, other platforms) do not widen it.
# No platform-only path at all prints `both`.
#
#   mac only  (apps/ios/project.yml: targets NetworkCoreMac, NetworkCoreMacTunnel, NetworkCoreMacUITests)
#     Sources/NetworkCoreMac, Sources/NetworkCoreMacTunnel, UITests/NetworkCoreMac
#   iOS only  (targets NetworkCoreWidget, which only NetworkCoreApp embeds, and NetworkCoreAppUITests)
#     Sources/NetworkCoreWidget, UITests/NetworkCoreApp
#
# The job lists each platform selects are in ci.yml (`apple_post_mac`, `apple_post_ios`) and ci-summary.py.
# .github/scripts/ci-apple-scope.test.sh pins this.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
mac=false; ios=false
others=()
while IFS= read -r path; do
  case "${path}" in
    "") ;;
    apps/ios/Sources/NetworkCoreMac/* | apps/ios/Sources/NetworkCoreMacTunnel/* | apps/ios/UITests/NetworkCoreMac/*) mac=true ;;
    apps/ios/UITests/NetworkCoreApp/* | apps/ios/Sources/NetworkCoreWidget/*) ios=true ;;
    *) others+=("${path}") ;;
  esac
done

if [[ "${mac}" == true && "${ios}" == false ]]; then scope=mac
elif [[ "${ios}" == true && "${mac}" == false ]]; then scope=ios
else scope=both; fi

if [[ "${scope}" != both && "${#others[@]}" -gt 0 ]]; then
  # Any other path an Apple job reads makes the change shared.
  if bash "${here}/classify-changes.sh" <<< "$(printf '%s\n' "${others[@]}")" | grep -qx 'apple=true'; then
    scope=both
  fi
fi
echo "${scope}"

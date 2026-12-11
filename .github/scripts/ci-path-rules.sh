#!/usr/bin/env bash
# Two path predicates the Classify step of ci.yml uses. Paths come one per line on stdin; exit 0 when any path
# matches, 1 when none does.
#
#   apple-ui            the diff touches what the Apple layer 2 jobs (UI tests, screenshots, parity gates) read:
#                       the Apple app sources, feature-parity manifest and sidebar gate scripts. A pull request that does
#                       gets apple_post=true without the label ci:apple (shift left: the regression shows on the
#                       pull request instead of after the merge).
#   release-candidate   the diff touches a file that only a release changes and that no build reads, so a docs-only
#                       push would otherwise skip every job: the release notes under docs/release-notes/. The
#                       version files (Cargo.toml, the Windows props and manifest, apps/ios/project.yml, the Android
#                       build.gradle.kts with versionCode) are outside the documentation the docs-only rule skips, so
#                       a push that changes them already runs everything; .github/release-platforms.json is also
#                       listed here so the rule stays correct if docs-only ever widens.
#                       A push to main that touches one runs the full matrix, the post-merge Apple jobs included,
#                       so the release candidate commit itself satisfies require-post-merge.sh.
#
# .github/scripts/ci-path-rules.test.sh pins both.
set -euo pipefail

mode="${1:-}"
while IFS= read -r path; do
  case "${mode}:${path}" in
    apple-ui:apps/ios/* | apple-ui:apps/macos/* | apple-ui:docs/parity/*) exit 0 ;;
    apple-ui:.github/scripts/mac-sidebar-screenshots.py | apple-ui:.github/scripts/mac-screenshots.sh \
    | apple-ui:.github/scripts/mac-ui-tests.sh | apple-ui:.github/workflows/ci.yml) exit 0 ;;
    release-candidate:docs/release-notes/* | release-candidate:.github/release-platforms.json) exit 0 ;;
    apple-ui:* | release-candidate:*) ;;
    *) echo "usage: ci-path-rules.sh apple-ui|release-candidate < paths" >&2; exit 2 ;;
  esac
done
exit 1

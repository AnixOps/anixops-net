#!/usr/bin/env bash
# PR path list and path predicates for ci.yml. The predicates read one path per
# line and exit 0 for a match, 1 otherwise.
#
#   apple-ui            keep Swift, runtime and both Xcode builds blocking on the pull request when its
#                       changes touch Apple sources or the parity manifest (ci-apple-pr.sh).
#   release-candidate   the diff touches a file that only a release changes and that no build reads, so a docs-only
#                       push would otherwise skip every job: the release notes under docs/release-notes/. The
#                       version files (Cargo.toml, the Windows props and manifest, apps/ios/project.yml, the Android
#                       build.gradle.kts with versionCode) are outside the documentation the docs-only rule skips, so
#                       a push that changes them already runs everything; .github/release-platforms.json is also
#                       listed here so the rule stays correct if docs-only ever widens.
#                       A push to main that touches one runs the full matrix, the post-merge Apple jobs included,
#                       so the release candidate commit itself satisfies require-post-merge.sh.
#
#   dispatch-paths      (no stdin) the paths a manual run on a branch that is not main or release/* changes: the diff from
#                       its merge base with origin/main to HEAD, so the run is classified like a pull request. Exits 1
#                       when there is no merge base (the caller then runs everything).
#
# .github/scripts/ci-path-rules.test.sh pins the paths and predicates.
set -euo pipefail

mode="${1:-}"
if [[ "${mode}" == pr-paths ]]; then
  # Include the PR's own changes AND the tested merge's delta. Comparing the branch tips
  # would also count changes made on the base branch after the PR forked.
  # A cross-directory rename must include both the removed and added paths.
  introduced="$(git diff --no-renames --name-only "${BASE_SHA:?}...${HEAD_SHA:?}")"
  merged="$(git diff --no-renames --name-only "${BASE_SHA}" HEAD)"
  printf '%s\n' "${introduced}" "${merged}" | LC_ALL=C sort -u
  exit 0
fi
if [[ "${mode}" == dispatch-paths ]]; then
  base="$(git merge-base refs/remotes/origin/main HEAD)" || exit 1
  git diff --no-renames --name-only "${base}" HEAD | LC_ALL=C sort -u
  exit 0
fi
while IFS= read -r path; do
  case "${mode}:${path}" in
    apple-ui:apps/ios/* | apple-ui:apps/macos/* | apple-ui:docs/parity/*) exit 0 ;;
    release-candidate:docs/release-notes/* | release-candidate:.github/release-platforms.json) exit 0 ;;
    apple-ui:* | release-candidate:*) ;;
    *) echo "usage: ci-path-rules.sh apple-ui|release-candidate < paths, pr-paths, dispatch-paths" >&2; exit 2 ;;
  esac
done
exit 1

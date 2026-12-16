#!/usr/bin/env bash
# Is the post-merge Apple layer of this commit already proven by an earlier run? Used by the nightly run of ci.yml (workflow_dispatch with nightly=true on main)
# (the daily run still builds everything to refresh the caches, but the macOS UI, screenshot and parity jobs cost ~280
# macOS minutes and say nothing new about a commit that already passed them).
#
# Usage: ci-nightly-verified.sh <commit>   (needs GH_TOKEN and REPO; the checkout must contain the commit)
# Exit 0 and one line naming the run when a completed, successful push or workflow_dispatch run of ci.yml on main for
# this exact commit passed every job in post-merge-jobs.txt; exit 1 otherwise (run the jobs). This is the same check
# release-tag.yml makes (require-post-merge.sh), so a skipped nightly run never hides a commit a tag would reject:
# it skips only what a tag would accept. Its error annotations are muted here: "not verified" is the normal case.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
if out="$(bash "${here}/require-post-merge.sh" "${1:?commit}" 2>&1)"; then
  grep -m1 '^Post-merge Apple jobs are green' <<< "${out}" || echo "Post-merge Apple jobs are already green on ${1}"
  exit 0
fi
echo "No earlier run proves the post-merge Apple jobs on ${1}" >&2
exit 1

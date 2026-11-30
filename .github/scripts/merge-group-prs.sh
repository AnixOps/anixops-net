#!/usr/bin/env bash
# Prints the pull request numbers (space separated) a merge queue run carries.
# Usage: merge-group-prs.sh <merge_group.head_ref> <base sha> <head sha>   (needs GH_TOKEN and REPO)
#   <head_ref> is refs/heads/gh-readonly-queue/main/pr-<N>-<sha>: the last pull request of the group.
#   An earlier pull request of the same group is found from the "(#N)" the squash commit subject ends with, in
#   the commits between the base (main or the previous queue entry) and the head.
set -euo pipefail

head_ref="$1"
base="$2"
head="$3"

last="$(sed -nE 's#^refs/heads/gh-readonly-queue/[^/]+/pr-([0-9]+)-[0-9a-f]+$#\1#p' <<< "${head_ref}")"
if [ -z "${last}" ]; then
    echo "::error::cannot read the pull request number from ${head_ref}" >&2
    exit 1
fi
others="$(gh api "repos/${REPO}/compare/${base}...${head}" \
    --jq '.commits[].commit.message | split("\n")[0] | capture("\\(#(?<n>[0-9]+)\\)$") | .n' 2> /dev/null || true)"
printf '%s\n' ${last} ${others} | sort -un | tr '\n' ' ' | sed 's/ $//'
echo

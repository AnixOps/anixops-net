#!/usr/bin/env bash
# For a commit on main: prints `prs=<pull request numbers, space separated>` and `base=<parent commit>` for
# $GITHUB_OUTPUT, the inputs screenshot-compare.sh takes after the merge (docs/ui-ux.md, 合并后的截图比对).
# Usage: post-merge-prs.sh <commit>   (needs GH_TOKEN and REPO)
#   The pull request is found from commits/<sha>/pulls, or from the "(#N)" the squash commit subject ends with.
#   A commit that no pull request reaches prints an empty `prs=`; the comparison then reads no description and
#   fails on every change.
set -euo pipefail

sha="$1"
base="$(gh api "repos/${REPO}/commits/${sha}" --jq '.parents[0].sha // empty')"
if [ -z "${base}" ]; then
    echo "::error::cannot read the parent of ${sha}" >&2
    exit 1
fi
prs="$(gh api "repos/${REPO}/commits/${sha}/pulls" --jq '.[].number' 2> /dev/null || true)"
if [ -z "${prs}" ]; then
    prs="$(gh api "repos/${REPO}/commits/${sha}" --jq '.commit.message | split("\n")[0]' 2> /dev/null \
        | sed -nE 's/.*\(#([0-9]+)\)$/\1/p' || true)"
fi
echo "prs=$(printf '%s\n' ${prs} | sort -un | tr '\n' ' ' | sed 's/ $//')"
echo "base=${base}"

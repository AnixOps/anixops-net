#!/usr/bin/env bash
# For a commit on main (REF=refs/heads/main), or a run on another branch (manual dispatch): prints `prs=<pull request numbers, space separated>` and `base=<parent commit>` for
# $GITHUB_OUTPUT, the inputs screenshot-compare.sh takes after the merge (docs/ui-ux.md, 合并后的截图比对).
# Usage: post-merge-prs.sh <commit>   (needs GH_TOKEN, REPO and REF, the run's github.ref)
#   Any ref but main and release/* is compared like a pull request: base = the merge base with main (main's own history, so the
#   baseline walk starts at main, never on the branch), pull requests = the branch's open pull request (if any).
#   The pull request is found from commits/<sha>/pulls, or from the "(#N)" the squash commit subject ends with.
#   A commit that no pull request reaches prints an empty `prs=`; the comparison then reads no description and
#   fails on every change.
set -euo pipefail

sha="$1"
ref="${REF:-refs/heads/main}"
# A release branch (release/1.3, ...) is its own line like main: parent commit and merged pull request.
if [ "${ref}" != refs/heads/main ] && [[ "${ref}" != refs/heads/release/* ]]; then
    branch="${ref#refs/heads/}"
    base="$(gh api "repos/${REPO}/compare/main...${sha}" --jq '.merge_base_commit.sha // empty')"
    if [ -z "${base}" ]; then
        echo "::error::cannot read the merge base of ${sha} with main" >&2
        exit 1
    fi
    owner="${REPO%%/*}"
    prs="$(gh api --method GET "repos/${REPO}/pulls" -f head="${owner}:${branch}" -f state=open --jq '.[].number' 2> /dev/null || true)"
    echo "prs=$(printf '%s\n' ${prs} | sort -un | tr '\n' ' ' | sed 's/ $//')"
    echo "base=${base}"
    exit 0
fi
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

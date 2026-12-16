#!/usr/bin/env bash
# A release tag needs the post-merge Apple jobs green on the exact commit (docs/release-strategy.md, 三层 CI):
# the Apple UI tests and the screenshot comparisons run after the merge, on push to main (or a manual full run of
# ci.yml), never in the merge queue. This fails with an ::error:: unless one completed, successful run of ci.yml
# for the commit, from a push to main or a workflow_dispatch on main, has every job named in post-merge-jobs.txt
# concluded `success`. The nightly run is such a dispatch (nightly=true), accepted by the same rule and no other: it
# counts only when it ran every post-merge job to success; a nightly that skipped them because an earlier run already
# proved the commit has them `skipped`, so it fails the check (the earlier run is the evidence).
#
# Usage:
#   require-post-merge.sh [<commit> [<version>]]  needs GH_TOKEN and REPO; empty or no commit = origin/main.
#                                               With a version vMAJOR.MINOR.PATCH[-pre] the run may also come from
#                                               release/MAJOR.MINOR (a 1.3.x tag from release/1.3), never another branch.
#   require-post-merge.sh release-branch <version>  prints release/MAJOR.MINOR for a version, or exits 1
#   require-post-merge.sh check-jobs <jobs.json> [<patterns file>...]   the jobs of one run (the API's {"jobs": [...]});
#                                               prints what is wrong and exits 1, or exits 0. Default pattern file is
#                                               post-merge-jobs.txt. Used by the issue job and the tests.
# The job list is .github/scripts/post-merge-jobs.txt (one regular expression per line, matched against job names).
# The Apple compile jobs (nightly-compile-jobs.txt) are not listed there: they run on every full run, so a green run
# of ci.yml (CI summary) already requires them; only the nightly issue (post-merge-issue.sh) reads that list.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
patterns() { # <pattern file>...
    local f
    for f in "$@"; do jq -R . "${f}"; done | jq -s 'map(select(length > 0))'
}

check_jobs() { # <jobs.json> [<pattern file>...]
    local file="$1" pats problems
    shift
    [ "$#" -gt 0 ] || set -- "${here}/post-merge-jobs.txt"
    pats="$(patterns "$@")"
    problems="$(jq -r --argjson pats "${pats}" '
        .jobs as $jobs
        | $pats[] as $p
        | [$jobs[] | select(.name | test($p))] as $m
        | if ($m | length) == 0 then "no job matching \($p) in the run"
          else $m[] | select(.conclusion != "success") | "\(.name): \(.conclusion // .status)" end
    ' "${file}")"
    if [ -n "${problems}" ]; then
        printf '%s\n' "${problems}"
        return 1
    fi
}

release_branch() {
    if [[ "$1" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta|rc)\.[1-9][0-9]*)?$ ]]; then
        echo "release/${BASH_REMATCH[1]}.${BASH_REMATCH[2]}"
    else
        return 1
    fi
}

if [ "${1:-}" = release-branch ]; then
    release_branch "$2"
    exit $?
fi

if [ "${1:-}" = check-jobs ]; then
    shift
    check_jobs "$@"
    exit $?
fi

: "${GH_TOKEN:?GH_TOKEN is required}"
: "${REPO:?REPO is required}"
target="${1:-}"
rb="-"
if [ -n "${2:-}" ]; then
    rb="$(release_branch "$2")" || { echo "::error::${2} is not a release version."; exit 1; }
fi
if [ -z "${target}" ]; then
    target="$(git rev-parse origin/main)"
elif ! target="$(git rev-parse --verify --quiet --end-of-options "${target}^{commit}")"; then
    echo "::error::${1} is not a commit in this repository."
    exit 1
fi

runs_json="$(gh api --method GET "repos/${REPO}/actions/workflows/ci.yml/runs" \
    -f status=completed -f head_sha="${target}" -f per_page=50)"
if [ "$(jq -r '.total_count // 0' <<< "${runs_json}")" -gt "$(jq -r '.workflow_runs | length' <<< "${runs_json}")" ]; then
    echo "::error::CI workflow runs query returned paginated results."
    exit 1
fi
candidates="$(jq -c --arg sha "${target}" --arg rb "${rb}" '
    [ .workflow_runs[]
      | select(.head_sha == $sha and (.head_branch == "main" or .head_branch == $rb) and .conclusion == "success")
      | select(.event == "push" or .event == "workflow_dispatch") ]
    | sort_by(.created_at, .run_attempt) | reverse | .[]' <<< "${runs_json}")"

report=""
while IFS= read -r run; do
    [ -n "${run}" ] || continue
    id="$(jq -r '.id' <<< "${run}")"
    url="$(jq -r '.html_url' <<< "${run}")"
    event="$(jq -r '.event' <<< "${run}")"
    jobs_file="$(mktemp)"
    gh api --method GET "repos/${REPO}/actions/runs/${id}/jobs" -f filter=latest -f per_page=100 > "${jobs_file}"
    if [ "$(jq -r '.total_count // 0' "${jobs_file}")" -gt "$(jq -r '.jobs | length' "${jobs_file}")" ]; then
        echo "::error::CI workflow jobs query returned paginated results."
        exit 1
    fi
    if problems="$(check_jobs "${jobs_file}")"; then
        rm -f "${jobs_file}"
        echo "Post-merge Apple jobs are green on ${target} in ${event} run ${url}"
        if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
            echo "| Post-merge Apple jobs | ${url} |" >> "${GITHUB_STEP_SUMMARY}"
        fi
        exit 0
    fi
    rm -f "${jobs_file}"
    report="${report}${url} (${event}): $(tr '\n' ';' <<< "${problems}")"$'\n'
done <<< "${candidates}"

echo "::error::The post-merge Apple jobs (macOS sidebar geometry, macOS UI tests and accessibility audit, macOS screenshots and comparison with main, iOS screenshots, iOS UI tests) are not all success for ${target}. A tag needs them green on this exact commit: the push run of ci.yml on main (or on the tag's release/MAJOR.MINOR), or a manual full run of ci.yml there for it (the merge queue does not count, and neither does a nightly run that skipped these jobs as already verified)."
if [ -n "${report}" ]; then
    echo "Runs checked:"
    printf '%s' "${report}"
else
    echo "No successful push or workflow_dispatch run of ci.yml on main or ${rb} was found for ${target}."
fi
echo "Fix: wait for the push run of ${target} to finish green, or dispatch ci.yml on main (workflow_dispatch) while ${target} is the head of main; then run this again."
exit 1

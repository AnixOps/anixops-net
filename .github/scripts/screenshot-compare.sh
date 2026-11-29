#!/usr/bin/env bash
# Compares this pull request's screenshots of one platform (macOS, iOS) with the ones the main branch took, shot
# by shot, and fails when a shot changed that the pull request description does not acknowledge on a
# "界面变化：" line (docs/ui-ux.md).
# Usage: screenshot-compare.sh <directory of this run's screenshots> <working directory> <platform> <label>
#   <platform> names the artifact main uploads (`<platform>-screenshots-<commit>`) and prefixes every shot's name
#   (`<platform>-home-light`), so one acknowledgement never covers the same page on another platform.
# Needs GH_TOKEN, REPO (owner/name), PR (number; several, space separated, in a merge queue group) and BASE_SHA
# (the pull request's base commit, or the merge queue run's base).
#
# The base pictures are not taken again: every push to main that touches the Apple apps uploads its screenshots,
# so the newest such artifact at or before the base commit shows main as it is. A screenshot run writes an empty
# `.complete` file after the last shot and nothing else counts as finished: a cancelled run still uploads whatever
# it had taken (the upload step runs always) and would otherwise show up as a baseline in which every other page
# is "新增". Only a directory with `.complete` and without `.incomplete` is compared, on either side; an artifact
# of main without the marker is skipped with a warning and the next older commit is tried. When none can be found
# (expired, not taken yet, incomplete, or the screenshots could not be taken on this machine) the comparison is
# skipped with a warning instead of failing a pull request for something it did not do.
set -euo pipefail

after="$1"
work="$2"
platform="$3"
label="$4"
mkdir -p "${work}"

if [ ! -e "${after}/.complete" ] || [ -e "${after}/.incomplete" ] || ! ls "${after}"/*.png > /dev/null 2>&1; then
    echo "::warning::the ${platform} screenshots of this run are incomplete (no .complete marker); nothing to compare"
    exit 0
fi

rm -rf "${work}/base" "${work}/before" "${work}/after"
mkdir -p "${work}/base" "${work}/before" "${work}/after"

base_dir=""
base_commit=""
pending=""
for commit in $(gh api "repos/${REPO}/commits?sha=${BASE_SHA}&per_page=30" --jq '.[].sha'); do
    base_id="$(gh api "repos/${REPO}/actions/artifacts?name=${platform}-screenshots-${commit}&per_page=1" \
        --jq '[.artifacts[] | select(.expired == false)][0].id // empty')"
    if [ -n "${base_id}" ]; then
        candidate="${work}/base/${commit}"
        mkdir -p "${candidate}"
        gh api "repos/${REPO}/actions/artifacts/${base_id}/zip" > "${work}/base/${commit}.zip"
        unzip -q -o "${work}/base/${commit}.zip" -d "${candidate}"
        if [ -e "${candidate}/.complete" ] && [ ! -e "${candidate}/.incomplete" ]; then
            base_dir="${candidate}"
            base_commit="${commit}"
            break
        fi
        echo "::warning::the ${platform} screenshots of main at ${commit:0:7} are incomplete (the run was cancelled or failed part way); trying an older commit"
        continue
    fi
    # A newer commit of main whose CI has not finished has no screenshots yet. The comparison then falls back to
    # an older commit and can show changes that main already has; say so instead of leaving a puzzle.
    running="$(gh api "repos/${REPO}/actions/runs?head_sha=${commit}&per_page=30" \
        --jq '[.workflow_runs[] | select(.name == "CI" and .status != "completed")] | length' 2> /dev/null || echo 0)"
    if [ "${running}" != "0" ]; then
        pending="${pending:+${pending}, }${commit:0:7}"
    fi
done
if [ -z "${base_dir}" ]; then
    echo "::warning::no complete ${platform} screenshots from main within 30 commits of ${BASE_SHA}; nothing to compare with"
    exit 0
fi
echo "Comparing with the screenshots of main at ${base_commit}"
if [ -n "${pending}" ]; then
    echo "::warning::main 在 ${pending} 的 CI 还没跑完，这次只能和更早的 ${base_commit:0:7} 比；下面若列出本 PR 没碰过的截图，等 main 跑完后重跑这个 job"
fi

for file in "${base_dir}"/*.png; do
    [ -e "${file}" ] && cp "${file}" "${work}/before/${platform}-$(basename "${file}")"
done
for file in "${after}"/*.png; do
    cp "${file}" "${work}/after/${platform}-$(basename "${file}")"
done

npm install --prefix "${work}/tools" --no-audit --no-fund pixelmatch@5.3.0 pngjs@7.0.0 > /dev/null
# Read now, not from the event: re-running the job after editing the description must see the new text.
if [ -z "${PR// /}" ]; then
    echo "::error::no pull request to read the description of"
    exit 1
fi
PR_BODY=""
for number in ${PR}; do
    PR_BODY="${PR_BODY}"$'\n'"$(gh api "repos/${REPO}/pulls/${number}" --jq '.body // ""')"
done
export PR_BODY
NODE_PATH="${work}/tools/node_modules" node "$(dirname "$0")/screenshot-diff/diff.cjs" \
    --before "${work}/before" --after "${work}/after" --report "${work}/report" --label "${label}"

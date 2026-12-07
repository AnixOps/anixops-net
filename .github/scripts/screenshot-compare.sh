#!/usr/bin/env bash
# Compares this pull request's screenshots of one platform (macOS, iOS) with the ones the main branch took, shot
# by shot, and fails when a shot changed that the pull request description does not acknowledge on a
# "界面变化：" line (docs/ui-ux.md).
# Usage: screenshot-compare.sh <directory of this run's screenshots> <working directory> <platform> <label>
#   <platform> names the artifact main uploads (`<platform>-screenshots-<commit>`) and prefixes every shot's name
#   (`<platform>-home-light`), so one acknowledgement never covers the same page on another platform.
# Needs GH_TOKEN, REPO (owner/name), PR (number; several, space separated, in a merge queue group) and BASE_SHA
# (the pull request's base commit, or the merge queue run's base). On main after the merge, PR is the pull request(s)
# of the commit and BASE_SHA its parent (post-merge-prs.sh), with POST_MERGE=true.
#
# The base pictures are not taken again: every push to main that touches the Apple apps uploads its screenshots,
# so the newest such artifact at or before the base commit shows main as it is. Only a complete set counts: it
# carries the `.complete` marker of screenshot-complete.sh. When none can be found (expired, not taken yet,
# incomplete) the comparison is skipped with a warning (a bootstrap: every page then shows as new). This run's own
# set must be complete, though: an incomplete one fails, never skips.
set -euo pipefail

after="$1"
work="$2"
platform="$3"
label="$4"
mkdir -p "${work}"

here="$(cd "$(dirname "$0")" && pwd)"
if [ -e "${after}/.incomplete" ] || ! ls "${after}"/*.png > /dev/null 2>&1; then
    echo "::error::the ${platform} screenshots of this run are incomplete; the capture must complete before they can be compared"
    exit 1
fi
if ! reason="$(bash "${here}/screenshot-complete.sh" check "${after}")"; then
    echo "::error::the ${platform} screenshots of this run are incomplete (${reason}); the capture must complete before they can be compared"
    exit 1
fi

# A baseline counts only with a valid completeness marker (screenshot-complete.sh): a job the platform cancelled
# midway still uploaded the few shots it had taken, and comparing with those reports every other shot as "new".
# Such an artifact is skipped, with the reason, and the walk goes on to the next older commit.
base_id=""
base_commit=""
pending=""
newer=""
for commit in $(gh api "repos/${REPO}/commits?sha=${BASE_SHA}&per_page=30" --jq '.[].sha'); do
    id="$(gh api "repos/${REPO}/actions/artifacts?name=${platform}-screenshots-${commit}&per_page=1" \
        --jq '[.artifacts[] | select(.expired == false)][0].id // empty')"
    if [ -n "${id}" ]; then
        rm -rf "${work}/base"
        mkdir -p "${work}/base"
        gh api "repos/${REPO}/actions/artifacts/${id}/zip" > "${work}/base.zip"
        unzip -q -o "${work}/base.zip" -d "${work}/base"
        if [ -e "${work}/base/.incomplete" ]; then
            reason="flagged .incomplete"
        else
            reason=""
            bash "${here}/screenshot-complete.sh" check "${work}/base" > "${work}/base-check.txt" || reason="$(cat "${work}/base-check.txt")"
        fi
        if [ -z "${reason}" ]; then
            base_id="${id}"
            base_commit="${commit}"
            break
        fi
        echo "Skipping the ${platform} screenshots of main at ${commit:0:7} (artifact ${id}): ${reason}"
        newer="${newer:+${newer} }${commit}"
        continue
    fi
    newer="${newer:+${newer} }${commit}"
    # A newer commit of main whose CI has not finished has no screenshots yet. The comparison then falls back to
    # an older commit and can show changes that main already has; say so instead of leaving a puzzle.
    running="$(gh api "repos/${REPO}/actions/runs?head_sha=${commit}&per_page=30" \
        --jq '[.workflow_runs[] | select(.name == "CI" and .status != "completed")] | length' 2> /dev/null || echo 0)"
    if [ "${running}" != "0" ]; then
        pending="${pending:+${pending}, }${commit:0:7}"
    fi
done
if [ -z "${base_id}" ]; then
    echo "::warning::no complete ${platform} screenshots from main within 30 commits of ${BASE_SHA}; nothing to compare with"
    exit 0
fi
echo "Comparing with the screenshots of main at ${base_commit}"
# The baseline is older than the comparison base: main's commits since then (${newer}) changed the pictures without
# a baseline of their own. Their pull requests' descriptions acknowledged those changes, so they count like the
# pull requests of this run (a merge queue cannot "rerun after main finishes"; the pull request would be ejected).
extra=""
included=""
for commit in ${newer}; do
    found="$(gh api "repos/${REPO}/commits/${commit}/pulls" --jq '.[].number' 2> /dev/null || true)"
    if [ -z "${found}" ]; then
        found="$(gh api "repos/${REPO}/commits/${commit}" --jq '.commit.message | split("\n")[0]' 2> /dev/null \
            | sed -nE 's/.*\(#([0-9]+)\)$/\1/p' || true)"
    fi
    for number in ${found}; do
        case " ${PR} ${extra} " in *" ${number} "*) continue ;; esac
        extra="${extra:+${extra} }${number}"
        included="${included:+${included}, }#${number} (${commit:0:7})"
    done
done
if [ -n "${newer}" ]; then
    echo "::warning::main 在 ${pending:-${newer// /, }} 还没有可用的截图基线，这次和更早的 ${base_commit:0:7} 比；其间已合并的 PR 的界面变化确认也一并计入：${included:-无}"
fi

rm -rf "${work}/before" "${work}/after"
mkdir -p "${work}/before" "${work}/after"

for file in "${work}/base"/*.png; do
    [ -e "${file}" ] && cp "${file}" "${work}/before/${platform}-$(basename "${file}")"
done
for file in "${after}"/*.png; do
    cp "${file}" "${work}/after/${platform}-$(basename "${file}")"
done

npm install --prefix "${work}/tools" --no-audit --no-fund pixelmatch@5.3.0 pngjs@7.0.0 > /dev/null
# Read now, not from the event: re-running the job after editing the description must see the new text.
# Post-merge (POST_MERGE=true, a run on main): the pull requests are those of the commit and of the commits without a
# baseline. A commit no pull request reaches (a direct push) has none to read; an empty description acknowledges
# nothing, so any change still fails exactly as it does on a pull request.
if [ -z "${PR// /}" ] && [ "${POST_MERGE:-false}" != true ]; then
    echo "::error::no pull request to read the description of"
    exit 1
fi
# The descriptions go to a file, not the environment: with the pull requests a baseline fallback adds, they can pass
# the kernel's limit for one environment string (128 KiB), and then every program started after it fails with
# "Argument list too long".
body_file="${work}/pr-body.md"
: > "${body_file}"
for number in ${PR} ${extra}; do
    { echo; gh api "repos/${REPO}/pulls/${number}" --jq '.body // ""'; } >> "${body_file}"
done
export PR_BODY_FILE="${body_file}"
NODE_PATH="${work}/tools/node_modules" node "$(dirname "$0")/screenshot-diff/diff.cjs" \
    --before "${work}/before" --after "${work}/after" --report "${work}/report" --label "${label}"

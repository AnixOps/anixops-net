#!/usr/bin/env bash
# After a full run of ci.yml on main (nightly dispatch, release-candidate push, manual release validation): opens,
# updates or closes the issue for the Apple compile jobs and the post-merge Apple jobs (docs/release-strategy.md).
# macOS never runs before the merge, so this is where a break from the last day's pull requests shows up.
#   - A watched job failed: open an issue labelled `post-merge-failure` that names the pull request(s) merged
#     since the last green run of those jobs and the rule "当天修根因"; when one is already open, comment on it.
#   - All of them passed: comment on and close every open `post-merge-failure` issue.
#   - They did not run (documentation-only push) or the run is only partly known: nothing changes.
# Needs GH_TOKEN, REPO, SHA, RUN_ID, RUN_URL and RESULTS (toJSON(needs) of the workflow job).
# release.yml (packages and parity gate after the merge, nightly) reuses it with its own settings; ci.yml sets none:
#   ISSUE_LABEL      label of the issue (default post-merge-failure; one label per workflow, or one workflow's green run
#                    would close the other's issue)
#   LABEL_DESC       description of that label when it is created
#   WORKFLOW_FILE    workflow whose earlier green runs bound the suspects (default ci.yml)
#   WATCHED_JOBS     lines "<job id>=<title>" of the jobs that count (default: the Apple compile and post-merge jobs)
#   POST_VERIFIED    "true" when the run skipped the post-merge jobs because the commit already passed them (nightly)
#   CHECKS_NAME      what the jobs are called in the issue text (default: 后置检查（Apple UI 测试和截图比对）)
#   FIX_HINT, GREEN_TEXT  two phrases of the issue text (defaults: the screenshot confirmation advice; 后置检查全绿的运行)
#   BLAME            "false": the failure does not come from a merge (a scheduled check of main against news from outside,
#                    dependency-advisories.yml): no earlier runs or pull requests are looked up and nobody is named or
#                    assigned; the issue text is the failed jobs, the commit, the run and FIX_HINT, GREEN_TEXT.
#   GREEN_RUN        "jobs" (default): a run is green when require-post-merge.sh check-jobs accepts its jobs;
#                    "run": a successful run is green, if one of its jobs named GREEN_JOB_PREFIX... succeeded (a run that
#                    skipped the slow jobs proves nothing)
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
label="${ISSUE_LABEL:-post-merge-failure}"
label_desc="${LABEL_DESC:-main 上的 Apple 检查（编译、UI 测试、截图比对）失败}"
workflow_file="${WORKFLOW_FILE:-ci.yml}"
checks_name="${CHECKS_NAME:-Apple 检查（编译、UI 测试和截图比对）}"
green_run="${GREEN_RUN:-jobs}"
green_job_prefix="${GREEN_JOB_PREFIX:-}"
fix_hint="${FIX_HINT:-截图变化未确认时，在对应 PR 的描述里补 \`界面变化：\` 行后重跑失败的 job。}"
green_text="${GREEN_TEXT:-Apple 检查全绿的运行（含夜间运行）}"
watched_jobs="${WATCHED_JOBS:-swift=Swift package build and test
apple-ios-runtime=iOS runtime libraries
ios-xcode-build=iOS and macOS Xcode build
apple-release-compile=iOS and macOS Release compile
apple-mac-ui-tests=macOS UI tests and accessibility audit
apple-mac-sidebar=macOS sidebar geometry
apple-mac-screenshots=macOS screenshots and comparison with main
apple-ios-screenshots-shoot=iOS screenshots (shoot)
apple-ios-screenshots=iOS screenshots
apple-ios-tests=iOS UI tests
apple-ios-parity=iOS feature-parity gate
apple-mac-parity=macOS feature-parity gate}"
post_jobs=()
declare -A title_of=()
while IFS='=' read -r job title; do
    [ -n "${job}" ] || continue
    post_jobs+=("${job}")
    title_of["${job}"]="${title}"
done <<< "${watched_jobs}"

failed=()
successes=0
for job in "${post_jobs[@]}"; do
    result="$(jq -r --arg j "${job}" '.[$j].result // "missing"' <<< "${RESULTS}")"
    case "${result}" in
        failure | cancelled) failed+=("${title_of[${job}]} (${result})") ;;
        success) successes=$((successes + 1)) ;;
        skipped) [ "${POST_VERIFIED:-false}" = true ] && [[ "${job}" != swift && "${job}" != apple-ios-runtime && "${job}" != ios-xcode-build && "${job}" != apple-release-compile ]] && successes=$((successes + 1)) ;;
    esac
done

open_issues() {
    gh api --method GET "repos/${REPO}/issues" -f labels="${label}" -f state=open -f per_page=50 \
        --jq '[.[] | select(.pull_request == null)] | .[].number'
}

if [ "${#failed[@]}" -eq 0 ]; then
    if [ "${successes}" -ne "${#post_jobs[@]}" ]; then
        echo "The watched jobs did not all run; the issue is left as it is."
        exit 0
    fi
    for number in $(open_issues); do
        gh api --method POST "repos/${REPO}/issues/${number}/comments" \
            -f body="main 在 ${SHA:0:7} 上的${checks_name}已全部通过：${RUN_URL}。关闭这条 issue。" > /dev/null
        gh api --method PATCH "repos/${REPO}/issues/${number}" -f state=closed -f state_reason=completed > /dev/null
        echo "Closed issue #${number}"
    done
    exit 0
fi

# Opens the issue, or comments on the one already open. Arguments: title, body, then the logins to assign.
report() {
    local title="$1" body="$2" existing login
    shift 2
    gh api --method POST "repos/${REPO}/labels" -f name="${label}" -f color="B60205" \
        -f description="${label_desc}" > /dev/null 2>&1 || true
    existing="$(open_issues | head -n1)"
    if [ -n "${existing}" ]; then
        gh api --method POST "repos/${REPO}/issues/${existing}/comments" -f body="${body}" > /dev/null
        echo "Commented on issue #${existing}"
        return
    fi
    local args=(-f title="${title}" -f body="${body}" -f "labels[]=${label}")
    for login in "$@"; do
        args+=(-f "assignees[]=${login}")
    done
    gh api --method POST "repos/${REPO}/issues" "${args[@]}" --jq '"Opened issue #\(.number)"' \
        || gh api --method POST "repos/${REPO}/issues" -f title="${title}" -f body="${body}" -f "labels[]=${label}" --jq '"Opened issue #\(.number)"'
}

failed_list="$(printf '%s、' "${failed[@]}")"; failed_list="${failed_list%、}"

if [ "${BLAME:-true}" = false ]; then
    report "${label}: ${failed_list} 在 main ${SHA:0:7} 失败" "main 上的${checks_name}失败：${failed_list}

- 提交：${SHA}
- 运行：${RUN_URL}

${fix_hint}${green_text}会自动在此评论并关闭这条 issue。"
    exit 0
fi

# Pull requests merged since the last run of ci.yml on main in which all the watched jobs were green. A nightly run
# that skipped the post-merge jobs as already verified counts when its compile jobs passed.
created="$(gh api "repos/${REPO}/actions/runs/${RUN_ID}" --jq '.created_at')"
last_green=""
while read -r id head event title; do
    [ -n "${id}" ] || continue
    gh api --method GET "repos/${REPO}/actions/runs/${id}/jobs" -f filter=latest -f per_page=100 > "${RUNNER_TEMP:-/tmp}/pm-jobs.json"
    if [ "${green_run}" = run ]; then
        green=false
        jq -e --arg p "${green_job_prefix}" 'any(.jobs[]; (.name | startswith($p)) and .conclusion == "success")' \
            "${RUNNER_TEMP:-/tmp}/pm-jobs.json" > /dev/null && green=true
    else
        green=false
        bash "${here}/require-post-merge.sh" check-jobs "${RUNNER_TEMP:-/tmp}/pm-jobs.json" \
            "${here}/post-merge-jobs.txt" "${here}/nightly-compile-jobs.txt" > /dev/null && green=true
        # A nightly run: a workflow_dispatch named "CI nightly" (ci.yml run-name; the runs API does not expose the
        # nightly input), or a run of the former schedule trigger.
        if [ "${green}" = false ] && { [ "${event}" = schedule ] || { [ "${event}" = workflow_dispatch ] && [ "${title}" = "CI nightly" ]; }; }; then
            bash "${here}/require-post-merge.sh" check-jobs "${RUNNER_TEMP:-/tmp}/pm-jobs.json" \
                "${here}/nightly-compile-jobs.txt" > /dev/null && green=true
        fi
    fi
    if [ "${green}" = true ]; then
        last_green="${head}"
        break
    fi
done < <(gh api --method GET "repos/${REPO}/actions/workflows/${workflow_file}/runs" -f branch=main -f status=completed -f per_page=50 \
    | jq -r --arg created "${created}" --argjson self "${RUN_ID}" '
        [.workflow_runs[] | select(.id != $self and .created_at < $created and .conclusion == "success"
            and (.event == "push" or .event == "workflow_dispatch" or .event == "schedule"))]
        | sort_by(.created_at) | reverse | .[:15][] | "\(.id) \(.head_sha) \(.event) \(.display_title)"')

if [ -n "${last_green}" ]; then
    commits="$(gh api --method GET "repos/${REPO}/compare/${last_green}...${SHA}" --jq '.commits[].sha' || true)"
    scope="自上一次${checks_name}全绿的提交 ${last_green:0:7} 之后"
else
    commits="$(gh api --method GET "repos/${REPO}/commits" -f sha="${SHA}" -f per_page=10 --jq '.[].sha' || true)"
    scope="没有找到更早的全绿运行，列出最近 10 个提交"
fi
[ -n "${commits}" ] || commits="${SHA}"

suspects=""
logins=""
for commit in ${commits}; do
    numbers="$(gh api "repos/${REPO}/commits/${commit}/pulls" --jq '.[].number' 2> /dev/null || true)"
    if [ -z "${numbers}" ]; then
        numbers="$(gh api "repos/${REPO}/commits/${commit}" --jq '.commit.message | split("\n")[0]' 2> /dev/null \
            | sed -nE 's/.*\(#([0-9]+)\)$/\1/p' || true)"
    fi
    if [ -z "${numbers}" ]; then
        suspects="${suspects}- 提交 ${commit:0:7}（没有对应的 PR）"$'\n'
        continue
    fi
    for number in ${numbers}; do
        case " ${seen:-} " in *" ${number} "*) continue ;; esac
        seen="${seen:-} ${number}"
        info="$(gh api "repos/${REPO}/pulls/${number}" --jq '"\(.title)\t\(.user.login)\t\(.user.type)"')"
        title="$(cut -f1 <<< "${info}")"; login="$(cut -f2 <<< "${info}")"; kind="$(cut -f3 <<< "${info}")"
        suspects="${suspects}- #${number} ${title}（提交 ${commit:0:7}，作者 ${login}）"$'\n'
        [ "${kind}" = User ] && logins="${logins} ${login}"
    done
done
first_pr="$(sed -nE 's/^- #([0-9]+) .*/\1/p' <<< "${suspects}" | head -n1)"

body="main 上的${checks_name}失败：${failed_list}

- 提交：${SHA}
- 运行：${RUN_URL}
- 嫌疑 PR（${scope}合入的）：
${suspects:-- 未能确定}
规则：**当天修根因**。优先在当天提交修复根因的 PR（不要重跑掩盖、不要放宽断言、容差或超时）；${fix_hint}${green_text}会自动在此评论并关闭这条 issue。发布 tag 需要这些 job 在目标提交上全部成功（release-tag.yml）。"

# shellcheck disable=SC2046
report "${label}: ${failed_list} 在 main ${SHA:0:7} 失败${first_pr:+（疑似 PR #${first_pr}）}" "${body}" \
    $(printf '%s\n' ${logins} | sort -u)

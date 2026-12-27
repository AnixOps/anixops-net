#!/usr/bin/env bash
# Pins the BLAME=false path of post-merge-issue.sh (dependency-advisories.yml): a failure opens one issue without
# looking up runs or pull requests, a second failure comments on it, a success closes it. gh is a stub.
# Also pins that the scheduled check and ci.yml install the same cargo-deny.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT

cat > "${tmp}/gh" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "${GH_LOG}"
case "$*" in
    "api --method GET repos/o/r/issues "*) [ -z "${OPEN_ISSUE}" ] || echo "${OPEN_ISSUE}" ;;
esac
STUB
chmod +x "${tmp}/gh"

fail() { echo "FAIL: $1" >&2; cat "${tmp}/log" >&2; exit 1; }

run() { # <result of the advisories job> <open issue number or empty>
    : > "${tmp}/log"
    PATH="${tmp}:${PATH}" GH_LOG="${tmp}/log" OPEN_ISSUE="$2" GH_TOKEN=x REPO=o/r SHA=0123456789abcdef \
        RUN_ID=1 RUN_URL=https://example.invalid/run RESULTS="{\"advisories\":{\"result\":\"$1\"}}" \
        BLAME=false ISSUE_LABEL=dependency-advisory WATCHED_JOBS='advisories=cargo-deny advisories' \
        bash "${here}/post-merge-issue.sh" > /dev/null
}

run failure ""
grep -q '^api --method POST repos/o/r/issues -f title=dependency-advisory: ' "${tmp}/log" || fail "no issue was opened"
if grep -qE '/actions/|/compare/|/commits|/pulls|assignees|/comments' "${tmp}/log"; then fail "a suspect was looked up or named"; fi

run failure 7
grep -q '^api --method POST repos/o/r/issues/7/comments ' "${tmp}/log" || fail "the open issue got no comment"
if grep -q '^api --method POST repos/o/r/issues -f title=' "${tmp}/log"; then fail "a second issue was opened"; fi

run success 7
grep -q '^api --method POST repos/o/r/issues/7/comments ' "${tmp}/log" || fail "no recovery comment"
grep -q '^api --method PATCH repos/o/r/issues/7 -f state=closed' "${tmp}/log" || fail "the issue was not closed"

run skipped 7
[ ! -s "${tmp}/log" ] || fail "a skipped check touched the issue"

workflows="${here}/../workflows"
versions="$(grep -ho 'tool: cargo-deny@[0-9.]*' "${workflows}/ci.yml" "${workflows}/dependency-advisories.yml")"
[ "$(wc -l <<< "${versions}")" -eq 2 ] && [ "$(sort -u <<< "${versions}" | wc -l)" -eq 1 ] \
    || { echo "FAIL: ci.yml and dependency-advisories.yml install different cargo-deny versions: ${versions}" >&2; exit 1; }

echo "post-merge-issue.sh: all cases pass"

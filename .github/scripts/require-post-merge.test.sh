#!/usr/bin/env bash
# Pins the job check of require-post-merge.sh: a run passes only when every post-merge Apple job matched by
# post-merge-jobs.txt exists and concluded success.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT

jobs_json() { # <conclusion of the iOS UI tests job> [omit the macOS screenshots job]
    local ios_tests="$1" skip_mac="${2:-}"
    jq -n --arg ios "${ios_tests}" --arg skip "${skip_mac}" '
        {jobs: ([
            {name: "CI summary", conclusion: "success"},
            {name: "macOS UI tests and accessibility audit (shard 1)", conclusion: "success"},
            {name: "macOS UI tests and accessibility audit (shard 2)", conclusion: "success"},
            {name: "macOS UI tests and accessibility audit (shard 3)", conclusion: "success"},
            {name: "macOS sidebar geometry (en, light)", conclusion: "success"},
            {name: "macOS sidebar geometry (en, dark)", conclusion: "success"},
            {name: "macOS sidebar geometry (zh-Hans, light)", conclusion: "success"},
            {name: "macOS sidebar geometry (zh-Hans, dark)", conclusion: "success"},
            {name: "macOS screenshots and comparison with main", conclusion: "success"},
            {name: "iOS screenshots (part 1)", conclusion: "success"},
            {name: "iOS screenshots (part 2)", conclusion: "success"},
            {name: "iOS screenshots", conclusion: "success"},
            {name: "iOS UI tests (entry)", conclusion: $ios}
        ] | map(select($skip == "" or .name != "macOS screenshots and comparison with main")))}'
}

fail() { echo "FAIL: $1" >&2; exit 1; }

jobs_json success > "${tmp}/ok.json"
bash "${here}/require-post-merge.sh" check-jobs "${tmp}/ok.json" > /dev/null || fail "all green was refused"

jobs_json failure > "${tmp}/red.json"
if out="$(bash "${here}/require-post-merge.sh" check-jobs "${tmp}/red.json")"; then fail "a failed job was accepted"; fi
grep -q 'iOS UI tests (entry): failure' <<< "${out}" || fail "the failed job is not named: ${out}"

jobs_json skipped > "${tmp}/skipped.json"
if bash "${here}/require-post-merge.sh" check-jobs "${tmp}/skipped.json" > /dev/null; then fail "a skipped job was accepted"; fi

jobs_json success omit > "${tmp}/missing.json"
if out="$(bash "${here}/require-post-merge.sh" check-jobs "${tmp}/missing.json")"; then fail "a missing job was accepted"; fi
grep -q 'no job matching' <<< "${out}" || fail "the missing job is not reported: ${out}"

jq 'del(.jobs[] | select(.name == "macOS sidebar geometry (en, dark)"))' "${tmp}/ok.json" > "${tmp}/partial.json"
if bash "${here}/require-post-merge.sh" check-jobs "${tmp}/partial.json" > /dev/null; then
    fail "an incomplete sidebar matrix was accepted"
fi

echo '{"jobs": []}' > "${tmp}/empty.json"
if bash "${here}/require-post-merge.sh" check-jobs "${tmp}/empty.json" > /dev/null; then fail "a run without jobs was accepted"; fi
[ "$(bash "${here}/require-post-merge.sh" release-branch v1.3.2-rc.1)" = release/1.3 ] || fail "release branch of v1.3.2-rc.1"
[ "$(bash "${here}/require-post-merge.sh" release-branch v1.10.0)" = release/1.10 ] || fail "release branch of v1.10.0"
if bash "${here}/require-post-merge.sh" release-branch 1.3 > /dev/null 2>&1; then fail "a non-version was accepted"; fi
if bash "${here}/require-post-merge.sh" release-branch 'v1.3.2;x' > /dev/null 2>&1; then fail "a malformed version was accepted"; fi
echo "ok"

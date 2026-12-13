#!/usr/bin/env bash
# Input is the same list of changed paths that classify-changes.sh used.
# The label opts into UI tests for a PR with Apple inputs. It does not turn
# documentation or unrelated platform changes into Apple builds.
# The merge queue rule is looked up on the pull request's base branch (BASE_REF, default main): release/* has no
# queue, so a pull request into it compiles the Apple inputs itself instead of deferring them.
set -euo pipefail

case "${1:-}" in
  false) echo none; exit 0 ;;
  true) ;;
  *) echo "expected the apple flag from classify-changes.sh" >&2; exit 2 ;;
esac
paths="$(cat)"
preview="$(jq -r 'index("ci:apple") != null' <<< "${PR_LABELS:?}")"
if [[ "${preview}" == true ]]; then
  echo preview
elif bash "$(dirname "$0")/ci-path-rules.sh" apple-ui <<< "${paths}"; then
  echo compile
elif [[ "$?" != 1 ]]; then
  echo "Apple path check failed" >&2
  exit 1
elif gh api "repos/${REPO:?}/rules/branches/$(sed 's|/|%2F|g' <<< "${BASE_REF:-main}")" \
    --jq '[.[] | select(.type == "merge_queue")] | length > 0' 2>/dev/null | grep -qx true; then
  echo defer
else
  # A missing rule or an API error cannot remove a required check.
  echo compile
fi

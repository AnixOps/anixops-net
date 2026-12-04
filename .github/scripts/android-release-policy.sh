#!/usr/bin/env bash
# Combine the candidate and protected-main Android test-only policies.
set -euo pipefail
version="${1:?Supply the client tag}"
candidate="${2:?Supply the candidate policy file}"
main="${3:?Supply the protected main policy file}"
here="$(cd "$(dirname "$0")" && pwd)"
candidate_distribution="$(bash "${here}/android-release-distribution.sh" "${version}" < "${candidate}")"
main_distribution="$(bash "${here}/android-release-distribution.sh" "${version}" < "${main}")"
case "${main_distribution}:${candidate_distribution}" in
  release:release) echo release ;;
  release:test|test:release|test:test) echo test ;;
  *) echo "::error::Unknown Android distribution policy." >&2; exit 1 ;;
esac

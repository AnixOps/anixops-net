#!/usr/bin/env bash
# Read the Android policy from the actual candidate and the protected main snapshot.
# "pack" computes the stricter result; "tag" must also reject stale workflows that
# would still publish an APK because their own policy says release.
set -euo pipefail
mode="${1:?Supply pack or tag}"
version="${2:?Supply the client tag}"
candidate="$(git rev-parse --verify --end-of-options "${3:?Supply the candidate revision}^{commit}")"
main="$(git rev-parse --verify --end-of-options "${4:?Supply the protected main revision}^{commit}")"
case "${mode}" in pack|tag) ;; *) echo "::error::Unknown Android policy check." >&2; exit 1 ;; esac
if [[ ! "${version}" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta|rc)\.[1-9][0-9]*)?$ ]]; then
  echo "::error::Invalid Android release tag." >&2
  exit 1
fi
policy=.github/android-test-release-lines.txt
here="$(cd "$(dirname "$0")" && pwd)"
main_dist="$(git show "${main}:${policy}" | bash "${here}/android-release-distribution.sh" "${version}")"
if git cat-file -e "${candidate}:${policy}" 2>/dev/null; then
  candidate_dist="$(git show "${candidate}:${policy}" | bash "${here}/android-release-distribution.sh" "${version}")"
elif [ "${mode}" = tag ]; then
  # Old candidates without this file have no test-only Android policy.
  candidate_dist=release
else
  echo "::error::Missing Android policy at candidate." >&2
  exit 1
fi

case "${mode}:${main_dist}:${candidate_dist}" in
  tag:test:release)
    echo "::error::Protected main requires test-only Android distribution for ${version}; the candidate workflow does not." >&2
    exit 1 ;;
  *:release:release) echo release ;;
  *:release:test|*:test:release|*:test:test) echo test ;;
  *) echo "::error::Unknown Android distribution policy." >&2; exit 1 ;;
esac

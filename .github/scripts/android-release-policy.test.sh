#!/usr/bin/env bash
# Offline synthetic Git history: no tag creation, signing, upload, or release dispatch.
set -euo pipefail
helper="$(cd "$(dirname "$0")" && pwd)/android-release-policy.sh"
# The shipped line table, not just a fixture, must exercise both sides of today's policy.
for line in 1.1 1.2 1.3 1.4; do
  case "${line}" in 1.2|1.3) expected=test ;; *) expected=release ;; esac
  for suffix in '' '-rc.1'; do
    actual="$(bash "${helper}" pack "v${line}.0${suffix}" HEAD HEAD)"
    [[ "${actual}" = "${expected}" ]] || { echo "Unexpected shipped line policy: ${line}" >&2; exit 1; }
  done
done
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
git -C "${work}" init -q
cd "${work}"
git config user.name "Android policy fixture"
git config user.email "fixture@example.invalid"
mkdir -p .github
git commit --allow-empty -qm initial
old="$(git rev-parse HEAD)"
policy=.github/android-test-release-lines.txt
printf '0.0\n' > "${policy}"
git add "${policy}"
git commit -qm unlisted
allow="$(git rev-parse HEAD)"
printf '1.2\n1.3\n' > "${policy}"
git add "${policy}"
git commit -qm test-lines
test_only="$(git rev-parse HEAD)"
printf '1.2\ninvalid\n' > "${policy}"
git add "${policy}"
git commit -qm malformed
bad="$(git rev-parse HEAD)"

expect() {
  local want="$1" got
  shift
  got="$(bash "${helper}" "$@")"
  [[ "${got}" = "${want}" ]] || { echo "Expected ${want}, got ${got} ($1 $2)" >&2; exit 1; }
}
reject() {
  if bash "${helper}" "$@" >/dev/null 2>&1; then
    echo "Expected rejection ($1 $2)" >&2
    exit 1
  fi
}

for version in v1.2.0 v1.2.0-rc.1 v1.3.0 v1.3.0-rc.1; do
  for mode in tag pack; do
    expect test "${mode}" "${version}" "${test_only}" "${test_only}"
    expect test "${mode}" "${version}" "${test_only}" "${allow}"
    expect release "${mode}" "${version}" "${allow}" "${allow}"
    reject "${mode}" "${version}" "${bad}" "${test_only}"
    reject "${mode}" "${version}" "${test_only}" "${bad}"
    reject "${mode}" "${version}" "${test_only}" "${old}"
  done
  expect test pack "${version}" "${allow}" "${test_only}"
  reject tag "${version}" "${allow}" "${test_only}"
  reject tag "${version}" "${old}" "${test_only}"
  reject pack "${version}" "${old}" "${test_only}"
done
for version in v1.1.0 v1.1.0-rc.1 v1.4.0 v1.4.0-rc.1; do
  expect release tag "${version}" "${old}" "${test_only}"
  expect release tag "${version}" "${test_only}" "${test_only}"
  expect release pack "${version}" "${test_only}" "${test_only}"
done
reject pack invalid "${allow}" "${allow}"
echo "Android dual-source release and tag policy cases passed"

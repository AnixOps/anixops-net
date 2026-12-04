#!/usr/bin/env bash
# Either policy can require test-only distribution, and invalid inputs fail closed.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
printf '1.2\n' > "${work}/test"
printf '1.3\n' > "${work}/release"
printf 'invalid\n' > "${work}/invalid"
for candidate in release test; do
  for main in release test; do
    expected=test
    if [ "${candidate}:${main}" = release:release ]; then expected=release; fi
    actual="$(bash "${here}/android-release-policy.sh" v1.2.0-rc.1 "${work}/${candidate}" "${work}/${main}")"
    if [ "${actual}" != "${expected}" ]; then
      echo "::error::candidate=${candidate} main=${main}: expected ${expected}, got ${actual}"
      exit 1
    fi
  done
done
for candidate in release invalid; do
  for main in release invalid; do
    [ "${candidate}:${main}" = release:release ] && continue
    if bash "${here}/android-release-policy.sh" v1.2.0 "${work}/${candidate}" "${work}/${main}" >/dev/null 2>&1; then
      echo "::error::Invalid candidate=${candidate} main=${main} policy accepted"
      exit 1
    fi
  done
done

#!/usr/bin/env bash
# Android distribution for a validated client tag. The test-only release lines arrive on stdin.
set -euo pipefail

IFS=. read -r major minor _ <<< "${1:?Supply the client tag}"
distribution=release
while IFS= read -r line || [ -n "${line}" ]; do
  if [[ ! "${line}" =~ ^[0-9]+\.[0-9]+$ ]]; then
    echo "::error::Android test release lines must use major.minor, one per line." >&2
    exit 1
  fi
  if [ "${line}" = "${major#v}.${minor}" ]; then
    distribution=test
  fi
done
echo "${distribution}"

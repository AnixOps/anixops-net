#!/usr/bin/env bash
# Pins ci-path-rules.sh.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
failures=0
check() { # <mode> <want 0|1> <paths...>
  local mode="$1" want="$2" got
  shift 2
  printf '%s\n' "$@" | bash "${here}/ci-path-rules.sh" "${mode}"
  got=$?
  if [[ "${got}" != "${want}" ]]; then
    echo "::error::${mode} $*: expected exit ${want}, got ${got}"
    failures=$((failures + 1))
  fi
}
check release-candidate 0 docs/release-notes/v1.4.0.md
check release-candidate 0 docs/a.md docs/release-notes/v1.4.0-rc.1.md
check release-candidate 0 .github/release-platforms.json
check release-candidate 1 docs/release-strategy.md README.md
check release-candidate 1 apps/ios/project.yml
printf 'x\n' | bash "${here}/ci-path-rules.sh" bogus 2> /dev/null
[[ $? == 2 ]] || { echo "::error::unknown mode must exit 2"; failures=$((failures + 1)); }
if ((failures > 0)); then exit 1; fi

# A Linux change based on an older main should not inherit an unrelated Apple change.
# The move still needs the Linux tests even though its destination is documentation.
set -e
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT
(
  cd "${tmp}"
  git init -q -b main
  git config user.name CI
  git config user.email ci@example.com
  mkdir -p apps/linux-native
  echo old > apps/linux-native/example.rs
  git add .
  git commit -qm base
  git branch change
  mkdir -p apps/ios
  echo new > apps/ios/App.swift
  git add .
  git commit -qm apple
  git switch -q change
  mkdir docs
  git mv apps/linux-native/example.rs docs/example.md
  git commit -qm move
  git switch -q main
  git merge -q --no-edit change
  # A manual run on a branch is classified from its merge base with origin/main, not from main's tip.
  git update-ref refs/remotes/origin/main main^1
  git switch -q -c feature change
  paths="$(bash "${here}/ci-path-rules.sh" dispatch-paths)"
  [[ "${paths}" == $'apps/linux-native/example.rs\ndocs/example.md' ]] || {
    echo "::error::unexpected dispatch paths: ${paths}"
    exit 1
  }
  git update-ref -d refs/remotes/origin/main
  if bash "${here}/ci-path-rules.sh" dispatch-paths > /dev/null 2>&1; then
    echo "::error::dispatch-paths must fail without origin/main"
    exit 1
  fi
  git switch -q main
  paths="$(BASE_SHA=HEAD^1 HEAD_SHA=HEAD^2 bash "${here}/ci-path-rules.sh" pr-paths)"
  [[ "${paths}" == $'apps/linux-native/example.rs\ndocs/example.md' ]] || {
    echo "::error::unexpected PR paths: ${paths}"
    exit 1
  }
)
echo "ci-path-rules: all cases pass"

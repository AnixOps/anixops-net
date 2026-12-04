#!/usr/bin/env bash
# Exercises the production lookup loop without Xcode or wall-clock sleeps.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
source "${here}/ios-ui-container-readiness.sh"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
mkdir "${work}/data container" "${work}/partial answer"
touch "${work}/not a directory"

fail() {
    printf '::error::iOS container lookup (%s): %s\n' "${scenario}" "$*" >&2
    exit 1
}

ios_ui_readiness_clock() {
    read -r now < "${work}/clock"
}

advance_clock() {
    local previous
    read -r previous < "${work}/clock"
    printf '%s\n' "$((previous + $1))" > "${work}/clock"
}

sleep() {
    printf 'sleep %s\n' "$*" >> "${work}/calls"
    advance_clock "$1"
}

bounded() {
    local cap="$1" count
    shift
    [[ "$#" = 6 && "$*" = 'xcrun simctl get_app_container test-device io.example.app data' ]] ||
        fail "unexpected query: $*"
    printf 'query %s\n' "${cap}" >> "${work}/calls"
    case "${scenario}" in
        retry)
            count="$(grep -c '^query ' "${work}/calls")"
            if [ "${count}" = 1 ]; then
                # A timed-out subprocess can still leave a path on stdout.
                printf '%s\n' "${work}/partial answer"
                advance_clock "${cap}"
                return 124
            fi
            printf '%s\n' "${work}/data container"
            ;;
        invalid) printf '%s\n' "${work}/not a directory" ;;
        expiry)
            advance_clock "${cap}"
            return 124
            ;;
        already-expired) fail "invocation after deadline" ;;
    esac
}

expect_calls() {
    local actual
    actual="$(cat "${work}/calls")"
    [[ "${actual}" = "$1" ]] || fail "expected calls [$1], got [${actual}]"
}

check_case() {
    scenario="$1"
    local initial="$2" deadline="$3" expected="$4" calls="$5"
    printf '%s\n' "${initial}" > "${work}/clock"
    : > "${work}/calls"
    data_container=stale
    ios_ui_resolve_data_container test-device io.example.app "${deadline}" > "${work}/output"
    [[ "${data_container}" = "${expected}" ]] ||
        fail "expected data_container=[${expected}], got [${data_container}]"
    expect_calls "${calls}"
}

check_case retry 0 240 "${work}/data container" $'query 20\nsleep 5\nquery 20'
check_case invalid 0 240 '' $'query 20\nsleep 5\nquery 20\nsleep 5\nquery 20'
check_case invalid 235 240 '' $'query 5\nquery 5\nquery 5'
check_case expiry 233 240 '' 'query 7'
check_case already-expired 240 240 '' ''
check_case already-expired 241 240 '' ''
echo 'iOS container lookup: all cases behave'

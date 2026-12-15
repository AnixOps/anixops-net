#!/usr/bin/env bash
# The split of the Mac UI tests over apple-mac-ui-tests and apple-mac-sidebar (ci.yml).
# Usage:
#   mac-ui-shards.sh check          every test method of apps/ios/UITests/NetworkCoreMac is in exactly one shard
#   mac-ui-shards.sh tests <shard>  the -only-testing filters of a shard, one per line
#   mac-ui-shards.sh shards         the shard names, one per line
# The assignment is mac-ui-shards.txt; the test list is read from the Swift sources, so completeness is enforced,
# not trusted. SystemColourContrastTests is excluded: mac-contrast-tests.sh runs it on its own. ParityGateTests is
# excluded too: the feature-parity gate (apple-mac-parity, ci.yml) runs it alone, with the plan in the environment.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "${here}/../.." && pwd)"
plan="${here}/mac-ui-shards.txt"
sources="${root}/apps/ios/UITests/NetworkCoreMac"
target="NetworkCoreMacUITests"

assignments() { grep -Ev '^[[:space:]]*(#|$)' "${plan}"; }

# "<Class>/<method>" for every test method of every XCTestCase class in the sources, minus the exclusions.
discovered() {
    local file
    for file in "${sources}"/*.swift; do
        awk '
            /^[[:space:]]*(final[[:space:]]+)?class[[:space:]]+[A-Za-z0-9_]+[[:space:]]*:[[:space:]]*XCTestCase/ {
                line = $0
                sub(/^[[:space:]]*(final[[:space:]]+)?class[[:space:]]+/, "", line)
                sub(/[^A-Za-z0-9_].*$/, "", line)
                cls = line
            }
            /^[[:space:]]*func[[:space:]]+test[A-Za-z0-9_]*[[:space:]]*\(/ {
                line = $0
                sub(/^[[:space:]]*func[[:space:]]+/, "", line)
                sub(/[[:space:]]*\(.*$/, "", line)
                if (cls != "") print cls "/" line
            }
        ' "${file}"
    done | grep -Ev '^(SystemColourContrastTests|ParityGateTests)/' | LC_ALL=C sort
}

case "${1:-}" in
    check)
        status=0
        found="$(discovered)"
        if [ -z "${found}" ]; then
            echo "::error::no test methods found in ${sources}; the discovery in mac-ui-shards.sh is broken"
            exit 1
        fi
        assigned="$(assignments | awk '{print $2}' | LC_ALL=C sort)"
        while IFS= read -r test; do
            [ -n "${test}" ] || continue
            count="$(printf '%s\n' "${assigned}" | grep -cxF "${test}" || true)"
            if [ "${count}" -eq 0 ]; then
                echo "::error::${test} is in no shard of .github/scripts/mac-ui-shards.txt, so CI would not run it"
                status=1
            elif [ "${count}" -gt 1 ]; then
                echo "::error::${test} is in ${count} shards of .github/scripts/mac-ui-shards.txt"
                status=1
            fi
        done <<< "${found}"
        while IFS= read -r test; do
            [ -n "${test}" ] || continue
            if ! printf '%s\n' "${found}" | grep -qxF "${test}"; then
                echo "::error::${test} in mac-ui-shards.txt is not a test method of ${sources#"${root}/"}"
                status=1
            fi
        done <<< "$(printf '%s\n' "${assigned}" | uniq)"
        if ! assignments | awk 'NF != 2 || $1 !~ /^[0-9]+$/ {bad = 1} END {exit bad}'; then
            echo "::error::every line of mac-ui-shards.txt must be '<shard number> <Class>/<method>'"
            status=1
        fi
        if [ "${status}" -eq 0 ]; then
            echo "$(printf '%s\n' "${found}" | wc -l | tr -d ' ') test methods, each in exactly one of $(assignments | awk '{print $1}' | sort -u | wc -l | tr -d ' ') shards"
        fi
        exit "${status}"
        ;;
    tests)
        shard="${2:?usage: mac-ui-shards.sh tests <shard>}"
        out="$(assignments | awk -v s="${shard}" -v t="${target}" '$1 == s {print t "/" $2}')"
        if [ -z "${out}" ]; then
            echo "::error::shard ${shard} has no tests in mac-ui-shards.txt" >&2
            exit 1
        fi
        printf '%s\n' "${out}"
        ;;
    shards)
        assignments | awk '{print $1}' | sort -un
        ;;
    *)
        echo "usage: mac-ui-shards.sh check | tests <shard> | shards" >&2
        exit 2
        ;;
esac

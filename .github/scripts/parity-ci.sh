#!/usr/bin/env bash
# The feature-parity gate of iOS, macOS and Android in CI (docs/release-gate-parity.md): the runners write a report,
# parity_gate.py judges it. Same rule as the desktops' pull request mode: only a regression blocks (an entry that is
# `pass` in the base manifest and does not pass now); entries that are not there yet are listed, not failures.
#
#   parity-ci.sh plan     <platform> <plan.json>                 the entries the runner walks
#   parity-ci.sh evaluate <platform> <report.json> [summary.md]   judge the report; summary goes to the job summary
#                                                                 (PARITY_SCAN: the report of parity_gate.py scan, if any)
#
# The base manifest is the target branch's for a pull request and the pushed range's start for a push; with neither
# (a first run, a manual run, the merge queue) the manifest is compared with itself.
set -euo pipefail

manifest="docs/parity/features.json"
command="${1:?usage: parity-ci.sh plan|evaluate <platform> <file>}"
platform="${2:?platform}"
file="${3:?file}"

case "${command}" in
    plan)
        python3 -I .github/scripts/parity_gate.py plan --manifest "${manifest}" --platform "${platform}" --out "${file}"
        ;;
    evaluate)
        temp="${RUNNER_TEMP:-/tmp}"
        base="${temp}/base-features-${platform}.json"
        rm -f "${base}"
        case "${EVENT_NAME:-}" in
            pull_request)
                git fetch --no-tags --depth=1 origin "${BASE_REF}"
                python3 -I .github/scripts/parity_gate.py base --ref FETCH_HEAD --out "${base}"
                ;;
            push)
                if [[ -n "${PUSH_BEFORE:-}" && ! "${PUSH_BEFORE}" =~ ^0+$ ]] && git cat-file -e "${PUSH_BEFORE}^{commit}" 2> /dev/null; then
                    python3 -I .github/scripts/parity_gate.py base --ref "${PUSH_BEFORE}" --out "${base}"
                fi
                ;;
        esac
        baseline=()
        if [ -f "${base}" ]; then baseline=(--baseline "${base}"); fi
        scan=()
        if [ -n "${PARITY_SCAN:-}" ] && [ -f "${PARITY_SCAN}" ]; then scan=(--scan "${PARITY_SCAN}"); fi
        summary=()
        if [ -n "${4:-}" ]; then summary=(--summary "$4"); fi
        python3 -I .github/scripts/parity_gate.py evaluate --manifest "${manifest}" --platform "${platform}" --mode pr \
            --report "${file}" ${baseline[@]+"${baseline[@]}"} ${scan[@]+"${scan[@]}"} ${summary[@]+"${summary[@]}"}
        ;;
    *)
        echo "usage: parity-ci.sh plan|evaluate <platform> <file>" >&2
        exit 2
        ;;
esac

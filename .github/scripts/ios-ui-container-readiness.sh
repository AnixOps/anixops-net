#!/usr/bin/env bash
# Sourced by ios-ui-tests.sh. Uses its bounded subprocess runner.

# Sets the caller's local clock reading without a subshell. The retry fixture
# overrides this function so it can move time forward without waiting.
ios_ui_readiness_clock() {
    now="${SECONDS}"
}

# Set data_container to the first existing directory simctl reports, or
# leave it empty on exhaustion so the caller collects simulator diagnostics.
ios_ui_resolve_data_container() {
    local device="$1" bundle="$2" launch_deadline="$3"
    local container_attempt remaining candidate now
    data_container=""
    for container_attempt in 1 2 3; do
        ios_ui_readiness_clock
        remaining=$((launch_deadline - now))
        if (( remaining <= 0 )); then
            break
        fi
        if candidate="$(bounded "$((remaining < 20 ? remaining : 20))" xcrun simctl get_app_container "${device}" "${bundle}" data)" &&
            [ -d "${candidate}" ]; then
            data_container="${candidate}"
            return 0
        fi
        echo "container readiness: ${bundle} data directory unavailable on attempt ${container_attempt}"
        if (( container_attempt < 3 )); then
            ios_ui_readiness_clock
            if (( launch_deadline - now > 5 )); then
                sleep 5
            fi
        fi
    done
    return 0
}

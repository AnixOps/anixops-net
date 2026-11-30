#!/usr/bin/env bash
# The completeness marker of a screenshot directory. A directory is a baseline later pull requests compare with
# only when every shot of the run was produced, and a job the platform cancels (or that fails) midway leaves the
# shots it had taken already on disk. So the producer writes the marker as its LAST action, only after every shot
# exists, and the consumer (screenshot-compare.sh) ignores any directory without a valid one.
#
# Usage: screenshot-complete.sh write <directory>   write <directory>/.complete (fails when there is nothing to list
#                                                   or the shooting script left an `.incomplete` flag)
#        screenshot-complete.sh check <directory>   exit 0 when the marker is valid, else print the reason, exit 1
#
# Marker format (`.complete`, UTF-8 text, LF):
#   line 1: `anixops-screenshots-complete 1`
#   line 2: `count=<N>`
#   line 3..: the N names of the `*.png` files, sorted bytewise, one per line
# Valid means: the header matches, N is a positive integer, exactly N names follow, every listed file exists and is
# not empty, and the directory holds no fewer pictures than listed.
set -euo pipefail

header="anixops-screenshots-complete 1"
export LC_ALL=C

list_shots() {
    local dir="$1" file
    for file in "${dir}"/*.png; do
        [ -e "${file}" ] && basename "${file}"
    done | sort
    return 0
}

write_marker() {
    local dir="$1" names count
    rm -f "${dir}/.complete"
    if [ -e "${dir}/.incomplete" ]; then
        echo "${dir} is flagged .incomplete; no completeness marker" >&2
        return 1
    fi
    names="$(list_shots "${dir}")"
    if [ -z "${names}" ]; then
        echo "${dir} holds no pictures; no completeness marker" >&2
        return 1
    fi
    count="$(printf '%s\n' "${names}" | wc -l | tr -d ' ')"
    {
        echo "${header}"
        echo "count=${count}"
        printf '%s\n' "${names}"
    } > "${dir}/.complete.tmp"
    mv "${dir}/.complete.tmp" "${dir}/.complete"
    echo "wrote ${dir}/.complete (${count} pictures)"
}

check_marker() {
    local dir="$1" marker="$1/.complete" count listed name present
    if [ ! -f "${marker}" ]; then
        echo "no .complete marker"
        return 1
    fi
    if [ "$(sed -n 1p "${marker}")" != "${header}" ]; then
        echo "unknown .complete header"
        return 1
    fi
    count="$(sed -n 2p "${marker}")"
    case "${count}" in
        count=[1-9]*) count="${count#count=}" ;;
        *)
            echo "bad count line in .complete"
            return 1
            ;;
    esac
    case "${count}" in
        *[!0-9]*)
            echo "bad count line in .complete"
            return 1
            ;;
    esac
    listed="$(sed -n '3,$p' "${marker}" | sed '/^$/d')"
    if [ -z "${listed}" ] || [ "$(printf '%s\n' "${listed}" | wc -l | tr -d ' ')" != "${count}" ]; then
        echo ".complete says ${count} pictures but lists a different number"
        return 1
    fi
    present=0
    while IFS= read -r name; do
        case "${name}" in
            */* | .*)
                echo ".complete lists a bad name: ${name}"
                return 1
                ;;
        esac
        if [ ! -s "${dir}/${name}" ]; then
            echo "listed picture ${name} is missing or empty"
            return 1
        fi
    done <<< "${listed}"
    present="$(list_shots "${dir}" | wc -l | tr -d ' ')"
    if [ "${present}" -lt "${count}" ]; then
        echo "${present} pictures present, ${count} listed"
        return 1
    fi
    return 0
}

case "${1:-}" in
    write) write_marker "$2" ;;
    check)
        if reason="$(check_marker "$2")"; then
            exit 0
        fi
        echo "${reason}"
        exit 1
        ;;
    *)
        echo "usage: $0 write|check <directory>" >&2
        exit 2
        ;;
esac

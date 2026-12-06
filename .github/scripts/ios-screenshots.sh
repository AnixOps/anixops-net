#!/usr/bin/env bash
# Runs the unsigned simulator build of the iPhone app with demo data in a simulator made for this run and saves
# one picture per tab.
# Usage: ios-screenshots.sh <path to NetworkCoreApp.app> <output directory> [language, default zh-Hans]
# Environment: IOS_SHOT_PART = all (default) | 1 | 2. CI shoots the two halves on two machines at once, because one
# machine needs about 16 minutes for all 18 pictures. Part 1 is the proxy and debug pages, part 2 the 组网 pages and
# the dark pictures. Each part has its own simulator and writes its own `.complete`; ci.yml merges the two halves.
#
# The pictures are compared pixel by pixel (screenshot-compare.sh), so nothing in them may depend on when or
# where they were taken: the status bar is overridden (9:41, full battery), the demo data has a fixed clock, and
# the device type is named here rather than left to whatever the machine has booted.
#
# Every wait is bounded (see "Bounded waits" below): a hang ends the run with an ::error:: that names the picture and
# the command, and a progress line with the time is printed at the start of every picture.
set -euo pipefail

app="$1"
out="$2"
language="${3:-zh-Hans}"
part="${IOS_SHOT_PART:-all}"
case "${part}" in
    all | 1 | 2) ;;
    *)
        echo "IOS_SHOT_PART must be all, 1 or 2, not ${part}" >&2
        exit 2
        ;;
esac
mkdir -p "${out}"
rm -f "${out}/.complete"
terms="$(grep -o '基准版本 [0-9.]*' "$(dirname "$0")/../../TERMS.md" | awk '{print $2}')"
bundle="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "${app}/Info.plist")"

# --- Bounded waits -----------------------------------------------------------------------------------------------
# A hang here once ran a CI job into its 30-minute limit and GitHub kept no log at all. So every simulator command has
# its own time limit, every shot has a budget, and the whole run has a budget below the step's `timeout-minutes` in
# ci.yml. A limit that is hit prints `::error::` with the shot, the command and the seconds waited, dumps what the
# simulator was doing, and stops the run. macOS has no GNU `timeout`; perl is part of the system, and `alarm` + `exec`
# keeps the command's own stdout/stderr and exit code (a command stopped by the alarm exits 142 = 128 + SIGALRM).
# These limits only catch a true hang (one command blocked for 30 minutes). A healthy VM runs at load 500-660 for the
# first minutes and is slow but correct, so each limit is max(3 x the largest duration seen in passing runs, 120 s):
# bootstatus 143 s -> 450, status_bar 69 s -> 210, install 26 s -> 180 (kept), every other simctl command 120.
shot_budget=600 # seconds one picture may take with up to 3 attempts, from its progress line to its terminate (one attempt takes 40-100 s)
run_budget=1140 # seconds the whole script may take (19 min = 1.3 x the slowest passing script, 853 s; the step limit in ci.yml is 27 min = 1620 s: 1140 + one command 120 + diagnostics <= 145 + cleanup 120 = 1525)
run_start="${SECONDS}"
shot_start="${SECONDS}"
where="startup"
scratch="$(mktemp -d)"

log() { echo "[$(date -u +%H:%M:%S)Z +$((SECONDS - run_start))s load $(sysctl -n vm.loadavg 2> /dev/null | tr -d '{}' | awk '{print $1}')] $*"; }

# bounded <seconds> <command...>: the command's status, or 142 when the limit stopped it. Never exits.
bounded() {
    local secs="$1"
    shift
    perl -e 'alarm shift; exec @ARGV or exit 127' "${secs}" "$@"
}

# A time series of the host, for the boot of the simulator. On the 3 vCPU runners the load average climbs from ~50 to
# 400+ while a fresh simulator boots and for minutes after (job 146060637144: `simctl bootstatus -b` took 153 s and the
# first `simctl launch` did not return in 120 s), and the two "busiest:" samples we have do not say which processes
# cause it. Every 10 s one block goes to host-samples.txt in the uploaded output directory: the UTC time, the load
# and the 15 busiest processes with their full comm path (simulator processes are host processes, so the
# CoreSimulator daemons show up too). Diagnostic only: it never fails the run, stops with the script (see `cleanup`)
# and stops by itself after 30 minutes.
host_samples="${out}/host-samples.txt"
sampler_pid=""
start_host_sampler() {
    (
        i=0
        while [ "${i}" -lt 180 ]; do
            {
                echo "=== $(date -u +%H:%M:%S)Z load $(sysctl -n vm.loadavg 2> /dev/null | tr -d '{}')"
                ps -Ao pid,%cpu,%mem,comm -r 2> /dev/null | head -16
            } >> "${host_samples}" 2> /dev/null || true
            i=$((i + 1))
            sleep 10 || true
        done
    ) > /dev/null 2>&1 &
    sampler_pid=$!
}

# Evidence from the first CI run (4 shards, ~2.5 min of simulator boot): the host process with the largest summed CPU in
# every shard was the host `diagnosticd` (top 15 in 11-14 of 12-15 samples, ~35-49% each), ahead of diskimagesiod and
# the simulator's own first-boot work; before the simulator existed it was not in the top list. diagnosticd works hard
# when a client streams or collects logs, and this script runs no `log stream`. So record who its clients are.
# Diagnostic only: everything is bounded and `|| true`, nothing here can fail the run.
diag_file="${out}/diagnosticd.txt"
diag_ps() {
    ps -Ao pid,ppid,etime,%cpu,command 2> /dev/null |
        grep -E 'diagnosticd|logd|log stream|log collect|\blog\b|xcodebuild|simctl|spindump|sysdiagnose|provjobd' |
        grep -v 'grep -E' | cut -c1-300 || true
}
# diagnosticd_report <label> [full]: the ps filter only (before boot), or with "full" the whole picture (end of setup).
diagnosticd_report() {
    local label="$1" full="${2:-}" pid
    {
        echo "=== ${label} $(date -u +%H:%M:%S)Z load $(sysctl -n vm.loadavg 2> /dev/null | tr -d '{}')"
        echo "--- ps (diagnosticd|logd|log|xcodebuild|simctl|spindump|sysdiagnose|provjobd)"
        diag_ps
        if [ "${full}" = "full" ]; then
            echo "--- parent chain of log processes"
            ps -Ao pid,ppid,command 2> /dev/null | awk '
                { pid=$1; ppid=$2; $1=""; $2=""; sub(/^ +/, ""); cmd[pid]=$0; par[pid]=ppid }
                END { for (p in cmd) if (cmd[p] ~ / log / || cmd[p] ~ /^log / || cmd[p] ~ /^\/usr\/bin\/log/) {
                    line=""; q=p; n=0
                    while (q != "" && q in cmd && n < 8) { line=line substr(q " " cmd[q], 1, 200) "  <-  "; q=par[q]; n++ }
                    print line } }' || true
            pid="$(pgrep -x diagnosticd 2> /dev/null | head -1 || true)"
            echo "--- diagnosticd pid: ${pid:-none}"
            if [ -n "${pid}" ]; then
                bounded 20 sample "${pid}" 3 -file "${out}/diagnosticd-sample.txt" 2>&1 | tail -3 || true
            fi
            echo "--- log config --status"
            bounded 10 log config --status 2>&1 || true
            echo "--- sudo -n log config --status"
            bounded 10 sudo -n log config --status 2>&1 || true
            echo "--- simctl spawn log config --status"
            bounded 10 xcrun simctl spawn "${device}" log config --status 2>&1 || true
            if [ -n "${pid}" ]; then
                echo "--- lsof -p ${pid}: open files"
                bounded 15 lsof -p "${pid}" 2> /dev/null | wc -l || true
                echo "--- lsof -p ${pid} -a -U (first 40)"
                bounded 15 lsof -p "${pid}" -a -U 2>&1 | head -40 || true
            fi
        fi
    } >> "${diag_file}" 2>&1 || true
    echo "diagnosticd diagnostics (${label}); full output in diagnosticd.txt:"
    tail -n 40 "${diag_file}" 2> /dev/null | cut -c1-200 || true
}

# host_summary <label>: from host-samples.txt, per process name (basename) the number of samples where it was among
# the 15 busiest and its max %cpu, the 20 with the largest summed %cpu first. Never fails.
host_summary() {
    echo "::group::host samples: top processes over time (${1})"
    if [ -s "${host_samples}" ]; then
        awk '
            /^===/ { blocks++; next }
            $1 == "PID" { next }
            NF >= 4 {
                cpu = $2; name = $4
                for (k = 5; k <= NF; k++) name = name " " $k
                n = split(name, p, "/"); name = p[n]
                sum[name] += cpu
                if (cpu + 0 > max[name] + 0) max[name] = cpu
                if (seen[name] != blocks) { seen[name] = blocks; count[name]++ }
            }
            END {
                printf "samples: %d (every 10 s)\n", blocks
                for (name in sum) printf "%s\t%d\t%.1f\t%.1f\n", name, count[name], max[name], sum[name]
            }' "${host_samples}" 2> /dev/null | {
            IFS= read -r head_line || true
            echo "${head_line}"
            echo "process / samples in top 15 / max %cpu / sum %cpu"
            sort -t "$(printf '\t')" -k4,4 -nr | head -20 | awk -F '\t' '{printf "%-40s %4d %7.1f %9.1f\n", $1, $2, $3, $4}'
        } || true
    else
        echo "(no samples yet)"
    fi
    echo "::endgroup::"
}

# One cheap look at the CPU: the 1-minute load, the summed %CPU of the simulator's own processes (the iOS runtime
# and CoreSimulator, which includes launchd_sim) and the busiest processes by name (basename of the executable). It
# is one `ps` call; the earlier version with several calls took minutes on a loaded VM and added to the load.
# Sets LOAD1 (integer), SIM_CPU (integer, % of one core, ps' decayed average) and BUSIEST (text).
LOAD1=0
SIM_CPU=0
BUSIEST=""
sample_cpu() {
    LOAD1="$(sysctl -n vm.loadavg 2> /dev/null | tr -d '{}' | awk '{printf "%d", $1}')"
    local ps_out
    ps_out="$(bounded 20 ps -axww -o '%cpu=,comm=' -r 2> /dev/null | head -60 || true)"
    SIM_CPU="$(awk '/CoreSimulator|launchd_sim/ {sum += $1} END {printf "%d", sum}' <<< "${ps_out}")"
    BUSIEST="$(awk '{cpu = $1; $1 = ""; sub(/^ +/, ""); n = split($0, p, "/"); printf "%s%s=%s%%", (NR > 1 ? ", " : ""), p[n], cpu} NR >= 6 {exit}' <<< "${ps_out}")"
}

# Memory and CPU of the machine in a few fast non-interactive commands, for the start and for every failure.
machine_snapshot() {
    echo "::group::machine (${1})"
    uptime || true
    bounded 5 sysctl hw.memsize hw.ncpu vm.swapusage 2>&1 || true
    bounded 5 memory_pressure -Q 2>&1 | head -3 || true
    sample_cpu
    echo "load1=${LOAD1} sim_cpu=${SIM_CPU}% busiest: ${BUSIEST}"
    echo "--- the 25 busiest processes (cpu% executable)"
    bounded 20 ps -axww -o '%cpu=,rss=,comm=' -r 2>&1 | awk '{c = $1; r = $2; $1 = ""; $2 = ""; sub(/^ +/, ""); n = split($0, p, "/"); printf "%5s%% %7dKB %s\n", c, r, p[n]} NR >= 25 {exit}' || true
    local booted rc=0
    booted="$(bounded 20 xcrun simctl list devices booted 2>&1)" || rc=$?
    if [ "${rc}" -ne 0 ]; then
        echo "booted simulators: unknown (simctl list status ${rc})"
    else
        echo "booted simulators: $(grep -c '(Booted)' <<< "${booted}" || true)"
    fi
    echo "::endgroup::"
}

# What the simulator and the machine were doing, for the log of a failure. Every part has its own short limit.
diagnostics() {
    echo "::group::diagnostics (${where})"
    echo "--- app process on the simulator"
    bounded 15 xcrun simctl spawn "${device:-booted}" launchctl list 2>&1 | grep -i "UIKitApplication\|anixops" || echo "(none)"
    echo "--- last 80 lines of the simulator log (2 minutes)"
    bounded 30 xcrun simctl spawn "${device:-booted}" log show --last 2m --style compact 2>&1 | tail -80 || true
    machine_snapshot "failure"
    host_summary "failure at ${where}" || true
    echo "--- simulator-side processes"
    ps -axo pid,etime,pcpu,state,command 2>/dev/null | grep -i "simctl\|xctest\|NetworkCore\|CoreSimulator" | grep -v grep | cut -c1-200 | head -20 || true
    # A probe, not a retry of the shot: is the screenshot service stuck for good, or only slow? Its answer is only
    # logged; the run still fails.
    if [ -n "${device:-}" ]; then
        echo "--- probe: one more screenshot, 30s limit"
        local began="${SECONDS}"
        bounded 30 xcrun simctl io "${device}" screenshot --type=png "${scratch}/probe.png" 2>&1 || echo "(probe: status $?)"
        echo "probe took $((SECONDS - began))s"
    fi
    echo "::endgroup::"
}

# die <message>: the error annotation, the diagnostics, the marker that the set is unusable, and the end of the run.
die() {
    echo "::error::${where}: $*"
    diagnostics
    touch "${out}/.incomplete"
    exit 1
}

# tmo <seconds> <what is waited for> <command...>: runs the command with a limit. The limit, the picture's budget
# and the run's budget end the run with `die`. The command's stdout is left in TMO_OUT (not printed); its exit
# status is returned (so `|| true` still works). Call it from the main shell, never inside $(...): `die` must be
# able to end the script. A command that was run with stdout (and stderr) thrown away before the limits existed
# keeps that: TMO_STDOUT=/dev/null and TMO_STDERR=/dev/null in front of the call, so its file descriptors are the
# same as in the unbounded call. A command slower than 10 s says how long it took, to tell slow from stuck.
TMO_OUT=""
tmo() {
    local secs="$1" what="$2" rc=0
    shift 2
    if [ $((SECONDS - run_start)) -gt "${run_budget}" ]; then
        die "the run used its whole budget of ${run_budget}s before: ${what}"
    fi
    if [ $((SECONDS - shot_start)) -gt "${shot_budget}" ]; then
        die "this picture used its whole budget of ${shot_budget}s before: ${what}"
    fi
    local began="${SECONDS}"
    case "${TMO_STDOUT:-capture}:${TMO_STDERR:-keep}" in
        capture:keep) bounded "${secs}" "$@" > "${scratch}/out" || rc=$? ;;
        /dev/null:keep) bounded "${secs}" "$@" > /dev/null || rc=$? ;;
        /dev/null:/dev/null) bounded "${secs}" "$@" > /dev/null 2>&1 || rc=$? ;;
        /dev/stdout:keep) bounded "${secs}" "$@" || rc=$? ;;
        *) die "tmo: unsupported TMO_STDOUT/TMO_STDERR (${TMO_STDOUT:-}/${TMO_STDERR:-}) for ${what}" ;;
    esac
    TMO_OUT=""
    if [ "${TMO_STDOUT:-capture}" = capture ]; then
        TMO_OUT="$(cat "${scratch}/out")"
    fi
    if [ $((SECONDS - began)) -ge 10 ]; then
        log "slow: ${what} took $((SECONDS - began))s of ${secs}s (status ${rc})"
        host_summary "slow: ${what}" || true
    fi
    if [ "${rc}" -eq 142 ]; then
        die "waited ${secs}s for: ${what} ($*) and it did not finish"
    fi
    return "${rc}"
}

# The newest plain iPhone this Xcode knows, by name; a change of model changes every picture's size, which the
# comparison reports as "resized" and asks to be acknowledged once.
type=""
where="setup"
log "setup: looking for the iPhone device type"
machine_snapshot "setup start"
tmo 120 "simctl list devicetypes" xcrun simctl list devicetypes
for name in "iPhone 17" "iPhone 16" "iPhone 15"; do
    if grep -q "^${name} (" <<< "${TMO_OUT}"; then
        type="${name}"
        break
    fi
done
if [ -z "${type}" ]; then
    echo "no known iPhone simulator on this machine" >&2
    touch "${out}/.incomplete"
    exit 1
fi

tmo 120 "simctl create (${type})" xcrun simctl create anixops-screenshots "${type}"
device="${TMO_OUT}"
cleanup() {
    if [ -n "${sampler_pid}" ]; then kill "${sampler_pid}" > /dev/null 2>&1 || true; fi
    bounded 60 xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
    bounded 60 xcrun simctl delete "${device}" > /dev/null 2>&1 || true
}
trap cleanup EXIT
# Anything that goes wrong from here leaves pictures that cannot be compared.
trap 'touch "${out}/.incomplete"' ERR

diagnosticd_report "before simulator boot" || true
start_host_sampler
log "setup: booting ${device} (${type})"
TMO_STDOUT=/dev/stdout tmo 450 "simctl bootstatus -b (boot of the simulator)" xcrun simctl bootstatus "${device}" -b
log "setup: booted; status bar and install"
tmo 210 "simctl status_bar override" xcrun simctl status_bar "${device}" override --time "9:41" --dataNetwork wifi --wifiMode active --wifiBars 3 \
    --cellularMode active --cellularBars 4 --operatorName "" --batteryState charged --batteryLevel 100
tmo 180 "simctl install of the app" xcrun simctl install "${device}" "${app}"
# The app's data folder: where the app writes the layouts (the container is made on install and kept for the run).
tmo 120 "simctl get_app_container" xcrun simctl get_app_container "${device}" "${bundle}" data
data="${TMO_OUT}"
log "setup: done"
host_summary "end of setup" || true
diagnosticd_report "end of setup" full || true

# True while the app's process is running on the simulator.
app_running() {
    tmo 120 "simctl spawn launchctl list (is the app running)" xcrun simctl spawn "${device}" launchctl list || true
    grep -q "UIKitApplication:${bundle}\\[" <<< "${TMO_OUT}"
}

# The simulator's appearance as it reads back now (empty when it cannot be read), in TMO_OUT.
read_appearance() {
    tmo 120 "simctl ui appearance (read)" xcrun simctl ui "${device}" appearance 2> /dev/null || TMO_OUT=""
}

# The first launch after the appearance changed has shown a different picture on some runs (the system material
# under the tab bar was not the one of the new appearance), while every later launch in that appearance was right.
# `simctl ui appearance` reads back the setting, not the state of the system's materials. So after a real change one
# launch is made and thrown away: the app is brought up, the read-back must still say the wanted appearance, it
# stays in the foreground for a fixed time, then it is stopped. Any failure here stops the run.
warm_up_after_change() {
    local wanted="$1" started="${SECONDS}"
    log "appearance changed to ${wanted}: warm-up launch before the first picture"
    TMO_STDOUT=/dev/null tmo 120 "warm-up launch (simctl launch)" xcrun simctl launch "${device}" "${bundle}" -AnixOpsDemo YES -AppleLanguages "(${language})" -terms-accepted-version "${terms}"
    until app_running; do
        if [ $((SECONDS - started)) -gt 120 ]; then
            die "waited 120s for the warm-up launch after the change to ${wanted}: the app never came up"
        fi
        sleep 1
    done
    read_appearance
    if [ "${TMO_OUT}" != "${wanted}" ]; then
        die "the simulator left the ${wanted} appearance during the warm-up launch (reads '${TMO_OUT}')"
    fi
    sleep 3
    read_appearance
    if [ "${TMO_OUT}" != "${wanted}" ]; then
        die "the simulator left the ${wanted} appearance during the warm-up launch (reads '${TMO_OUT}')"
    fi
    TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 120 "warm-up terminate" xcrun simctl terminate "${device}" "${bundle}" || true
    sleep 1
}

# Puts the simulator into the light or dark appearance and waits until it says that it is there: now and then
# the simulator does not take the change, and every picture after it would be of the other appearance. When the
# appearance really changes, the first launch in it is a warm-up (above) and not a picture.
look() {
    local wanted="$1" changed=no
    read_appearance
    if [ "${TMO_OUT}" != "${wanted}" ]; then
        changed=yes
    fi
    local ok=no
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        read_appearance
        if [ "${TMO_OUT}" = "${wanted}" ]; then
            ok=yes
            break
        fi
        tmo 120 "simctl ui appearance ${wanted} (set)" xcrun simctl ui "${device}" appearance "${wanted}" || true
        sleep 1
    done
    if [ "${ok}" != yes ]; then
        die "waited 10 tries for the simulator to change to the ${wanted} appearance (reads '${TMO_OUT}')"
    fi
    if [ "${changed}" = yes ]; then
        warm_up_after_change "${wanted}"
    fi
}

# How long to wait for the app's layout file after a launch: 45 s, plus 1 s per 8 of 1-minute load, at most 120 s.
# A loaded VM (load ~690) took 26 s for a terminate and 113 s for the boot; the wait scales with it but stays bounded.
layout_wait_secs() {
    local load
    load="$(sysctl -n vm.loadavg 2> /dev/null | tr -d '{}' | awk '{printf "%d", $1}')"
    awk -v load="${load:-0}" 'BEGIN {w = 45 + int(load / 8); if (w > 120) w = 120; print w}'
}

# One launch and one settled picture of shoot's page; uses shoot's locals (file, name, form, layout, appearance, mode,
# section, subpage, mesh, variant) by dynamic scope. Returns 1 with `reason` set when the app did not prove it
# rendered the page; every other failure ends the run with `die` (explicitly: `set -e` does not act inside the caller's `if`).
shoot_attempt() {
    rm -f "${layout}" "${file}"
    TMO_STDOUT=/dev/null tmo 120 "simctl launch of the app" xcrun simctl launch "${device}" "${bundle}" -AnixOpsGeometry "${name}" -AnixOpsGeometryForm "${form}" -AnixOpsDemo YES -AnixOpsMode "${mode}" -AnixOpsSection "${section}" \
        -AnixOpsSettingsPage "${subpage}" -AnixOpsMesh "${mesh}" -AnixOpsMeshVariant "${variant}" -AppleLanguages "(${language})" -terms-accepted-version "${terms}" \
        || die "simctl launch of the app failed"
    # The app is up; give the page time to lay out, load its demo data and finish its first transitions. A fixed
    # wait alone sometimes caught the white launch screen or a passing system banner, so the picture is taken again
    # every 4 seconds until three in a row are the same and it is not the blank launch screen (which compresses to
    # under 100 KB; every page with demo data is well above 150 KB). Three alike span 8 seconds, longer than a
    # system banner stays up (about 5 s): a fresh simulator posts "Ready for Apple Intelligence" at some point in
    # the run, and two pictures 2 s apart could both catch it.
    sleep 6
    # The proof first: no picture is taken before the app of this launch has written its layout.
    local waited=0 limit
    limit="$(layout_wait_secs)"
    while [ ! -f "${layout}" ] && [ "${waited}" -lt "${limit}" ]; do
        sleep 3
        waited=$((waited + 3))
    done
    if [ ! -f "${layout}" ]; then
        if app_running; then
            reason="the app wrote no layout within $((waited + 6))s of the launch (process is running but did not show the page)"
        else
            reason="the app wrote no layout within $((waited + 6))s of the launch (process is not running)"
        fi
        return 1
    fi
    local previous="" current="" size=0 tries=0 same=0 form_ready
    while :; do
        form_ready=yes
        # Count a region frame only after the topmost view has exported the sheet's submit control.
        if [ "${form}" = YES ] && ! python3 -c '
import json
import sys

with open(sys.argv[1], encoding="utf-8") as layout:
    nodes = json.load(layout)["nodes"]
sys.exit(not any(node["role"] == "button" and node["name"] == "mesh-region-submit" for node in nodes))
' "${layout}" 2>/dev/null; then
            form_ready=no
            previous=""
        fi
        TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 120 "simctl io screenshot (picture ${tries})" xcrun simctl io "${device}" screenshot --type=png "${file}" \
            || die "simctl io screenshot failed"
        current="$(shasum "${file}" | cut -d' ' -f1)"
        size="$(stat -f%z "${file}")"
        if [ "${form_ready}" = yes ] && [ -f "${layout}" ] && [ "${current}" = "${previous}" ] && [ "${size}" -gt 120000 ]; then
            same=$((same + 1))
        else
            same=0
        fi
        if [ "${same}" -ge 2 ]; then
            echo "shot ${file##*/}: appearance=${appearance} pictures=$((tries + 1)) settled=yes"
            return 0
        fi
        tries=$((tries + 1))
        if [ "${tries}" -ge 15 ]; then
            echo "shot ${file##*/}: appearance=${appearance} pictures=${tries} settled=no"
            # The layout vanished: the app left the foreground or died while the pictures were taken. A failed attempt.
            if [ ! -f "${layout}" ]; then
                reason="the layout file disappeared while the pictures were taken (the app left the foreground or exited)"
                return 1
            fi
            # A picture that never held still is not a picture to compare: fail, on every event.
            if [ "${form_ready}" = no ]; then
                die "region request sheet did not export its submit control after ${tries} pictures"
            fi
            die "did not settle after ${tries} pictures (no three eligible pictures in a row were the same)"
        fi
        if [ "${form_ready}" = yes ]; then
            previous="${current}"
        fi
        sleep 4
    done
}

shots_taken=0
shoot() {
    # A fourth argument opens a settings sub-page (`advanced`, `privacy`) and names the picture after it; a fifth
    # pushes the 组网 page from the overview on one of its views (`members`, `subnets`, `paths`).
    local section="$1" appearance="$2" mode="${3:-proxy}" subpage="${4:-}" mesh="${5:-}" variant="${6:-}"
    local file="${out}/${section}-${appearance}.png"
    if [ "${mode}" != proxy ]; then
        file="${out}/${mode}-${section}-${appearance}.png"
    fi
    if [ -n "${subpage}" ]; then
        file="${out}/${section}-${subpage}-${appearance}.png"
    fi
    if [ -n "${mesh}" ]; then
        file="${out}/mesh-${mesh}-${appearance}.png"
    fi
    # A sixth argument is a demo variant of the 组网 page (`rejected`: the region change request was refused; `unmanaged`: a member's address is not managed).
    if [ -n "${mesh}" ] && [ -n "${variant}" ]; then
        file="${out}/mesh-${mesh}-${variant}-${appearance}.png"
    fi
    shot_start="${SECONDS}"
    shots_taken=$((shots_taken + 1))
    where="${file##*/}"
    log "shot #${shots_taken} ${where}: start (appearance=${appearance}, mode=${mode}, budget ${shot_budget}s)"
    look "${appearance}"
    # The app writes the page's layout under the picture's name (UIGeometryDump.swift), for ui_geometry.py. The
    # region sheet is a form sent with a button: the check measures the sheet alone.
    local name form=NO
    name="$(basename "${file}" .png)"
    if [ "${mesh}" = region ]; then
        form=YES
    fi
    local layout="${data}/Documents/${name}.layout.json"
    # A picture counts only when the app of THIS launch proved it was in the foreground and had rendered the page:
    # the launch removes the layout file first, and the app writes it (UIGeometryDump.swift) from a running scene
    # with a key window, every 2 s. So a layout file that exists belongs to this launch, and none means the app is
    # not showing the page (a run once kept a picture of the home screen, because the stable home screen passed
    # the "three pictures alike" test while the app had not come up). A launch without the proof is a failed
    # attempt: the app is terminated and launched again with the same arguments, 3 attempts in all, and a shot that
    # still fails fails the job. The picture of a failed attempt is never kept.
    local attempt=0 max_attempts=3 attempt_start reason=""
    while :; do
        attempt=$((attempt + 1))
        attempt_start="${SECONDS}"
        if shoot_attempt; then
            log "shot ${where}: attempt ${attempt}/${max_attempts} ok in $((SECONDS - attempt_start))s"
            break
        fi
        rm -f "${file}" "${layout}"
        log "shot ${where}: attempt ${attempt}/${max_attempts} failed after $((SECONDS - attempt_start))s: ${reason}"
        TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 120 "simctl terminate of the app (failed attempt)" xcrun simctl terminate "${device}" "${bundle}" || true
        if [ "${attempt}" -ge "${max_attempts}" ]; then
            die "no usable picture after ${max_attempts} attempts; last: ${reason}"
        fi
        sleep 2
    done
    # The layout the app wrote while the picture settled (it existed before the picture was taken).
    if [ -f "${layout}" ]; then
        cp "${layout}" "${out}/${name}.layout.json"
    else
        die "the app's layout vanished after the picture settled"
    fi
    TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 120 "simctl terminate of the app" xcrun simctl terminate "${device}" "${bundle}" || true
    log "shot ${where}: done in $((SECONDS - shot_start))s"
    sleep 1
}

# Every light picture first, then the dark ones: the appearance changes once, and never back. Within a part the
# same order holds; part 2 holds all the dark pictures, so part 1 never needs the dark appearance.
if [ "${part}" = all ] || [ "${part}" = 1 ]; then
    shoot home light
    shoot proxies light
    shoot rules light
    shoot extensions light
    shoot settings light
    # The sub-pages one level below the settings (docs/ui-ux.md).
    shoot settings light proxy advanced
    shoot settings light proxy privacy
    # Debug mode: requests · rewrite · exit · settings.
    shoot requests light debug
    shoot exit light debug
fi
if [ "${part}" = all ] || [ "${part}" = 2 ]; then
    # 组网, pushed from the overview: members · subnets · paths (docs/mesh-ui.md).
    shoot home light proxy "" members
    shoot home light proxy "" subnets
    shoot home light proxy "" paths
    # The region change request sheet (kernel 0.4), and the members with the refused request on the 地区 row.
    shoot home light proxy "" region
    shoot home light proxy "" members rejected
    shoot home light proxy "" members unmanaged
    shoot home dark
    shoot home dark proxy "" members
    shoot requests dark debug
fi

# The last action, and only when every shot above was taken (the ERR trap and set -e stop the script before here
# otherwise, and a cancelled job never gets here): a directory without the marker is never used as a baseline.
"$(dirname "$0")/screenshot-complete.sh" write "${out}"

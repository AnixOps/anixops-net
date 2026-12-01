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
shot_budget=300 # seconds one picture may take, from its progress line to its terminate
run_budget=1440 # seconds the whole script may take (24 min; the step limit in ci.yml is 27 min, the job limit 30)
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
    ps_out="$(bounded 30 ps -axww -o '%cpu=,comm=' -r 2> /dev/null | head -60 || true)"
    SIM_CPU="$(awk '/CoreSimulator|launchd_sim/ {sum += $1} END {printf "%d", sum}' <<< "${ps_out}")"
    BUSIEST="$(awk '{cpu = $1; $1 = ""; sub(/^ +/, ""); n = split($0, p, "/"); printf "%s%s=%s%%", (NR > 1 ? ", " : ""), p[n], cpu} NR >= 6 {exit}' <<< "${ps_out}")"
}

# The first boot of a fresh device does a lot of work (data migration and the daemons that start after it) on a VM with
# 3 cores, for minutes after `bootstatus` says "booted". Commands issued in that time are slow (status_bar override
# took 60-69 s, a screenshot 12-15 s, in runs that passed; in runs that failed the 60 s limits and the budgets were
# used up before the first picture). So the first command waits for a deterministic condition: the 1-minute load below
# ${quiet_load} and the simulator's own processes below ${quiet_sim_cpu}% of a core, in ${quiet_samples} samples in a row,
# 15 s apart. Thresholds from the runs on c7aaa6c: a run that passed had load 500-660 while the first pictures were
# taken (84 s for the first shot) and load 150-220 from the fifth picture on (20-34 s per shot; the same as the 22-34 s of
# a run before the limits existed). So 250 is a machine that is slow but not saturated. The wait is not part of a
# picture's budget; it is limited by ${quiet_max}s and, as part of the run, by the run budget.
quiet_load=250
quiet_sim_cpu=60
quiet_samples=3
quiet_max=420
wait_until_quiet() {
    local began="${SECONDS}" calm=0
    where="wait for the simulator to settle"
    while :; do
        sample_cpu
        if [ "${LOAD1}" -lt "${quiet_load}" ] && [ "${SIM_CPU}" -lt "${quiet_sim_cpu}" ]; then
            calm=$((calm + 1))
        else
            calm=0
        fi
        log "settling: load1=${LOAD1} (< ${quiet_load}) sim_cpu=${SIM_CPU}% (< ${quiet_sim_cpu}%) calm=${calm}/${quiet_samples}; busiest: ${BUSIEST}"
        if [ "${calm}" -ge "${quiet_samples}" ]; then
            log "settled after $((SECONDS - began))s"
            return 0
        fi
        if [ $((SECONDS - began)) -ge "${quiet_max}" ]; then
            die "waited ${quiet_max}s after the boot for the simulator to settle (load1 < ${quiet_load} and sim_cpu < ${quiet_sim_cpu}% in ${quiet_samples} samples in a row); now load1=${LOAD1}, sim_cpu=${SIM_CPU}%; busiest: ${BUSIEST}"
        fi
        sleep 15
    done
}

# Memory and CPU of the machine in a few fast non-interactive commands, for the start and for every failure.
machine_snapshot() {
    echo "::group::machine (${1})"
    uptime || true
    bounded 10 sysctl hw.memsize hw.ncpu vm.swapusage 2>&1 || true
    bounded 10 memory_pressure -Q 2>&1 | head -3 || true
    sample_cpu
    echo "load1=${LOAD1} sim_cpu=${SIM_CPU}% busiest: ${BUSIEST}"
    echo "--- the 25 busiest processes (cpu% executable)"
    bounded 30 ps -axww -o '%cpu=,rss=,comm=' -r 2>&1 | awk '{c = $1; r = $2; $1 = ""; $2 = ""; sub(/^ +/, ""); n = split($0, p, "/"); printf "%5s%% %7dKB %s\n", c, r, p[n]} NR >= 25 {exit}' || true
    local booted rc=0
    booted="$(bounded 30 xcrun simctl list devices booted 2>&1)" || rc=$?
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
    echo "--- booted simulators"
    bounded 20 xcrun simctl list devices booted 2>&1 || echo "(simctl list: status $?)"
    echo "--- app process on the simulator"
    bounded 20 xcrun simctl spawn "${device:-booted}" launchctl list 2>&1 | grep -i "UIKitApplication\|anixops" || echo "(none)"
    echo "--- last 80 lines of the simulator log (2 minutes)"
    bounded 60 xcrun simctl spawn "${device:-booted}" log show --last 2m --style compact 2>&1 | tail -80 || true
    machine_snapshot "failure"
    echo "--- simulator-side processes"
    ps -axo pid,etime,pcpu,state,command 2>/dev/null | grep -i "simctl\|xctest\|NetworkCore\|CoreSimulator" | grep -v grep | cut -c1-200 | head -20 || true
    # A probe, not a retry of the shot: is the screenshot service stuck for good, or only slow? Its answer is only
    # logged; the run still fails.
    if [ -n "${device:-}" ]; then
        echo "--- probe: one more screenshot, 45s limit"
        local began="${SECONDS}"
        bounded 45 xcrun simctl io "${device}" screenshot --type=png "${scratch}/probe.png" 2>&1 || echo "(probe: status $?)"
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
tmo 60 "simctl list devicetypes" xcrun simctl list devicetypes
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
    bounded 60 xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
    bounded 60 xcrun simctl delete "${device}" > /dev/null 2>&1 || true
}
trap cleanup EXIT
# Anything that goes wrong from here leaves pictures that cannot be compared.
trap 'touch "${out}/.incomplete"' ERR

log "setup: booting ${device} (${type})"
TMO_STDOUT=/dev/stdout tmo 300 "simctl bootstatus -b (boot of the simulator)" xcrun simctl bootstatus "${device}" -b
log "setup: booted; status bar and install"
wait_until_quiet
where="setup"
tmo 60 "simctl status_bar override" xcrun simctl status_bar "${device}" override --time "9:41" --dataNetwork wifi --wifiMode active --wifiBars 3 \
    --cellularMode active --cellularBars 4 --operatorName "" --batteryState charged --batteryLevel 100
tmo 180 "simctl install of the app" xcrun simctl install "${device}" "${app}"
# The app's data folder: where the app writes the layouts (the container is made on install and kept for the run).
tmo 60 "simctl get_app_container" xcrun simctl get_app_container "${device}" "${bundle}" data
data="${TMO_OUT}"
log "setup: done"

# True while the app's process is running on the simulator.
app_running() {
    tmo 30 "simctl spawn launchctl list (is the app running)" xcrun simctl spawn "${device}" launchctl list || true
    grep -q "UIKitApplication:${bundle}\\[" <<< "${TMO_OUT}"
}

# The simulator's appearance as it reads back now (empty when it cannot be read), in TMO_OUT.
read_appearance() {
    tmo 30 "simctl ui appearance (read)" xcrun simctl ui "${device}" appearance 2> /dev/null || TMO_OUT=""
}

# The first launch after the appearance changed has shown a different picture on some runs (the system material
# under the tab bar was not the one of the new appearance), while every later launch in that appearance was right.
# `simctl ui appearance` reads back the setting, not the state of the system's materials. So after a real change one
# launch is made and thrown away: the app is brought up, the read-back must still say the wanted appearance, it
# stays in the foreground for a fixed time, then it is stopped. Any failure here stops the run.
warm_up_after_change() {
    local wanted="$1" started="${SECONDS}"
    log "appearance changed to ${wanted}: warm-up launch before the first picture"
    TMO_STDOUT=/dev/null tmo 90 "warm-up launch (simctl launch)" xcrun simctl launch "${device}" "${bundle}" -AnixOpsDemo YES -AppleLanguages "(${language})" -terms-accepted-version "${terms}"
    until app_running; do
        if [ $((SECONDS - started)) -gt 60 ]; then
            die "waited 60s for the warm-up launch after the change to ${wanted}: the app never came up"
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
    TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 60 "warm-up terminate" xcrun simctl terminate "${device}" "${bundle}" || true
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
        tmo 30 "simctl ui appearance ${wanted} (set)" xcrun simctl ui "${device}" appearance "${wanted}" || true
        sleep 1
    done
    if [ "${ok}" != yes ]; then
        die "waited 10 tries for the simulator to change to the ${wanted} appearance (reads '${TMO_OUT}')"
    fi
    if [ "${changed}" = yes ]; then
        warm_up_after_change "${wanted}"
    fi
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
    rm -f "${data:-/nonexistent}/Documents/${name}.layout.json"
    TMO_STDOUT=/dev/null tmo 90 "simctl launch of the app" xcrun simctl launch "${device}" "${bundle}" -AnixOpsGeometry "${name}" -AnixOpsGeometryForm "${form}" -AnixOpsDemo YES -AnixOpsMode "${mode}" -AnixOpsSection "${section}" \
        -AnixOpsSettingsPage "${subpage}" -AnixOpsMesh "${mesh}" -AnixOpsMeshVariant "${variant}" -AppleLanguages "(${language})" -terms-accepted-version "${terms}"
    # The app is up; give the page time to lay out, load its demo data and finish its first transitions. A fixed
    # wait alone sometimes caught the white launch screen or a passing system banner, so the picture is taken again
    # every 4 seconds until three in a row are the same and it is not the blank launch screen (which compresses to
    # under 100 KB; every page with demo data is well above 150 KB). Three alike span 8 seconds, longer than a
    # system banner stays up (about 5 s): a fresh simulator posts "Ready for Apple Intelligence" at some point in
    # the run, and two pictures 2 s apart could both catch it.
    sleep 6
    local previous="" current="" size=0 tries=0 same=0
    while :; do
        TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 60 "simctl io screenshot (picture ${tries})" xcrun simctl io "${device}" screenshot --type=png "${file}"
        current="$(shasum "${file}" | cut -d' ' -f1)"
        size="$(stat -f%z "${file}")"
        if [ "${current}" = "${previous}" ] && [ "${size}" -gt 120000 ]; then
            same=$((same + 1))
        else
            same=0
        fi
        if [ "${same}" -ge 2 ]; then
            echo "shot ${file##*/}: appearance=${appearance} pictures=$((tries + 1)) settled=yes"
            break
        fi
        tries=$((tries + 1))
        if [ "${tries}" -ge 15 ]; then
            echo "shot ${file##*/}: appearance=${appearance} pictures=${tries} settled=no"
            # A picture that never held still is not a picture to compare: fail, on every event.
            die "did not settle after ${tries} pictures (no two in a row were the same)"
        fi
        previous="${current}"
        sleep 4
    done
    # The layout the app wrote while the picture settled; a picture without one fails the geometry check.
    local layout="${data}/Documents/${name}.layout.json"
    if [ -f "${layout}" ]; then
        cp "${layout}" "${out}/${name}.layout.json"
    else
        echo "::warning::${name}: the app wrote no layout"
    fi
    TMO_STDOUT=/dev/null TMO_STDERR=/dev/null tmo 60 "simctl terminate of the app" xcrun simctl terminate "${device}" "${bundle}" || true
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

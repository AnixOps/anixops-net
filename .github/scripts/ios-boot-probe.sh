#!/usr/bin/env bash
# Diagnostic probe, not a gate (workflow ios-boot-probe.yml). Boots a fresh simulator exactly as ios-ui-tests.sh does
# (same device type, same accessibility preferences written before boot), samples the host from BEFORE the boot, and
# measures how long the first `simctl launch` of the app takes after bootstatus finishes. Variant `quiet` first removes
# the simulator's non-essential launchd jobs (PosterBoard, wallpaper, widgets, diagnostics) right after bootstatus;
# `control` does not. Nothing here is tuned to pass: every timeout is generous so the time itself is the result.
# Usage: ios-boot-probe.sh <control|quiet> <path to NetworkCoreApp.app> <output directory>
set -euo pipefail

variant="$1"
app="$2"
out="$3"
case "${variant}" in control | quiet) ;; *) echo "::error::variant must be control or quiet"; exit 2 ;; esac
mkdir -p "${out}"
events="${out}/events.txt"
probe_start="$(date +%s)"
event() { echo "$(( $(date +%s) - probe_start )) $*" | tee -a "${events}"; }

root="$(cd "$(dirname "$0")/../.." && pwd)"
terms="$(grep -o '基准版本 [0-9.]*' "${root}/TERMS.md" | awk '{print $2}')"

type=""
for name in "iPhone 17" "iPhone 16" "iPhone 15"; do
    if xcrun simctl list devicetypes | grep -q "^${name} ("; then
        type="${name}"
        break
    fi
done
if [ -z "${type}" ]; then
    echo "::error::no known iPhone simulator on this machine"
    exit 1
fi

bounded() {
    python3 -I -c '
import os
import signal
import subprocess
import sys

with subprocess.Popen(sys.argv[2:], start_new_session=True) as process:
    try:
        status = process.wait(timeout=int(sys.argv[1]))
    except subprocess.TimeoutExpired as error:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        print(error, file=sys.stderr)
        sys.exit(124)
sys.exit(status if status >= 0 else 128 - status)
' "$@"
}

device=""
pids=()
cleanup() {
    for pid in ${pids[@]+"${pids[@]}"}; do kill "${pid}" > /dev/null 2>&1 || true; done
    if [ -n "${device}" ]; then
        bounded 30 xcrun simctl shutdown "${device}" > /dev/null 2>&1 || true
        bounded 30 xcrun simctl delete "${device}" > /dev/null 2>&1 || true
    fi
}
trap cleanup EXIT

# Host sampler, started before the simulator exists (the #488 approach): every 5 s the load average and the busiest
# processes. loadavg.csv is `epoch offset load1 load5 load15`.
(
    : > "${out}/loadavg.csv"
    while true; do
        now="$(date +%s)"
        load="$(sysctl -n vm.loadavg | tr -d '{}')"
        echo "${now} $((now - probe_start)) ${load}" >> "${out}/loadavg.csv"
        {
            echo "=== $(date -u +%H:%M:%S) offset=$((now - probe_start)) loadavg=${load}"
            ps -Ao pid,%cpu,%mem,comm -r | head -16
        } >> "${out}/host-samples.txt" 2>&1 || true
        sleep 5
    done
) &
pids+=("$!")

device="$(xcrun simctl create anixops-boot-probe "${type}")"
event "created ${device} (${type}), variant=${variant}"

# Identical to ios-ui-tests.sh: the accessibility preferences are written before the first boot.
python3 -I - "${device}" <<'PY'
import json, os, plistlib, subprocess, sys
device = sys.argv[1]
listing = json.loads(subprocess.run(["xcrun", "simctl", "list", "devices", "-j"], check=True, capture_output=True,
                                    timeout=120).stdout)
data = next((d.get("dataPath") for ds in listing["devices"].values() for d in ds if d["udid"] == device), None)
if not data:
    print("no dataPath for the simulator")
    sys.exit(1)
path = os.path.join(data, "Library", "Preferences", "com.apple.Accessibility.plist")
os.makedirs(os.path.dirname(path), exist_ok=True)
prefs = {}
if os.path.exists(path):
    with open(path, "rb") as f:
        prefs = plistlib.load(f)
for key in ("ApplicationAccessibilityEnabled", "AccessibilityEnabled"):
    prefs[key] = True
with open(path, "wb") as f:
    plistlib.dump(prefs, f, fmt=plistlib.FMT_BINARY)
print(f"simulator accessibility: wrote {path}")
PY

event "boot start"
boot_began="${SECONDS}"
xcrun simctl bootstatus "${device}" -b > "${out}/bootstatus.txt" 2>&1
boot_seconds=$((SECONDS - boot_began))
event "bootstatus finished after ${boot_seconds} s"
after_boot="${SECONDS}"

if [ "${variant}" = quiet ]; then
    bounded 120 xcrun simctl spawn "${device}" launchctl list > "${out}/launchctl-list-before.txt" 2>&1 || true
    event "saved launchctl list ($(wc -l < "${out}/launchctl-list-before.txt") lines)"
    # Non-essential jobs only. The simulator's core (SpringBoard, runningboardd, backboardd, logd, installd, cfprefsd,
    # testmanagerd, launchd_sim) and the app's own jobs are never touched.
    keep='springboard|runningboardd|backboardd|logd|installd|cfprefsd|testmanagerd|launchd_sim|UIKitApplication|com\.example|mobile_installation|lsd|containermanagerd|mobilecontainermanagerd|xpcproxy|notifyd|configd|distnoted'
    drop='posterboard|poster|wallpaper|chronod|widget|avocado|diagnosticd|analyticsd|reportcrash|spindump|siri|duet|suggestions|proactive'
    awk -F'\t' 'NF >= 3 {print $3}' "${out}/launchctl-list-before.txt" | grep -iE "${drop}" | grep -ivE "${keep}" | sort -u > "${out}/disable-targets.txt" || true
    event "disable targets: $(wc -l < "${out}/disable-targets.txt")"
    while IFS= read -r label; do
        [ -n "${label}" ] || continue
        for cmd in "disable system/${label}" "remove ${label}"; do
            # shellcheck disable=SC2086
            res="$(bounded 60 xcrun simctl spawn "${device}" launchctl ${cmd} 2>&1)" && rc=0 || rc=$?
            echo "launchctl ${cmd} -> rc=${rc} ${res}" >> "${out}/disable-log.txt"
        done
    done < "${out}/disable-targets.txt"
    event "disable commands done"
    bounded 120 xcrun simctl spawn "${device}" launchctl list > "${out}/launchctl-list-after.txt" 2>&1 || true
else
    bounded 120 xcrun simctl spawn "${device}" launchctl list > "${out}/launchctl-list-before.txt" 2>&1 || true
    event "saved launchctl list ($(wc -l < "${out}/launchctl-list-before.txt") lines)"
fi

# In-simulator and sim-related host process sampler, every 10 s, after the setup above.
(
    while true; do
        {
            echo "=== $(date -u +%H:%M:%S) offset=$(( $(date +%s) - probe_start ))"
            echo "--- host processes of this simulator"
            ps -Ao pid,%cpu,%mem,comm -r | grep -E "CoreSimulator/Devices/${device}|Runtimes/.*simruntime" | head -20
            echo "--- host diagnosticd / diskimagesiod"
            ps -Ao pid,%cpu,%mem,comm -r | grep -E "diagnosticd|diskimagesiod" | grep -v grep | head -5
            echo "--- simctl spawn ps"
            bounded 20 xcrun simctl spawn "${device}" ps -Ao pid,%cpu,comm -r 2>&1 | head -16
        } >> "${out}/sim-samples.txt" 2>&1 || true
        sleep 10
    done
) &
pids+=("$!")

xcrun simctl install "${device}" "${app}"
bundle="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "${app}/Info.plist")"
event "installed ${bundle}"

launch_began="${SECONDS}"
if launch_out="$(bounded 600 xcrun simctl launch --terminate-running-process "${device}" "${bundle}" \
    -AnixOpsDemo YES -AnixOpsMode proxy -AnixOpsSection home -AppleLanguages '(zh-Hans)' \
    -terms-accepted-version "${terms}" -AnixOpsGeometry "boot-probe-${device}" 2>&1)"; then
    launch_result=ok
else
    launch_result="failed"
fi
launch_seconds=$((SECONDS - launch_began))
since_boot=$((SECONDS - after_boot))
event "launch ${launch_result} after ${launch_seconds} s (${since_boot} s after bootstatus): ${launch_out}"

# Keep sampling a little after the launch to see how long the load lasts.
sleep 60
event "done"

peak="$(awk 'NR == 1 || $3 > m {m = $3; o = $2} END {print m, o}' "${out}/loadavg.csv")"
last_load="$(awk 'END {print $3}' "${out}/loadavg.csv")"
{
    echo "variant=${variant}"
    echo "boot_seconds=${boot_seconds}"
    echo "launch_result=${launch_result}"
    echo "launch_seconds=${launch_seconds}"
    echo "launch_seconds_after_bootstatus=${since_boot}"
    echo "peak_load1_and_offset=${peak}"
    echo "last_load1=${last_load}"
} | tee "${out}/result.txt"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
        echo "### iOS boot probe: ${variant} (run ${PROBE_RUN:-?})"
        echo
        echo "| bootstatus s | launch | launch s | s after bootstatus | peak load1 (offset s) |"
        echo "|---|---|---|---|---|"
        echo "| ${boot_seconds} | ${launch_result} | ${launch_seconds} | ${since_boot} | ${peak} |"
    } >> "${GITHUB_STEP_SUMMARY}"
fi

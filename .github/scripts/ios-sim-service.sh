#!/usr/bin/env bash
# Sourced by ios-screenshots.sh and ios-ui-tests.sh. Uses their `bounded` (status 142 from the perl alarm, 124 from the
# python runner when the limit stopped the command) and optionally their `log`.
#
# The first `simctl` call on a freshly booted hosted VM starts CoreSimulatorService, which is slow under boot load
# (load 60-116, VM up 2 min): `simctl list devicetypes` took 10-62 s in passing jobs (147892573123 62 s, 147980249433
# 54 s, 147893869435 50 s, 147895898213 45 s) and twice never returned in 120 s (job 147981216178: the load fell
# from 93 to 19 during the wait and the call still did not return: stuck, not slow). The limit stays 120 s, about 2 x
# the slowest passing call; it is not raised. A call that hits it is treated as a stuck daemon.
#
# This restarts a stuck system daemon during setup, once. It is not a test retry: no test, assertion or picture is
# retried, and a second timeout fails the run.
ios_sim_service_limit=120

# ios_sim_service_devicetypes <output file>: writes `simctl list devicetypes` to the file. Returns 0 on success and 1 when
# the service did not answer twice (the message is in IOS_SIM_SERVICE_ERROR); another failure of the command returns 1 too.
IOS_SIM_SERVICE_ERROR=""
ios_sim_service_devicetypes() {
    local file="$1" rc=0 began="${SECONDS}" first
    bounded "${ios_sim_service_limit}" xcrun simctl list devicetypes > "${file}" || rc=$?
    if [ "${rc}" -eq 0 ]; then
        return 0
    fi
    first=$((SECONDS - began))
    if [ "${rc}" -ne 142 ] && [ "${rc}" -ne 124 ]; then
        IOS_SIM_SERVICE_ERROR="simctl list devicetypes failed with status ${rc} after ${first}s"
        return 1
    fi
    echo "::warning::CoreSimulatorService did not answer 'simctl list devicetypes' in ${first}s; restarting it once (setup recovery, no test is retried)"
    echo "::group::CoreSimulatorService diagnostics"
    local uid
    uid="$(id -u)"
    bounded 30 pgrep -lf CoreSimulator 2>&1 || echo "(no CoreSimulator process)"
    bounded 30 launchctl print "gui/${uid}/com.apple.CoreSimulator.CoreSimulatorService" 2>&1 | head -40 || true
    bounded 30 log show --last 4m --style compact --predicate 'process CONTAINS "CoreSimulator" OR subsystem CONTAINS "CoreSimulator"' 2>&1 | tail -60 || true
    echo "::endgroup::"
    if bounded 30 launchctl kickstart -k "gui/${uid}/com.apple.CoreSimulator.CoreSimulatorService"; then
        echo "CoreSimulatorService: launchctl kickstart -k done"
    else
        echo "CoreSimulatorService: kickstart failed; killing the process"
        pkill -9 -f com.apple.CoreSimulator.CoreSimulatorService || true
    fi
    rc=0
    began="${SECONDS}"
    bounded "${ios_sim_service_limit}" xcrun simctl list devicetypes > "${file}" || rc=$?
    if [ "${rc}" -eq 0 ]; then
        echo "CoreSimulatorService: answered after the restart in $((SECONDS - began))s"
        return 0
    fi
    IOS_SIM_SERVICE_ERROR="CoreSimulatorService did not answer 'simctl list devicetypes': attempt 1 stopped after ${first}s, then restarted it, attempt 2 ended with status ${rc} after $((SECONDS - began))s (limit ${ios_sim_service_limit}s each)"
    return 1
}

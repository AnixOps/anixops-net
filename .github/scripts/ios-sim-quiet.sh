#!/usr/bin/env bash
# Sourced by ios-screenshots.sh and ios-ui-tests.sh. Uses their bounded subprocess runner.
#
# A freshly created simulator spends its first minutes on background work nobody here needs: widget timelines
# (chronod and one *WidgetExtension process per widget), wallpaper posters (PosterBoard and its poster extensions),
# Spotlight and Siri indexing, Health/Fitness/Screen Time agents, analytics. `simctl bootstatus` returns while that work is
# still running, and on the 3-vCPU macos runners it keeps the host at a load average of 300-700 until about 60-90 s
# after bootstatus. A `simctl launch` that arrives in that window waits behind it: first launches took up to 121 s
# (run 47732780870 and 47720440540 died at the 120 s limit).
# Measured on 371 first launches: setup done < 60 s after bootstatus -> median 15-30 s, 12 of 94 took 60 s or more;
# 60 s or more after bootstatus -> median 5 s, 1 of 277 took 60 s or more.
#
# The work is not started instead of being stopped: right after `simctl boot` returns, the simulator's launchd is asked to
# remove these jobs before bootstatus completes. A removed job is not started on demand either. The simulator's core
# (SpringBoard, FrontBoard, backboardd, runningboardd, logd, installd, lsd, cfprefsd, testmanagerd, accessibility,
# mobile installation) and everything the app and the tests use are not in the list.
ios_sim_quiet_labels="com.apple.chronod com.apple.PosterBoard com.apple.contacts.postersyncd com.apple.ScreenTimeAgent
com.apple.ScreenTimeSettingsAgent com.apple.FamilyControlsAgent com.apple.ManagedSettingsAgent com.apple.UsageTrackingAgent
com.apple.fitnessintelligenced com.apple.fitnesscoachingd com.apple.fitcore com.apple.fitcore.session
com.apple.activityawardsd com.apple.activitysharingd com.apple.healthappd com.apple.healthcontentd com.apple.healtheventsd
com.apple.healthrecordsd com.apple.icloudmailagent com.apple.email.maild
com.apple.suggestd com.apple.corespotlightservice com.apple.spotlightknowledged com.apple.spotlightknowledged.updater
com.apple.searchd com.apple.searchtoold com.apple.siri.acousticsignature com.apple.siri.context.service
com.apple.siriactionsd com.apple.siriinferenced com.apple.siriknowledged com.apple.sirittsd com.apple.assistantd
com.apple.assistant_cdmd com.apple.assistant_service com.apple.geoanalyticsd com.apple.GeoServices.MapsOfflineServices
com.apple.Maps.geocorrectiond com.apple.Maps.mapspushd com.apple.Maps.mapssyncd com.apple.maps.destinationd
com.apple.proactiveeventtrackerd com.apple.knowledgeconstructiond com.apple.intelligencecontextd
com.apple.intelligenceflowd com.apple.intelligenceplatformd com.apple.intelligencetasksd com.apple.mediaanalysisd
com.apple.mediaanalysisd.service com.apple.photoanalysisd com.apple.cloudphotod com.apple.biomesyncd com.apple.triald
com.apple.ap.adprivacyd com.apple.ap.promotedcontentd com.apple.callintelligenced com.apple.amsengagementd
com.apple.weatherd com.apple.newsd com.apple.tipsd com.apple.shazamd com.apple.homed com.apple.homeeventsd
com.apple.photosface com.apple.photos.ImageConversionService com.apple.photos.VideoConversionService
com.apple.generativeexperiencesd com.apple.modelmanagerd com.apple.mlhostd com.apple.mlruntimed com.apple.speechmodeltrainingd"

# ios_sim_boot_quiet <device> <log file>: boots the simulator without waiting, removes the jobs above as soon as its launchd
# answers (8 at a time), then waits for the boot like `simctl bootstatus -b` did. Whatever cannot be removed is only logged:
# the boot itself still has to finish, and the removal is an optimisation of the load, not a gate.
ios_sim_boot_quiet() {
    local device="$1" log="$2" began="${SECONDS}" jobs_file status=0
    jobs_file="$(mktemp)"
    printf '%s\n' ${ios_sim_quiet_labels} | awk '!seen[$0]++' > "${jobs_file}"
    bounded 120 xcrun simctl boot "${device}"
    # The first answer comes about 50 s into the boot, and until then `simctl spawn` fails; wait for it, at most 120 s
    # in all (each try is bounded too, so the wait cannot outgrow that).
    until bounded 20 xcrun simctl spawn "${device}" launchctl list > "${log}.list" 2>&1 && [ "$(wc -l < "${log}.list")" -gt 50 ]; do
        if [ $((SECONDS - began)) -ge 120 ]; then
            echo "quiet boot: the simulator's launchd did not answer within $((SECONDS - began)) s; its jobs are left alone"
            rm -f "${jobs_file}"
            return 0
        fi
        sleep 1
    done
    export device log
    # All removals together are bounded: 71 spawns under load took about 106 s in the probe runs.
    # shellcheck disable=SC2016
    bounded 240 xargs -P 8 -n 1 sh -c 'r="$(xcrun simctl spawn "${device}" launchctl remove "$1" 2>&1)" && echo "removed $1" >> "${log}" || echo "not removed $1: ${r}" >> "${log}"' _ < "${jobs_file}" || status=$?
    rm -f "${jobs_file}"
    echo "quiet boot: $(grep -c '^removed' "${log}" || true) of $(printf '%s\n' ${ios_sim_quiet_labels} | sort -u | wc -l | tr -d ' ') background jobs removed from the simulator after $((SECONDS - began)) s (removal status ${status})"
}

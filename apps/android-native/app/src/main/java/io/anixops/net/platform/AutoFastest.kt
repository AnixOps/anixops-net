package io.anixops.net.platform

import kotlinx.coroutines.delay

/**
 * Picking the fastest node by itself (S6): while the VPN is connected and the setting is on, every
 * [AUTO_FASTEST_INTERVAL_MILLIS] the nodes are tested and the fastest is used, as the 代理 page's button does.
 */
object AutoFastest {
    /** The app's preference that turns it on; off by default. */
    const val KEY = "auto-fastest"
}

/** Half an hour between picks. */
const val AUTO_FASTEST_INTERVAL_MILLIS = 30 * 60 * 1000L

/** How often the loop looks at the setting and the clock: a change of the switch is then noticed within a minute. */
const val AUTO_FASTEST_CHECK_MILLIS = 60 * 1000L

/** What the loop does at one look: [run] a pick now, and the moment [anchor] the next interval counts from. */
data class AutoFastestStep(val run: Boolean, val anchor: Long)

/**
 * One look at the clock. A pick runs when the setting is on and a whole interval has passed since [anchor] (the
 * connection, or the last pick). While the setting is off the anchor follows the clock, so turning it on starts a full
 * interval rather than picking at once.
 */
fun autoFastestStep(
    enabled: Boolean,
    anchor: Long,
    now: Long,
    interval: Long = AUTO_FASTEST_INTERVAL_MILLIS,
): AutoFastestStep = when {
    !enabled -> AutoFastestStep(run = false, anchor = now)
    now - anchor >= interval -> AutoFastestStep(run = true, anchor = now)
    else -> AutoFastestStep(run = false, anchor = anchor)
}

/**
 * The loop of one connection: looks every [check] milliseconds at [enabled] and [now], and calls [pick] when
 * [autoFastestStep] says so. It runs until cancelled (the connection closes); a failing pick is ignored and tried again
 * next interval, and never ends the loop.
 */
class AutoFastestLoop(
    private val enabled: () -> Boolean,
    private val now: () -> Long,
    private val pick: suspend () -> Unit,
    private val check: Long = AUTO_FASTEST_CHECK_MILLIS,
    /** Time between runs; the same loop serves the hourly update of the subscriptions (S5). */
    private val interval: Long = AUTO_FASTEST_INTERVAL_MILLIS,
) {
    suspend fun run() {
        var anchor = now()
        while (true) {
            delay(check)
            val step = autoFastestStep(enabled(), anchor, now(), interval)
            anchor = step.anchor
            if (step.run) {
                try {
                    pick()
                } catch (error: kotlinx.coroutines.CancellationException) {
                    throw error
                } catch (error: Exception) {
                    // Tried again next interval.
                }
            }
        }
    }
}

/**
 * Updating the subscriptions by itself (S5): while the VPN is connected and the setting is on, every
 * [AUTO_UPDATE_SUBSCRIPTIONS_INTERVAL_MILLIS] each subscription that can be downloaded again is downloaded again. It runs
 * in [AutoFastestLoop], with its own interval.
 */
object AutoUpdateSubscriptions {
    /** The app's preference that turns it on; off by default. */
    const val KEY = "auto-update-subscriptions"
}

/** An hour between updates. */
const val AUTO_UPDATE_SUBSCRIPTIONS_INTERVAL_MILLIS = 60 * 60 * 1000L

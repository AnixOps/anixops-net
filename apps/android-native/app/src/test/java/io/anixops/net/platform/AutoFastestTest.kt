package io.anixops.net.platform

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Picking the fastest node every 30 minutes while connected (S6). */
@OptIn(ExperimentalCoroutinesApi::class)
class AutoFastestTest {
    private val minute = 60_000L

    @Test
    fun aPickRunsOnlyOnceAWholeIntervalHasPassed() {
        assertFalse(autoFastestStep(enabled = true, anchor = 0, now = AUTO_FASTEST_INTERVAL_MILLIS - 1).run)
        val due = autoFastestStep(enabled = true, anchor = 0, now = AUTO_FASTEST_INTERVAL_MILLIS)
        assertTrue(due.run)
        // The next interval counts from the pick.
        assertEquals(AUTO_FASTEST_INTERVAL_MILLIS, due.anchor)
        assertEquals(0L, autoFastestStep(true, 0, 5 * minute).anchor)
    }

    @Test
    fun whileItIsOffTheAnchorFollowsTheClockSoTurningItOnWaitsAFullInterval() {
        val off = autoFastestStep(enabled = false, anchor = 0, now = 100 * minute)
        assertFalse(off.run)
        assertEquals(100 * minute, off.anchor)
        assertFalse(autoFastestStep(true, off.anchor, 100 * minute + 29 * minute).run)
    }

    @Test
    fun theIntervalIsHalfAnHour() {
        assertEquals(30 * minute, AUTO_FASTEST_INTERVAL_MILLIS)
    }

    @Test
    fun theLoopPicksEveryHalfHourAndNotBefore() = runTest {
        var picks = 0
        val loop = AutoFastestLoop(enabled = { true }, now = { currentTime }, pick = { picks += 1 })
        val job = launch { loop.run() }
        advanceTimeBy(29 * minute)
        assertEquals(0, picks)
        advanceTimeBy(2 * minute)
        assertEquals(1, picks)
        advanceTimeBy(30 * minute)
        assertEquals(2, picks)
        job.cancel()
    }

    @Test
    fun turningItOnLateStartsAFullInterval() = runTest {
        var on = false
        var picks = 0
        val loop = AutoFastestLoop(enabled = { on }, now = { currentTime }, pick = { picks += 1 })
        val job = launch { loop.run() }
        advanceTimeBy(50 * minute)
        assertEquals(0, picks)
        on = true
        advanceTimeBy(20 * minute)
        assertEquals(0, picks)
        advanceTimeBy(12 * minute)
        assertEquals(1, picks)
        job.cancel()
    }

    @Test
    fun aFailedPickDoesNotEndTheLoop() = runTest {
        var tries = 0
        val loop = AutoFastestLoop(enabled = { true }, now = { currentTime }, pick = {
            tries += 1
            if (tries == 1) throw IllegalStateException("no node answered")
        })
        val job = launch { loop.run() }
        advanceTimeBy(95 * minute)
        assertEquals(3, tries)
        job.cancel()
    }
}

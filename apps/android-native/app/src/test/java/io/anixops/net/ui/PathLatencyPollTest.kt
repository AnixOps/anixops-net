package io.anixops.net.ui

import android.content.Context
import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** `path_latency` is asked every five seconds while polled, and a failure keeps the last answer. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PathLatencyPollTest {
    private val scheduler = TestCoroutineScheduler()
    private val main = StandardTestDispatcher(scheduler)

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun itAsksEveryFiveSecondsUntilCancelled() = runTest(main) {
        var asked = 0
        val transport = CoreTransport { command, _ ->
            check(command == "path_latency") { "unexpected $command" }
            asked += 1
            if (asked == 1) """{"ok":{"running":true,"totalMs":7}}""" else """{"error":"busy"}"""
        }
        val preferences = RuntimeEnvironment.getApplication().getSharedPreferences("test", Context.MODE_PRIVATE)
        val app = AppViewModel(Core(transport, main), preferences)
        val polling = launch { app.pollPathLatency() }
        runCurrent()
        assertEquals(1, asked)
        advanceTimeBy(4_999)
        runCurrent()
        assertEquals(1, asked)
        advanceTimeBy(2)
        runCurrent()
        assertEquals(2, asked)
        assertEquals(7L, app.state.value.pathLatency?.totalMs)
        polling.cancel()
        advanceTimeBy(20_000)
        runCurrent()
        assertEquals(2, asked)
    }
}

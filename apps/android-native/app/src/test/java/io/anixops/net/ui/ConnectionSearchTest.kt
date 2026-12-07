package io.anixops.net.ui

import android.content.Context
import io.anixops.net.core.ConnectionSnapshot
import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The overview's connection search (A3): the shared `connections` view decides which connections match. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class ConnectionSearchTest {
    private val scheduler = TestCoroutineScheduler()
    private val main = StandardTestDispatcher(scheduler)

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private val queries = mutableListOf<String>()

    private fun model(): AppViewModel {
        val transport = CoreTransport { command, args ->
            when (command) {
                "connections" -> {
                    val query = Json.parseToJsonElement(args).jsonObject.getValue("query").jsonPrimitive.content
                    queries += query
                    if (query == "google") {
                        """{"ok":{"running":true,"total":3,"connections":[{"id":3,"target":"www.google.com:443"},{"id":1,"target":"google.com:80"}]}}"""
                    } else {
                        """{"ok":{"running":true,"total":3,"connections":[]}}"""
                    }
                }
                else -> """{"error":"unexpected $command"}"""
            }
        }
        val preferences = RuntimeEnvironment.getApplication().getSharedPreferences("test", Context.MODE_PRIVATE)
        return AppViewModel(Core(transport, main), preferences)
    }

    private fun connection(id: Long) = ConnectionSnapshot(id, "tcp", "h$id.example", "h$id.example:443")

    @Test
    fun theSearchKeepsTheIdsTheViewAnswered() = runTest(main) {
        val app = model()
        app.setConnectionQuery("google")
        advanceUntilIdle()
        assertEquals("google", app.state.value.connectionQuery)
        assertEquals(listOf(3L, 1L), app.state.value.matchedConnections)
        assertEquals(listOf("google"), queries)
    }

    @Test
    fun aBlankSearchShowsEveryConnectionAndAsksNothing() = runTest(main) {
        val app = model()
        app.setConnectionQuery("google")
        advanceUntilIdle()
        app.setConnectionQuery("  ")
        advanceUntilIdle()
        assertNull(app.state.value.matchedConnections)
        assertEquals(listOf("google"), queries)
    }

    @Test
    fun theListShowsTheMatchesNewestFirstAndDropsOnesThatClosed() {
        val open = listOf(connection(1), connection(2), connection(3))
        assertEquals(listOf(3L, 2L, 1L), visibleConnections(open, null).map { it.id })
        assertEquals(listOf(3L, 1L), visibleConnections(open, listOf(3, 9, 1)).map { it.id })
        assertEquals(emptyList<Long>(), visibleConnections(open, emptyList()).map { it.id })
    }

    @Test
    fun aPercentIsWholeAndNeverReadsAsZeroForASmallShare() {
        assertEquals("100%", percent(1f))
        assertEquals("67%", percent(2f / 3f))
        assertEquals("<1%", percent(0.004f))
        assertEquals("0%", percent(0f))
    }
}

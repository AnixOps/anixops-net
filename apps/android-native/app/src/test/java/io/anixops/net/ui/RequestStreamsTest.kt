package io.anixops.net.ui

import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.RequestRow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** Opening a request reads its messages, its HTTP/2 frames and its connection's other requests (A9, A10, A11). */
@OptIn(ExperimentalCoroutinesApi::class)
class RequestStreamsTest {
    private val scheduler = TestCoroutineScheduler()
    private val main = StandardTestDispatcher(scheduler)

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private class Engine(val exchange: String) : CoreTransport {
        val asked = mutableListOf<String>()

        override fun invoke(command: String, args: String): String {
            val request = Json.parseToJsonElement(args).jsonObject.getValue("request").jsonObject
            val cmd = request.getValue("cmd").jsonPrimitive.content
            asked += cmd + ":" + (request["since_message"] ?: request["since"] ?: "")
            return when (cmd) {
                "capture_exchange" -> exchange
                "capture_h2_frames" ->
                    """{"ok":{"h2_frames":{"seen":2,"dropped":0,"frames":[
                        {"index":0,"at_ms":1,"link":"app","dir":"up","type":"HEADERS","stream":1,"length":20},
                        {"index":1,"at_ms":2,"link":"origin","dir":"down","type":"RST_STREAM","stream":1,"length":4,"error":"CANCEL"}]}}}"""
                "capture_connection" ->
                    """{"ok":{"capture":{"id":3,"network":"tcp","destination":"x.example:443","http":[
                        {"started_at_ms":100,"method":"GET","url":"https://x.example/a","status":200,"ended_at_ms":150},
                        {"started_at_ms":400,"method":"GET","url":"https://x.example/events"}]}}}"""
                else -> """{"error":"unexpected $cmd"}"""
            }
        }
    }

    /** Runs the test dispatcher until [done]: the bodies are worked out on a real thread, which it cannot wait for. */
    private fun settle(done: () -> Boolean) {
        repeat(200) {
            scheduler.advanceUntilIdle()
            if (done()) return
            Thread.sleep(10)
        }
    }

    private val row = RequestRow(connectionId = 3, index = 1, method = "GET", url = "https://x.example/events", httpVersion = "HTTP/2", startedAtMs = 400)

    @Test
    fun anOpenedStreamShowsItsMessagesFramesAndTimeline() = runTest(main) {
        val engine = Engine(
            """{"ok":{"exchange":{"started_at_ms":400,"method":"GET","url":"https://x.example/events","status":200,
                "messages":{"seen":2,"dropped":0,"kept":[
                {"index":0,"at_ms":410,"dir":"down","kind":"sse","label":"tick","size":4,"text":"one"},
                {"index":1,"at_ms":420,"dir":"down","kind":"sse","size":4,"text":"two"}]}}}}""",
        )
        val requests = RequestsViewModel(Core(engine, main))
        requests.open(row)
        settle { requests.state.value.opened?.timeline != null }
        val opened = requests.state.value.opened
        assertNotNull(opened)
        assertEquals(listOf("one", "two"), opened!!.messages.messages.map { it.text })
        assertEquals(2, opened.messages.nextIndex)
        assertEquals(2, opened.frames.frames.size)
        assertEquals(listOf(1L), opened.frames.shown(null, onlyNotable = true).map { it.index })
        assertEquals(listOf(0, 1), opened.timeline?.map { it.index })
        assertEquals(listOf(-300L, 0L), opened.timeline?.map { it.offsetMs })
        // The first reads start from the beginning.
        assertTrue("capture_exchange:0" in engine.asked)
        assertTrue("capture_h2_frames:0" in engine.asked)
    }

    @Test
    fun theFrameFiltersChangeWhatTheOpenedRequestShows() = runTest(main) {
        val requests = RequestsViewModel(Core(Engine("""{"ok":{"exchange":{"started_at_ms":400,"method":"GET","url":"u"}}}"""), main))
        requests.open(row)
        settle { requests.state.value.opened?.timeline != null }
        requests.setFrameLink("origin")
        requests.setFrameNotable(true)
        val opened = requests.state.value.opened!!
        assertEquals("origin", opened.frameLink)
        assertTrue(opened.frameNotable)
        assertEquals(listOf(1L), opened.frames.shown(opened.frameLink, opened.frameNotable).map { it.index })
        // A plain request has no messages to show.
        assertNull(opened.exchange?.messages)
    }

    @Test
    fun aRequestNotOverHttp2AsksForNoFrames() = runTest(main) {
        val engine = Engine("""{"ok":{"exchange":{"started_at_ms":400,"method":"GET","url":"u"}}}""")
        val requests = RequestsViewModel(Core(engine, main))
        requests.open(row.copy(httpVersion = "HTTP/1.1"))
        settle { requests.state.value.opened?.timeline != null }
        assertTrue(engine.asked.none { it.startsWith("capture_h2_frames") })
        assertTrue(requests.state.value.opened!!.frames.frames.isEmpty())
    }
}

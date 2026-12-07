package io.anixops.net.core

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The messages, frames and timeline the request inspector shows (A9, A10, A11). */
@OptIn(ExperimentalCoroutinesApi::class)
class StreamLogTest {
    private fun message(index: Long, dir: String = "down") = StreamMessage(index = index, dir = dir, kind = "text", text = "m$index")

    private fun frame(index: Long, type: String = "DATA", link: String = "app", error: String? = null) =
        H2Frame(index = index, link = link, type = type, error = error)

    @Test
    fun messagesAreReadFromWhereTheLastReadStopped() {
        val first = MessageLog().apply(StreamMessages(seen = 2, kept = listOf(message(0), message(1, "up"))))
        assertEquals(2, first.nextIndex)
        assertEquals(listOf(0L, 1L), first.messages.map { it.index })
        // An answer that repeats a message adds nothing twice.
        val second = first.apply(StreamMessages(seen = 3, kept = listOf(message(1), message(2))))
        assertEquals(listOf(0L, 1L, 2L), second.messages.map { it.index })
        assertEquals(3, second.seen)
        assertEquals(0, second.missed)
        assertTrue(second.messages[1].upload)
    }

    @Test
    fun messagesTheEngineDroppedBeforeTheyWereReadAreCounted() {
        val log = MessageLog().apply(StreamMessages(seen = 600, dropped = 88, kept = listOf(message(88), message(89))))
        assertEquals(88, log.missed)
        assertEquals(90, log.nextIndex)
        assertEquals(600, log.seen)
    }

    @Test
    fun theLogKeepsTheNewestMessagesOnly() {
        val many = (0L until MessageLog.MAX_KEPT + 10L).map(::message)
        val log = MessageLog().apply(StreamMessages(seen = many.size.toLong(), kept = many))
        assertEquals(MessageLog.MAX_KEPT, log.messages.size)
        assertEquals(10L, log.messages.first().index)
        assertEquals(10, log.missed)
    }

    @Test
    fun framesFilterByLinkAndByWhatIsNotable() {
        val log = FrameLog().apply(
            H2Frames(
                seen = 4,
                frames = listOf(
                    frame(0),
                    frame(1, "RST_STREAM", "origin", "CANCEL"),
                    frame(2, "GOAWAY", "app"),
                    frame(3, "HEADERS", "origin"),
                ),
            ),
        )
        assertEquals(4, log.nextIndex)
        assertEquals(4, log.shown(null, false).size)
        assertEquals(listOf(1L, 3L), log.shown("origin", false).map { it.index })
        assertEquals(listOf(1L, 2L), log.shown(null, true).map { it.index })
        assertEquals(listOf(1L), log.shown("origin", true).map { it.index })
    }

    @Test
    fun aFramesDetailIsItsErrorOrItsValue() {
        assertEquals("CANCEL", H2Frame(type = "RST_STREAM", error = "CANCEL").detail)
        assertEquals("+65535", H2Frame(type = "WINDOW_UPDATE", value = 65535).detail)
        assertEquals("last 7", H2Frame(type = "GOAWAY", value = 7).detail)
        assertEquals("3", H2Frame(type = "SETTINGS", value = 3).detail)
        assertNull(H2Frame(type = "DATA").detail)
        assertFalse(H2Frame(type = "DATA").notable)
    }

    @Test
    fun theTimelinePlacesEveryRequestAgainstTheOpenedOne() {
        val http = listOf(
            CaptureExchange(startedAtMs = 1_000, endedAtMs = 1_200, method = "GET", url = "https://a.example/1", status = 200),
            CaptureExchange(startedAtMs = 1_500, endedAtMs = null, method = "POST", url = "https://a.example/2"),
            CaptureExchange(startedAtMs = 900, endedAtMs = 950, method = "GET", url = "https://a.example/0", status = 304),
        )
        val timeline = connectionTimeline(http, current = 1)
        assertEquals(listOf(2, 0, 1), timeline.map { it.index })
        assertEquals(listOf(-600L, -500L, 0L), timeline.map { it.offsetMs })
        assertEquals(listOf(false, false, true), timeline.map { it.current })
        assertEquals(200L, timeline[1].durationMs)
        assertNull(timeline[2].durationMs)
        assertTrue(connectionTimeline(http, current = 9).isEmpty())
    }

    @Test
    fun anExchangeCarriesItsMessagesAndAskedFromWhereTheLogStopped() = runTest {
        val asked = mutableListOf<String>()
        val transport = CoreTransport { command, args ->
            assertEquals("runtime_control", command)
            val request = Json.parseToJsonElement(args).jsonObject.getValue("request").jsonObject
            asked += request.getValue("since_message").jsonPrimitive.content
            """{"ok":{"exchange":{"started_at_ms":1,"method":"GET","url":"https://x.example/ws","status":101,
                "messages":{"seen":5,"dropped":1,"kept":[{"index":3,"at_ms":9,"dir":"up","kind":"text","size":2,"text":"hi"},
                {"index":4,"at_ms":10,"dir":"down","kind":"binary","size":3,"data_base64":"AAEC"}]}}}}"""
        }
        val core = Core(transport, StandardTestDispatcher(testScheduler))
        val exchange = checkNotNull(core.captureExchange(RequestKey(7, 0), sinceMessage = 3))
        assertEquals(listOf("3"), asked)
        val messages = checkNotNull(exchange.messages)
        assertEquals(5, messages.seen)
        assertEquals(listOf("up", "down"), messages.kept.map { it.dir })
        assertTrue(messages.kept[0].upload)
        assertEquals("AAEC", messages.kept[1].dataBase64)
    }

    @Test
    fun theFramesOfAConnectionAreAskedFromTheNextIndex() = runTest {
        var request = ""
        val transport = CoreTransport { _, args ->
            request = Json.parseToJsonElement(args).jsonObject.getValue("request").toString()
            """{"ok":{"h2_frames":{"seen":2,"dropped":0,"frames":[{"index":4,"at_ms":1,"link":"origin","dir":"up",
                "type":"WINDOW_UPDATE","flag_names":["END_STREAM"],"stream":3,"length":4,"value":100}]}}}"""
        }
        val core = Core(transport, StandardTestDispatcher(testScheduler))
        val frames = checkNotNull(core.captureH2Frames(9, since = 4))
        assertEquals("""{"cmd":"capture_h2_frames","id":9,"since":4}""", request)
        assertEquals("origin", frames.frames.single().link)
        assertEquals(listOf("END_STREAM"), frames.frames.single().flags)
        // A connection capture no longer holds answers null.
        val gone = Core(CoreTransport { _, _ -> """{"ok":{"h2_frames":null}}""" }, StandardTestDispatcher(testScheduler))
        assertNull(gone.captureH2Frames(9))
    }
}

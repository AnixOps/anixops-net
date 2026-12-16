package io.anixops.net.core

import java.io.File
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The member 「直连」 and 「NAT 类型」 display comes from the shared `view.mesh_direct`
 * (crates/client-view/fixtures/mesh_direct.json, which the Rust tests check against the command); the app keeps no
 * copy of its rules. Every sample's answer decodes into the app's models, and the app's call carries the sample's
 * arguments through the command channel.
 */
class MeshDirectViewTest {
    private val samples: List<JsonObject> by lazy {
        val path = System.getProperty("meshDirectCases") ?: error("the meshDirectCases system property is not set")
        // The fixture is shared with `view.mesh_mark_saved`, whose samples this class does not cover.
        Envelope.json.parseToJsonElement(File(path).readText()).jsonArray.map { it.jsonObject }
            .filter { it.getValue("command").jsonPrimitive.content == "view.mesh_direct" }
    }

    private val states = setOf(
        "connected", "connected_listener", "connected_punch", "trying", "backoff", "backoff_wait", "disabled", "not_attempted",
    )
    private val reasons = setOf(
        "peer_disable_p2p", "symmetric_nat", "punch_failed", "no_candidates", "nat_unknown", "on_demand_idle",
    )
    private val nats = setOf("open", "cone", "symmetric", "unknown")

    private fun answerOf(sample: JsonObject): JsonElement = sample.getValue("answer")

    @Test
    fun everySampleDecodesIntoTheModels() {
        assertTrue("no view.mesh_direct samples", samples.isNotEmpty())
        for (sample in samples) {
            assertEquals("view.mesh_direct", sample.getValue("command").jsonPrimitive.content)
            val view = Envelope.json.decodeFromJsonElement(MeshDirectView.serializer(), answerOf(sample))
            val answer = answerOf(sample).jsonObject
            val direct = view.direct
            if (direct != null) {
                assertTrue("state ${direct.state}", direct.state in states)
                assertTrue("reason ${direct.reason}", direct.reason == null || direct.reason in reasons)
                if (direct.state == "backoff") assertTrue("failures", direct.failures >= 1) else assertEquals(0L, direct.failures)
                assertEquals(answer.getValue("direct").jsonObject.getValue("state").jsonPrimitive.content, direct.state)
            } else {
                assertEquals("null", answer.getValue("direct").toString())
            }
            assertTrue("nat ${view.nat}", view.nat == null || view.nat in nats)
        }
    }

    @Test
    fun everyStateReasonAndNatIsCovered() {
        val views = samples.map { Envelope.json.decodeFromJsonElement(MeshDirectView.serializer(), answerOf(it)) }
        assertEquals(states, views.mapNotNull { it.direct?.state }.toSet())
        assertEquals(reasons, views.mapNotNull { it.direct?.reason }.toSet())
        assertEquals(nats, views.mapNotNull { it.nat }.toSet())
        assertTrue(views.any { it.direct == null })
    }

    @Test
    fun theCoreAnswersEverySampleThroughTheCommandChannel() = runTest {
        for (sample in samples) {
            val args = sample.getValue("args").jsonObject
            val seen = mutableListOf<Pair<String, String>>()
            val transport = CoreTransport { command, arguments ->
                seen += command to arguments
                """{"ok":${answerOf(sample)}}"""
            }
            val core = Core(transport, StandardTestDispatcher(testScheduler))
            val view = core.call("view.mesh_direct", MeshDirectView.serializer(), args)
            assertEquals(listOf("view.mesh_direct"), seen.map { it.first })
            assertEquals(args, Envelope.json.parseToJsonElement(seen.single().second))
            assertEquals(Envelope.json.decodeFromJsonElement(MeshDirectView.serializer(), answerOf(sample)), view)
        }
    }

    @Test
    fun theMeshPageAsksOncePerMemberWithADirectObjectAndOnceForTheNat() = runTest {
        val asked = mutableListOf<JsonObject>()
        val transport = CoreTransport { command, arguments ->
            when (command) {
                "mesh_status_with_capabilities" -> """{"ok":{"status":{"members":[
                    {"id":"a","direct":{"state":"backoff","failures":2,"reason":"punch_failed"}},
                    {"id":"b"},
                    {"id":"c","direct":{"state":"something_new"}}],
                    "self":{"nat":{"type":"cone"}}},"capabilities":{}}}"""
                "view.mesh_entry" -> """{"ok":{"available":true}}"""
                "view.mesh_members", "view.mesh_subnets", "view.mesh_paths" -> """{"ok":{}}"""
                "view.mesh_notices" -> """{"ok":[]}"""
                "view.address_acquiring" -> """{"ok":null}"""
                "view.mesh_region", "view.mesh_bidirectional" -> """{"ok":{}}"""
                "view.mesh_direct" -> {
                    val given = Envelope.json.parseToJsonElement(arguments).jsonObject
                    asked += given
                    val id = given["member"]?.jsonObject?.get("id")?.jsonPrimitive?.content
                    when (id) {
                        "a" -> """{"ok":{"direct":{"state":"backoff","failures":2,"reason":"punch_failed"},"nat":null}}"""
                        "c" -> """{"ok":{"direct":null,"nat":null}}"""
                        else -> """{"ok":{"direct":null,"nat":"cone"}}"""
                    }
                }
                else -> error("unexpected $command")
            }
        }
        val page = checkNotNull(Core(transport, StandardTestDispatcher(testScheduler)).meshPage("none", "", "", ""))
        assertEquals("cone", page.nat)
        assertEquals(setOf("a"), page.directs.keys)
        assertEquals(MeshDirectState("backoff", 2, "punch_failed"), page.directs["a"])
        assertNull(page.directs["b"])
        assertNull(page.directs["c"])
        assertEquals(3, asked.size)
        assertEquals(1, asked.count { "member" !in it })
    }

    @Test
    fun aCoreWithoutTheDirectCommandStillLoadsThePage() = runTest {
        val transport = CoreTransport { command, _ ->
            when (command) {
                "mesh_status_with_capabilities" -> """{"ok":{"status":{"members":[{"id":"a","direct":{"state":"direct"}}]},"capabilities":{}}}"""
                "view.mesh_entry" -> """{"ok":{"available":true}}"""
                "view.mesh_members", "view.mesh_subnets", "view.mesh_paths", "view.mesh_region", "view.mesh_bidirectional" -> """{"ok":{}}"""
                "view.mesh_notices" -> """{"ok":[]}"""
                "view.address_acquiring" -> """{"ok":null}"""
                "view.mesh_direct" -> """{"error":"unknown command view.mesh_direct"}"""
                else -> error("unexpected $command")
            }
        }
        val page = checkNotNull(Core(transport, StandardTestDispatcher(testScheduler)).meshPage("none", "", "", ""))
        assertNull(page.nat)
        assertEquals(emptySet<String>(), page.directs.keys)
    }
}

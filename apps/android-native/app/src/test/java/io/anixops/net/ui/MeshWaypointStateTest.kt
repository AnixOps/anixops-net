package io.anixops.net.ui

import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.Envelope
import io.anixops.net.core.MeshGrant
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test

/** The waypoint setting of the mesh page: what is sent for the switch, a grant added, removed and put back. */
@OptIn(ExperimentalCoroutinesApi::class)
class MeshWaypointStateTest {
    private val main = StandardTestDispatcher()

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private val sent = mutableListOf<JsonObject>()
    private var reply = """{"ok":{"ok":true}}"""
    private var enabled = true
    private var grants = listOf(
        """{"memberKey":"key-a","kind":"subnet","target":"192.0.2.0/24","name":"fra-gw"}""",
        """{"memberKey":"key-b","kind":"peer","target":"198.51.100.7","name":"ams-gw"}""",
    )

    private val transport = CoreTransport { command, args ->
        when (command) {
            "mesh_status_with_capabilities" -> """{"ok":{"status":{"network":{"id":"office"}}}}"""
            "runtime_control" -> {
                val request = Envelope.json.parseToJsonElement(args).jsonObject.getValue("request").jsonObject
                sent += request
                if (reply == """{"ok":{"ok":true}}""") store(request.getValue("bidirectional_waypoint").jsonObject)
                reply
            }
            "view.mesh_bidirectional" ->
                """{"ok":{"canSetWaypoint":true,"waypoint":{"offered":true,"canEdit":true,"enabled":$enabled,
                    "grants":[${grants.joinToString(",")}]}}}"""
            "view.mesh_entry" -> """{"ok":{"available":true}}"""
            "view.mesh_direct" -> """{"ok":{"direct":null,"nat":null}}"""
            "view.mesh_members", "view.mesh_subnets", "view.mesh_paths", "view.mesh_region" -> """{"ok":{}}"""
            "view.address_acquiring" -> """{"ok":null}"""
            "view.mesh_notices", "mesh_networks" -> """{"ok":[]}"""
            else -> error("unexpected $command")
        }
    }

    /** What the engine now holds, as the next answer shows it. */
    private fun store(setting: JsonObject) {
        enabled = setting.getValue("enabled").jsonPrimitive.content == "true"
        grants = setting.getValue("grants").jsonArray.map { grant ->
            val fields = grant.jsonObject
            val peer = fields["to_peer"]?.jsonPrimitive?.content
            val key = fields.getValue("member_key").jsonPrimitive.content
            """{"memberKey":"$key","kind":"${if (peer != null) "peer" else "subnet"}",
                "target":"${peer ?: fields.getValue("to_subnet").jsonPrimitive.content}","name":"n-$key"}"""
        }
    }

    private fun grantsSent(request: JsonObject): JsonArray =
        request.getValue("bidirectional_waypoint").jsonObject.getValue("grants").jsonArray

    @Test
    fun removingAGrantSendsTheRestAndOffersToPutItBackFor8Seconds() = runTest(main) {
        val mesh = MeshViewModel(Core(transport, main))
        mesh.setGroupBy("none")
        runCurrent()
        mesh.removeGrant(0)
        runCurrent()
        val request = sent.last()
        assertEquals("mesh_set_bidirectional_waypoint", request.getValue("cmd").jsonPrimitive.content)
        assertEquals("office", request.getValue("network").jsonPrimitive.content)
        assertEquals(1, grantsSent(request).size)
        assertEquals("key-b", grantsSent(request).single().jsonObject.getValue("member_key").jsonPrimitive.content)
        assertEquals(MeshGrant("key-a", "subnet", "192.0.2.0/24", "fra-gw"), mesh.state.value.removedGrant?.grant)
        advanceTimeBy(MeshViewModel.REMOVED_MILLIS - 1)
        assertNotNull(mesh.state.value.removedGrant)
        advanceTimeBy(2)
        runCurrent()
        assertNull(mesh.state.value.removedGrant)
    }

    @Test
    fun undoingPutsTheGrantBackAtItsPlaceOnce() = runTest(main) {
        val mesh = MeshViewModel(Core(transport, main))
        mesh.setGroupBy("none")
        runCurrent()
        mesh.removeGrant(0)
        runCurrent()
        mesh.undoGrantRemoval()
        runCurrent()
        assertEquals(
            listOf("key-a", "key-b"),
            grantsSent(sent.last()).map { it.jsonObject.getValue("member_key").jsonPrimitive.content },
        )
        assertNull(mesh.state.value.removedGrant)
        // Nothing left to undo: nothing more is sent.
        val count = sent.size
        mesh.undoGrantRemoval()
        runCurrent()
        assertEquals(count, sent.size)
    }

    @Test
    fun theSwitchAndAnAddedGrantKeepTheRestOfTheSetting() = runTest(main) {
        val mesh = MeshViewModel(Core(transport, main))
        mesh.setGroupBy("none")
        runCurrent()
        mesh.setWaypoint(false)
        runCurrent()
        val off = sent.last().getValue("bidirectional_waypoint").jsonObject
        assertEquals("false", off.getValue("enabled").jsonPrimitive.content)
        assertEquals(2, off.getValue("grants").jsonArray.size)
        mesh.addGrant(MeshGrant("key-c", "subnet", "203.0.113.0/24", "lon-host"))
        runCurrent()
        val added = grantsSent(sent.last())
        assertEquals(3, added.size)
        assertEquals(
            Json.parseToJsonElement("""{"member_key":"key-c","to_subnet":"203.0.113.0/24"}"""),
            added.last(),
        )
    }

    @Test
    fun aRefusedRemovalOffersNoUndoAndSaysWhy() = runTest(main) {
        reply = """{"ok":{"ok":false,"error":{"code":"waypoint_not_saved"}}}"""
        val mesh = MeshViewModel(Core(transport, main))
        mesh.setGroupBy("none")
        runCurrent()
        mesh.removeGrant(1)
        runCurrent()
        assertNull(mesh.state.value.removedGrant)
        assertEquals("waypoint_not_saved", mesh.state.value.refusal?.code)
    }
}

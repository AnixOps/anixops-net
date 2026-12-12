package io.anixops.net.ui

import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.Envelope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class MeshEditStateTest {
    private val main = StandardTestDispatcher()

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun effectiveNoOpAndBusyRequestsCannotSubmitAndRefusalLeavesTheDraftReadyToRetry() = runTest(main) {
        var reads = 0
        var saves = 0
        var canEdit = JsonPrimitive("true")
        var reviewAvailable = true
        val transport = CoreTransport { command, args ->
            when (command) {
                "mesh_status_with_capabilities" ->
                    """{"ok":{"status":{"network":{"id":"orchard","canEdit":$canEdit}}}}"""
                "view.mesh_entry" -> """{"ok":{"available":true}}"""
                "view.mesh_members", "view.mesh_subnets", "view.mesh_paths", "view.mesh_region" -> """{"ok":{}}"""
                "view.mesh_notices", "mesh_networks" -> """{"ok":[]}"""
                "mesh_network_form" -> {
                    reads += 1
                    """{"ok":{"name":"orchard","peers":"udp://192.0.2.10:11010","address":"192.0.2.5/24",
                        "standard":false,"fieldEdits":true}}"""
                }
                "view.mesh_form" -> if (reviewAvailable) review(args) else """{"ok":{}}"""
                "edit_mesh_network" -> {
                    saves += 1
                    if (saves == 1) """{"ok":{"ok":false,"error":{"code":"not_allowed"}}}"""
                    else """{"ok":{"ok":true}}"""
                }
                else -> error("unexpected $command")
            }
        }
        val mesh = MeshViewModel(Core(transport, main))
        mesh.setGroupBy("none")
        advanceUntilIdle()
        assertNull(checkNotNull(mesh.state.value.page).editableNetworkId)
        mesh.openNetworkEdit("orchard")
        canEdit = JsonPrimitive(true)
        mesh.setGroupBy("role")
        advanceUntilIdle()
        mesh.openNetworkEdit("orchard")
        assertTrue(checkNotNull(mesh.state.value.edit).loading)
        mesh.openNetworkEdit("orchard")
        advanceUntilIdle()
        val initial = checkNotNull(mesh.state.value.edit?.draft)
        mesh.updateNetworkEdit(initial.copy(peers = " UDP://192.0.2.10 ", address = "192.0.2.5/24 "))
        advanceUntilIdle()
        assertEquals(false, mesh.state.value.edit?.review?.changed)
        mesh.saveNetworkEdit()
        assertFalse(checkNotNull(mesh.state.value.edit).saving)
        val draft = initial.copy(address = "192.0.2.6/24")
        reviewAvailable = false
        mesh.updateNetworkEdit(draft)
        advanceUntilIdle()
        assertEquals("edit_review_failed", mesh.state.value.edit?.refusal?.code)
        assertEquals(draft, mesh.state.value.edit?.draft)
        mesh.saveNetworkEdit()
        assertFalse(checkNotNull(mesh.state.value.edit).saving)
        reviewAvailable = true
        mesh.updateNetworkEdit(draft)
        advanceUntilIdle()
        mesh.saveNetworkEdit()
        assertTrue(checkNotNull(mesh.state.value.edit).saving)
        mesh.saveNetworkEdit()
        mesh.updateNetworkEdit(draft.copy(address = "192.0.2.7/24"))
        mesh.closeNetworkEdit()
        advanceUntilIdle()
        val editor = checkNotNull(mesh.state.value.edit)
        assertFalse(editor.saving)
        assertTrue(editor.canSave)
        assertEquals(draft, editor.draft)
        assertEquals("not_allowed", editor.refusal?.code)
        assertEquals(1, saves)
        mesh.saveNetworkEdit()
        advanceUntilIdle()
        assertNull(mesh.state.value.edit)
        assertEquals(2, saves)
        assertEquals(1, reads)
    }

    private fun review(args: String): String {
        val current = Envelope.json.parseToJsonElement(args).jsonObject.getValue("current").jsonObject
        val changed = current.getValue("address").jsonPrimitive.content.trim() == "192.0.2.6/24"
        val fields = if (changed) "[\"address\"]" else "[]"
        return """{"ok":{"changed":$changed,"fields":$fields,"listen":null,"invalidPeer":null,
            "peers":[{"server":"192.0.2.10","port":11010,"transport":"udp"}]}}"""
    }
}

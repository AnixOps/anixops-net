package io.anixops.net.ui

import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.Envelope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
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
                "view.mesh_direct" -> """{"ok":{"direct":null,"nat":null}}"""
                "view.mesh_members", "view.mesh_subnets", "view.mesh_paths", "view.mesh_region", "view.mesh_bidirectional" -> """{"ok":{}}"""
                "view.mesh_notices", "mesh_networks" -> """{"ok":[]}"""
                "view.address_acquiring" -> """{"ok":null}"""
                "view.address_plan" -> """{"ok":{"mode":"fixed","address":"192.0.2.5/24","problem":null,
                    "hintId":"mesh.add.address_hint_required","autoAddress":false}}"""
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

    @Test
    fun unavailablePollBlocksSaveUntilTheEditableNetworkIsReadAgain() = runTest(main) {
        val fixture = MeshPollFixture()
        val mesh = fixture.mesh
        val ready = openDirtyEditor(mesh)

        fixture.statusReply = Envelope.error("Status temporarily unavailable")
        pollNext()
        assertNull(mesh.state.value.page)
        val unavailable = checkNotNull(mesh.state.value.edit)
        assertEquals(ready.draft, unavailable.draft)
        assertEquals(ready.review, unavailable.review)
        assertFalse(unavailable.canSave)
        assertNull(unavailable.targetRefusal)
        mesh.saveNetworkEdit()
        runCurrent()
        assertEquals(0, fixture.saves)
        assertFalse(checkNotNull(mesh.state.value.edit).saving)
        assertNull(mesh.state.value.edit?.targetRefusal)

        fixture.statusReply = meshStatus("orchard")
        pollNext()
        assertEquals("orchard", mesh.state.value.page?.editableNetworkId)
        val recovered = checkNotNull(mesh.state.value.edit)
        assertEquals(ready.draft, recovered.draft)
        assertEquals(ready.review, recovered.review)
        assertTrue(recovered.canSave)
        mesh.saveNetworkEdit()
        runCurrent()
        assertEquals(1, fixture.saves)
        assertNull(mesh.state.value.edit)
    }

    @Test
    fun switchingNetworksKeepsTheDraftRefusedAfterTheOriginalNetworkReturns() = runTest(main) {
        assertConfirmedTargetChangeCannotSave("terrace")
    }

    @Test
    fun losingTheActiveNetworkKeepsTheDraftRefusedAfterItReturns() = runTest(main) {
        assertConfirmedTargetChangeCannotSave(null)
    }

    private fun TestScope.assertConfirmedTargetChangeCannotSave(network: String?) {
        val fixture = MeshPollFixture()
        val mesh = fixture.mesh
        val ready = openDirtyEditor(mesh)

        fixture.statusReply = meshStatus(network)
        pollNext()
        assertEquals(network, checkNotNull(mesh.state.value.page).editableNetworkId)
        val switched = checkNotNull(mesh.state.value.edit)
        assertEquals("edit_switched", switched.targetRefusal?.code)
        assertFalse(switched.canSave)

        fixture.statusReply = meshStatus("orchard")
        pollNext()
        assertEquals("orchard", mesh.state.value.page?.editableNetworkId)
        val refused = checkNotNull(mesh.state.value.edit)
        assertEquals(ready.draft, refused.draft)
        assertEquals("edit_switched", refused.targetRefusal?.code)
        assertFalse(refused.canSave)
        mesh.saveNetworkEdit()
        runCurrent()
        assertEquals(0, fixture.saves)
    }

    private fun TestScope.openDirtyEditor(mesh: MeshViewModel): MeshNetworkEdit {
        backgroundScope.launch { mesh.poll() }
        runCurrent()
        mesh.openNetworkEdit("orchard")
        runCurrent()
        val initial = checkNotNull(mesh.state.value.edit?.draft)
        mesh.updateNetworkEdit(initial.copy(address = "192.0.2.6/24"))
        runCurrent()
        return checkNotNull(mesh.state.value.edit).also { assertTrue(it.canSave) }
    }

    private fun TestScope.pollNext() {
        advanceTimeBy(MeshViewModel.POLL_MILLIS)
        runCurrent()
    }

    private inner class MeshPollFixture {
        var statusReply = meshStatus("orchard")
        var saves = 0
            private set

        private val transport = CoreTransport { command, args ->
            when (command) {
                "mesh_status_with_capabilities" -> statusReply
                "runtime_control" -> Envelope.error("Status temporarily unavailable")
                "view.mesh_entry" -> """{"ok":{"available":true}}"""
                "view.mesh_direct" -> """{"ok":{"direct":null,"nat":null}}"""
                "view.mesh_members", "view.mesh_subnets", "view.mesh_paths", "view.mesh_region", "view.mesh_bidirectional" -> """{"ok":{}}"""
                "view.mesh_notices", "mesh_networks" -> """{"ok":[]}"""
                "view.address_acquiring" -> """{"ok":null}"""
                "view.address_plan" -> """{"ok":{"mode":"fixed","address":"192.0.2.5/24","problem":null,
                    "hintId":"mesh.add.address_hint_required","autoAddress":false}}"""
                "mesh_network_form" -> """{"ok":{"name":"orchard","peers":"udp://192.0.2.10:11010",
                    "address":"192.0.2.5/24","standard":false,"fieldEdits":true}}"""
                "view.mesh_form" -> review(args)
                "edit_mesh_network" -> {
                    saves += 1
                    """{"ok":{"ok":true}}"""
                }
                else -> error("unexpected $command")
            }
        }
        val mesh = MeshViewModel(Core(transport, main))
    }

    private fun meshStatus(network: String?): String {
        val entry = if (network == null) "null" else """{"id":${JsonPrimitive(network)},"canEdit":true}"""
        return """{"ok":{"status":{"network":$entry}}}"""
    }

    private fun review(args: String): String {
        val current = Envelope.json.parseToJsonElement(args).jsonObject.getValue("current").jsonObject
        val changed = current.getValue("address").jsonPrimitive.content.trim() == "192.0.2.6/24"
        val fields = if (changed) "[\"address\"]" else "[]"
        return """{"ok":{"changed":$changed,"fields":$fields,"listen":null,"invalidPeer":null,
            "peers":[{"server":"192.0.2.10","port":11010,"transport":"udp"}]}}"""
    }
}

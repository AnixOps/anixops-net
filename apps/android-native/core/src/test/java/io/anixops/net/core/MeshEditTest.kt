package io.anixops.net.core

import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class MeshEditTest {
    @Test
    fun prefillRequiresABooleanCapabilityAndKeepsTheSecretBlank() = runTest {
        var capability = ""
        var refusal: String? = null
        val core = Core(CoreTransport { command, args ->
            assertEquals("mesh_network_form", command)
            assertEquals(json("""{"network":"orchard"}"""), json(args))
            refusal ?: """{"ok":{"name":"orchard","peers":"udp://192.0.2.10:11010","address":"192.0.2.5/24",
                "standard":false,"listen":"11010"$capability}}"""
        }, StandardTestDispatcher(testScheduler))
        for (value in listOf(null, "false", "null", "1", "\"true\"")) {
            capability = value?.let { ",\"fieldEdits\":$it" }.orEmpty()
            val error = runCatching { core.meshNetworkForm("orchard") }.exceptionOrNull() as CoreException
            assertEquals("edit_requires_update", error.code)
        }
        capability = ",\"fieldEdits\":true"
        assertEquals(initial, core.meshNetworkForm("orchard"))
        refusal = """{"ok":{"ok":false,"error":{"code":"edit_unencrypted"}}}"""
        val error = runCatching { core.meshNetworkForm("orchard") }.exceptionOrNull() as CoreException
        assertEquals("edit_unencrypted", error.code)
    }

    @Test
    fun scopedPeersGoThroughSharedReviewAndOnlyTheEffectiveFieldIsSaved() = runTest {
        val peers = "udp://[2001:db8::2%0003]:443"
        val current = initial.copy(peers = peers, address = "192.0.2.5/24 ")
        val calls = mutableListOf<String>()
        val core = Core(CoreTransport { command, args ->
            calls += command
            when (command) {
                "view.mesh_form" -> {
                    val expected = """{"initial":{"peers":"udp://192.0.2.10:11010","address":"192.0.2.5/24",
                        "standard":false,"listen":""},"current":{"peers":"$peers","address":"192.0.2.5/24 ",
                        "standard":false,"listen":""},"secretEntered":false}"""
                    assertEquals(json(expected), json(args))
                    """{"ok":{"changed":true,"fields":["peers"],"listen":null,"invalidPeer":null,
                        "peers":[{"server":"2001:db8::2%0003","port":443,"transport":"udp"}]}}"""
                }
                "edit_mesh_network" -> {
                    assertEquals(json("""{"network":"orchard","peers":"$peers"}"""), json(args))
                    """{"ok":{"ok":true}}"""
                }
                else -> error("unexpected $command")
            }
        }, StandardTestDispatcher(testScheduler))
        assertNull(core.editMeshNetwork(current, initial))
        assertEquals(listOf("view.mesh_form", "edit_mesh_network"), calls)
    }

    private fun json(text: String) = Envelope.json.parseToJsonElement(text).jsonObject

    private companion object {
        val initial = MeshNetworkDraft(
            name = "orchard", peers = "udp://192.0.2.10:11010", address = "192.0.2.5/24", forwardSecrecy = true,
        )
    }
}

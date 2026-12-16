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
                    val expected = """{"initial":{"peers":"udp://192.0.2.10:11010","address":"192.0.2.5/24","range":"",
                        "standard":false,"listen":"11010"},"current":{"peers":"$peers","address":"192.0.2.5/24 ",
                        "range":"","standard":false,"listen":"11010"},"secretEntered":false}"""
                    assertEquals(json(expected), json(args))
                    """{"ok":{"changed":true,"fields":["peers"],"listen":null,"invalidPeer":null,
                        "peers":[{"server":"2001:db8::2%0003","port":443,"transport":"udp"}]}}"""
                }
                "view.address_plan" -> """{"ok":{"mode":"fixed","address":"192.0.2.5/24","range":null,"problem":null,
                    "hintId":"mesh.add.address_hint_required","autoAddress":false}}"""
                "edit_mesh_network" -> {
                    assertEquals(json("""{"network":"orchard","peers":"$peers"}"""), json(args))
                    """{"ok":{"ok":true}}"""
                }
                else -> error("unexpected $command")
            }
        }, StandardTestDispatcher(testScheduler))
        assertNull(core.editMeshNetwork(current, initial))
        assertEquals(listOf("view.mesh_form", "view.address_plan", "edit_mesh_network"), calls)
    }

    @Test
    fun theAddressVerdictComesFromTheSharedReview() {
        val review = Envelope.json.decodeFromString(
            MeshNetworkReview.serializer(),
            """{"changed":true,"fields":["address"],"invalidAddress":true,"invalidListen":false,
                "peers":[{"server":"192.0.2.10","port":11010,"transport":"tcp"}]}""",
        )
        val draft = initial.copy(address = "192.0.2.5/31")
        // Before the plan arrives the review falls back to its own verdict; with it, the plan decides.
        assertEquals(MeshNetworkDraft.Problem.Address, review.problem(draft))
        assertEquals(MeshNetworkDraft.Problem.AddressPending, review.copy(invalidAddress = false).problem(draft))
        assertEquals(
            MeshNetworkDraft.Problem.Address,
            review.copy(plan = MeshAddressPlan(problem = "address")).problem(draft),
        )
        assertNull(review.copy(plan = MeshAddressPlan(address = "192.0.2.5/24")).problem(initial))
    }

    // The ranges in these tests (10.88.0.0/24, 10.99.0.0/24) must be private ranges: the shared view rejects documentation ranges.
    @Test
    fun theFormReadsTheRangeAndWhetherTheKernelAssignsAddresses() = runTest {
        val core = Core(CoreTransport { command, _ ->
            assertEquals("mesh_network_form", command)
            """{"ok":{"name":"orchard","peers":"udp://192.0.2.10:11010","address":"","range":"10.88.0.0/24",
                "autoAddress":true,"standard":true,"listen":null,"fieldEdits":true}}"""
        }, StandardTestDispatcher(testScheduler))
        val form = core.meshNetworkForm("orchard")
        assertEquals("", form.address)
        assertEquals("10.88.0.0/24", form.range)
        assertEquals(true, form.autoAddress)
    }

    @Test
    fun anEditedAddressOrRangeIsSavedAsTheTwoTogether() = runTest {
        val saved = initial.copy(address = "", range = "10.88.0.0/24", forwardSecrecy = false, autoAddress = true)
        val current = saved.copy(range = "10.99.0.0/24")
        var sent: String? = null
        val core = Core(CoreTransport { command, args ->
            when (command) {
                "view.mesh_form" -> """{"ok":{"changed":true,"fields":["range"],"invalidPeer":null,
                    "peers":[{"server":"192.0.2.10","port":11010,"transport":"udp"}]}}"""
                "view.address_plan" -> {
                    assertEquals(json("""{"address":"","range":"10.99.0.0/24","standard":true}"""), json(args))
                    """{"ok":{"mode":"auto","address":null,"range":"10.99.0.0/24","problem":null,
                        "hintId":"mesh.add.address_hint","autoAddress":true}}"""
                }
                "edit_mesh_network" -> {
                    sent = args
                    """{"ok":{"ok":true}}"""
                }
                else -> error("unexpected $command")
            }
        }, StandardTestDispatcher(testScheduler))
        assertNull(core.editMeshNetwork(current, saved))
        assertEquals(json("""{"network":"orchard","address":"","range":"10.99.0.0/24"}"""), json(checkNotNull(sent)))
    }

    @Test
    fun aBlankAddressTheKernelDoesNotAssignIsRefusedBeforeSaving() = runTest {
        val blank = initial.copy(address = "")
        var saves = 0
        val core = Core(CoreTransport { command, _ ->
            when (command) {
                "view.mesh_form" -> """{"ok":{"changed":true,"fields":["address"],"invalidPeer":null,
                    "peers":[{"server":"192.0.2.10","port":11010,"transport":"udp"}]}}"""
                "view.address_plan" -> """{"ok":{"mode":"auto","address":null,"range":null,"problem":"address_missing",
                    "hintId":"mesh.add.address_hint_required","autoAddress":false}}"""
                "edit_mesh_network" -> {
                    saves += 1
                    """{"ok":{"ok":true}}"""
                }
                else -> error("unexpected $command")
            }
        }, StandardTestDispatcher(testScheduler))
        assertEquals(MeshRefusal("invalid_argument"), core.editMeshNetwork(blank, initial))
        assertEquals(0, saves)
    }

    private fun json(text: String) = Envelope.json.parseToJsonElement(text).jsonObject

    private companion object {
        val initial = MeshNetworkDraft(
            name = "orchard", peers = "udp://192.0.2.10:11010", address = "192.0.2.5/24", forwardSecrecy = true,
            listen = "11010",
        )
    }
}

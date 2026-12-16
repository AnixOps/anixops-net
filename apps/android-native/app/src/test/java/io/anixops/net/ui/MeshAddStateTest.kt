package io.anixops.net.ui

import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.Envelope
import io.anixops.net.core.MeshAddressPlan
import io.anixops.net.core.MeshNetworkDraft
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** 添加网络: the address and range are read by the shared view, and only an answer for the current fields saves. */
@OptIn(ExperimentalCoroutinesApi::class)
class MeshAddStateTest {
    private val main = StandardTestDispatcher()

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private val asked = mutableListOf<JsonObject>()
    private val saved = mutableListOf<JsonObject>()

    /** Answers `view.address_plan` as a kernel that assigns addresses would. */
    private val transport = CoreTransport { command, args ->
        val arguments = Envelope.json.parseToJsonElement(args).jsonObject
        when (command) {
            "view.address_plan" -> {
                asked += arguments
                val address = arguments.getValue("address").jsonPrimitive.content.trim()
                val range = arguments.getValue("range").jsonPrimitive.content.trim()
                val answer = if (address.isEmpty()) {
                    """{"mode":"auto","address":null,"range":${if (range.isEmpty()) "null" else "\"$range\""},
                        "problem":null,"hintId":"mesh.add.address_hint","autoAddress":true}"""
                } else {
                    """{"mode":"fixed","address":"$address","range":null,"problem":null,
                        "hintId":"mesh.add.address_hint","autoAddress":true}"""
                }
                """{"ok":$answer}"""
            }
            "save_mesh_network" -> {
                saved += arguments.getValue("config").jsonObject
                """{"ok":{"ok":true}}"""
            }
            "mesh_networks" -> """{"ok":[]}"""
            else -> """{"error":"unavailable"}"""
        }
    }

    // The ranges below must be private ranges: the shared view rejects a documentation range such as 198.51.100.0/24.
    private fun draft(address: String, range: String = "") = MeshNetworkDraft(
        name = "office", secret = "k", peers = "203.0.113.10", address = address, forwardSecrecy = false, range = range,
    )

    @Test
    fun aBlankAddressWithARangeJoinsWithAnAutomaticAddress() = runTest(main) {
        val mesh = MeshViewModel(Core(transport, main))
        val form = draft(address = "", range = "10.88.0.0/24")
        mesh.planAddress(form)
        advanceUntilIdle()
        // The shared view is asked with the chosen mode (standard is the opposite of forward secrecy).
        assertEquals(true, asked.single().getValue("standard").jsonPrimitive.boolean)
        assertTrue(checkNotNull(mesh.state.value.addPlan).matches(form))
        mesh.addNetwork(form)
        advanceUntilIdle()
        val node = saved.single().getValue("node").jsonObject
        assertNull(node["address"])
        assertEquals("10.88.0.0/24", node.getValue("auto_network").jsonPrimitive.content)
        assertEquals(true, saved.single().getValue("dns").jsonObject.getValue("enabled").jsonPrimitive.boolean)
    }

    @Test
    fun anAnswerForOtherFieldsOrNoAnswerSavesNothing() = runTest(main) {
        val mesh = MeshViewModel(Core(transport, main))
        mesh.addNetwork(draft(address = ""))
        advanceUntilIdle()
        assertTrue(saved.isEmpty())
        mesh.planAddress(draft(address = ""))
        advanceUntilIdle()
        // The user typed a fixed address after the answer: it is not the answer for these fields.
        assertNotNull(mesh.state.value.addPlan)
        mesh.addNetwork(draft(address = "192.0.2.5/24"))
        advanceUntilIdle()
        assertTrue(saved.isEmpty())
        mesh.planAddress(draft(address = "192.0.2.5/24"))
        advanceUntilIdle()
        mesh.addNetwork(draft(address = "192.0.2.5/24").copy(dns = false))
        advanceUntilIdle()
        val config = saved.single()
        assertEquals("192.0.2.5/24", config.getValue("node").jsonObject.getValue("address").jsonPrimitive.content)
        assertEquals(false, config.getValue("dns").jsonObject.getValue("enabled").jsonPrimitive.boolean)
    }

    @Test
    fun everyReasonOfTheBannerHasASentenceAndAnUnknownOneHasNone() {
        for (id in listOf(
            "need_range", "ambiguous_range", "exhausted", "initial_sync", "conflict", "save_failed", "unavailable",
        )) {
            assertNotNull(id, acquireReason("mesh.acquire.$id"))
        }
        assertNull(acquireReason("mesh.acquire.later"))
    }

    @Test
    fun aReadFormWithoutAnEncryptionModeNamesTheMissingMode() {
        val read = MeshAddressPlan(mode = "fixed", address = "192.0.2.5/24", autoAddress = true)
        val form = draft(address = "192.0.2.5/24").copy(forwardSecrecy = null)
        // The add page shows this reason under the form; the property without a plan never reports it.
        assertEquals(MeshNetworkDraft.Problem.EncryptionMissing, form.problem(read))
        assertNull(form.problem)
        assertNull(form.copy(forwardSecrecy = false).problem(read))
    }

    @Test
    fun aFailedQuestionIsAnsweredWithAReasonAndTheNextChangeAsksAgain() = runTest(main) {
        val mesh = MeshViewModel(Core(CoreTransport { _, _ -> """{"error":"unavailable"}""" }, main))
        val form = draft(address = "192.0.2.5/24")
        mesh.planAddress(form)
        advanceUntilIdle()
        val answer = checkNotNull(mesh.state.value.addPlan)
        assertTrue(answer.matches(form))
        assertEquals(MeshNetworkDraft.Problem.AddressUnreadable, form.problem(answer.plan))
        mesh.addNetwork(form)
        advanceUntilIdle()
        assertTrue(saved.isEmpty())
    }
}

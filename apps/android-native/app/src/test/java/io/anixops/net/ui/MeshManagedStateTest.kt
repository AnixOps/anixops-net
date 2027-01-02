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
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File

/** 受管接入: every state of the shared layer's samples is read and worded, and any error hides the entry. */
@OptIn(ExperimentalCoroutinesApi::class)
class MeshManagedStateTest {
    private val main = StandardTestDispatcher()

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun samples(): JsonArray {
        val file = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "crates/client-view/fixtures/mesh_managed.json") }
            .first { it.isFile }
        return Envelope.json.parseToJsonElement(file.readText()).jsonArray
    }

    @Test
    fun everyStateOfTheSharedSamplesIsReadAndWorded() = runTest(main) {
        for (sample in samples()) {
            val answer = sample.jsonObject.getValue("answer").jsonObject
            val transport = CoreTransport { command, _ ->
                if (command == "view.mesh_managed") """{"ok":$answer}""" else """{"ok":{"ok":true}}"""
            }
            val mesh = MeshViewModel(Core(transport, main))
            mesh.refreshManaged()
            val shown = mesh.state.value.managed
            if (answer.getValue("visible").jsonPrimitive.content == "false") {
                assertNull(shown)
                continue
            }
            val view = shown!!
            val keys = listOfNotNull(view.status, view.failure) + view.notices +
                view.networks.flatMap { it.lines + it.peers.map { peer -> peer.path } }
            for (key in keys) assertTrue("no wording for $key", key in MeshManagedTexts)
        }
    }

    @Test
    fun anErrorHidesTheEntryAndARefusalKeepsItsCode() = runTest(main) {
        val failing = MeshViewModel(Core(CoreTransport { _, _ -> """{"error":"unavailable"}""" }, main))
        failing.refreshManaged()
        assertNull(failing.state.value.managed)
        val refusing = CoreTransport { command, _ ->
            if (command == "mesh_device_enroll") {
                """{"ok":{"ok":false,"error":{"code":"credential"}}}"""
            } else {
                """{"error":"unavailable"}"""
            }
        }
        val mesh = MeshViewModel(Core(refusing, main))
        mesh.enrollManaged("https://panel.example", "mse_x")
        advanceUntilIdle()
        assertEquals("credential", mesh.state.value.managedRefusal)
    }
}

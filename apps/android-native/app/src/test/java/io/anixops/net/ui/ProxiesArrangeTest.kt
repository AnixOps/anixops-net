package io.anixops.net.ui

import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.NodeSort
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The proxies page filters by protocol and orders the nodes without asking the client again; it imports pasted text and checks the config. */
@OptIn(ExperimentalCoroutinesApi::class)
class ProxiesArrangeTest {
    private val scheduler = TestCoroutineScheduler()
    private val main = StandardTestDispatcher(scheduler)

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private class Client : CoreTransport {
        val calls = mutableListOf<Pair<String, String>>()
        var reads = 0

        override fun invoke(command: String, args: String): String {
            calls += command to args
            return when (command) {
                "list_subscriptions" -> """{"ok":[]}"""
                "subscriptions" -> """{"ok":{"subscriptions":[]}}"""
                "list_nodes" -> """{"ok":[]}"""
                "view.proxies" -> {
                    reads += 1
                    """{"ok":{"total":3,"shown":3,"sections":[{"group":"Panel","source":"s1","nodes":[
                        {"id":"a","label":"Zeta","protocol":"VLESS","delay":{"ms":80,"tone":"fast"}},
                        {"id":"b","label":"Alpha","protocol":"Trojan","delay":{"ms":20,"tone":"fast"}},
                        {"id":"c","label":"Mid","protocol":"VLESS"}]}]}}"""
                }
                "import_subscription_text" -> """{"ok":{"message":"Imported"}}"""
                "check_profile_runtime" -> """{"ok":{"message":"3 of 3 nodes can run"}}"""
                else -> """{"error":"unexpected $command"}"""
            }
        }
    }

    private fun ids(model: ProxiesViewModel) =
        model.state.value.page.view.sections.flatMap { section -> section.nodes.map { it.id } }

    @Test
    fun theProtocolAndTheOrderApplyToTheNodesAlreadyRead() = runTest(main) {
        val client = Client()
        val model = ProxiesViewModel(Core(client, main))
        model.search("")
        advanceUntilIdle()
        assertEquals(listOf("a", "b", "c"), ids(model))
        assertEquals(listOf("Trojan", "VLESS"), model.state.value.protocols)
        val reads = client.reads

        model.setProtocol("VLESS")
        assertEquals(listOf("a", "c"), ids(model))
        assertEquals(2, model.state.value.page.view.shown)
        model.setSort(NodeSort.Latency)
        assertEquals(listOf("a", "c"), ids(model))
        model.setProtocol(null)
        assertEquals(listOf("b", "a", "c"), ids(model))
        model.setSort(NodeSort.Name)
        assertEquals(listOf("b", "c", "a"), ids(model))
        // Changing them reads nothing again.
        assertEquals(reads, client.reads)
    }

    @Test
    fun aProtocolNoNodeUsesAnyMoreNoLongerFilters() = runTest(main) {
        val model = ProxiesViewModel(Core(Client(), main))
        model.setProtocol("Hysteria2")
        model.search("")
        advanceUntilIdle()
        assertNull(model.state.value.protocol)
        assertEquals(listOf("a", "b", "c"), ids(model))
    }

    @Test
    fun pastedTextIsSentAsItIsWithItsName() = runTest(main) {
        val client = Client()
        val model = ProxiesViewModel(Core(client, main))
        model.importSubscriptionText(" Pasted ", "\nvless://x@h:443#a\n")
        advanceUntilIdle()
        val sent = client.calls.single { it.first == "import_subscription_text" }.second
        val args = Json.parseToJsonElement(sent).jsonObject
        assertEquals("Pasted", args.getValue("name").jsonPrimitive.content)
        assertEquals("vless://x@h:443#a", args.getValue("content").jsonPrimitive.content)
    }

    @Test
    fun theConfigCheckAsksTheClient() = runTest(main) {
        val client = Client()
        val model = ProxiesViewModel(Core(client, main))
        var said: ProxiesEvent? = null
        val collecting = launch { said = model.events.first() }
        model.checkProfile()
        advanceUntilIdle()
        collecting.join()
        assertEquals(ProxiesEvent.Message("3 of 3 nodes can run"), said)
        assertTrue(client.calls.any { it.first == "check_profile_runtime" })
    }
}

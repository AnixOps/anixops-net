package io.anixops.net.core

import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The commands about paired computers, and their answers as `crates/client-core` writes them. */
class PhoneTest {
    private val calls = mutableListOf<Pair<String, String>>()

    private val transport = CoreTransport { command, args ->
        calls += command to args
        when (command) {
            "phone_mcp_status" -> """{"ok":{"enabled":true,"listening":false,"port":null,
                "computers":[{"id":"abc","name":"laptop"}],"access":{"read":true,"act":false,"content":"headers"},
                "pending":null,"error":null}}"""
            "phone_mcp_pair" -> """{"ok":{"id":"def","name":"desk"}}"""
            "agent_access_log" -> """{"ok":[{"at_ms":5,"call":"connect","outcome":"no_answer",
                "computer":"laptop","computer_id":"abc"},{"at_ms":6,"call":"status","outcome":"allowed"}]}"""
            "set_agent_access" -> """{"ok":{"read":true,"act":true,"content":"summary"}}"""
            else -> """{"ok":null}"""
        }
    }

    @Test
    fun theStatusAndTheLogDecode() = runTest {
        val core = Core(transport, StandardTestDispatcher(testScheduler))
        val status = core.phoneMcpStatus()
        assertEquals(listOf(PairedComputer("abc", "laptop")), status.computers)
        assertEquals(AgentAccess(read = true, act = false, content = "headers"), status.access)
        assertNull(status.pending)
        val log = core.agentAccessLog()
        assertEquals(AgentAccessEntry(5, "connect", "no_answer", "laptop", "abc"), log[0])
        assertNull(log[1].computer)
    }

    @Test
    fun theCommandsCarryTheClientsArguments() = runTest {
        val core = Core(transport, StandardTestDispatcher(testScheduler))
        assertEquals(PairedComputer("def", "desk"), core.pairComputer("anxpair1:x", "Pixel"))
        core.setAgentAccess(AgentAccess(read = true, act = true))
        core.clearAgentAccessLog()
        assertEquals(
            listOf(
                "phone_mcp_pair" to """{"code":"anxpair1:x","name":"Pixel"}""",
                "set_agent_access" to """{"read":true,"act":true,"content":"summary"}""",
                "clear_agent_access_log" to "{}",
            ),
            calls,
        )
    }
}

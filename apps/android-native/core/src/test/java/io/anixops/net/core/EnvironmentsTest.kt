package io.anixops.net.core

import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class EnvironmentsTest {
    /** Answers by command, recording what each was asked. */
    private class Answers(private val answer: (String) -> String) : CoreTransport {
        val calls = mutableListOf<String>()

        override fun invoke(command: String, args: String): String {
            calls += command
            return answer(command)
        }
    }

    private val created = """{"ok":{"message":"saved","params":{"id":"e9"}}}"""

    @Test
    fun aConnectionSentToANewEnvironmentPutsItInUse() = runTest {
        val transport = Answers { created }
        Core(transport, StandardTestDispatcher(testScheduler))
            .redirectConnection(null, "test", null, RedirectDraft(source = "a.example", target = "10.0.0.5"))
        assertEquals(
            listOf("create_redirect_environment", "add_redirect_environment_entry", "activate_redirect_environment"),
            transport.calls,
        )
    }

    @Test
    fun aRefusedEntryRemovesTheEnvironmentMadeForIt() {
        val transport = Answers { command ->
            if (command == "add_redirect_environment_entry") """{"error":"refused"}""" else created
        }
        assertThrows(CoreException::class.java) {
            runTest {
                Core(transport, StandardTestDispatcher(testScheduler))
                    .redirectConnection(null, "test", null, RedirectDraft(source = "a.example", target = "bad target"))
            }
        }
        assertEquals("delete_redirect_environment", transport.calls.last())
    }
}

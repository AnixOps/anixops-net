package io.anixops.net.ui

import io.anixops.net.R
import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.core.PairedComputer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test

/** 外部工具访问: a scanned code names the computer first, and only the user's confirmation pairs it. */
@OptIn(ExperimentalCoroutinesApi::class)
class ComputerAccessStateTest {
    private val main = StandardTestDispatcher()

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private val commands = mutableListOf<String>()

    private val transport = CoreTransport { command, _ ->
        commands += command
        when (command) {
            "phone_mcp_pair" -> """{"ok":{"id":"abc","name":"laptop"}}"""
            "phone_mcp_confirm_pair" -> """{"ok":{"enabled":false,"computers":[{"id":"abc","name":"laptop"}]}}"""
            else -> """{"error":"unavailable"}"""
        }
    }

    @Test
    fun anotherQrCodeIsNotSentToTheClient() = runTest(main) {
        val access = ComputerAccessViewModel(Core(transport, main))
        access.pair("https://example.com/subscription", "Pixel")
        advanceUntilIdle()
        assertEquals(emptyList<String>(), commands)
        assertEquals(SettingsEvent.Resource(R.string.computer_not_a_code), access.events.first())
    }

    @Test
    fun aComputerIsPairedOnlyAfterItIsConfirmed() = runTest(main) {
        val access = ComputerAccessViewModel(Core(transport, main))
        access.pair("anxpair1:code", "Pixel")
        advanceUntilIdle()
        val computer = PairedComputer("abc", "laptop")
        assertEquals(computer, access.state.value.status?.pending)
        assertEquals(listOf("phone_mcp_pair"), commands)
        access.confirm(computer)
        advanceUntilIdle()
        assertNull(access.state.value.status?.pending)
        assertEquals(listOf(computer), access.state.value.status?.computers)
    }
}

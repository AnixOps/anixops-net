package io.anixops.net.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.anixops.net.R
import io.anixops.net.core.AgentAccess
import io.anixops.net.core.AgentAccessEntry
import io.anixops.net.core.Core
import io.anixops.net.core.CoreException
import io.anixops.net.core.PairedComputer
import io.anixops.net.core.PhoneMcpStatus
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** 外部工具访问: what the client says, read while the page shows; [status] and [log] are null until read. */
data class ComputerAccessState(
    val status: PhoneMcpStatus? = null,
    /** Oldest first, as the client keeps it. */
    val log: List<AgentAccessEntry>? = null,
    /** A switch or a removal is being saved. */
    val busy: Boolean = false,
    /** A scanned code's computer is being called, which may take a while. */
    val connecting: Boolean = false,
)

class ComputerAccessViewModel(private val core: Core) : ViewModel() {
    private val _state = MutableStateFlow(ComputerAccessState())
    val state: StateFlow<ComputerAccessState> = _state.asStateFlow()

    private val _events = Channel<SettingsEvent>(Channel.BUFFERED)
    val events: Flow<SettingsEvent> = _events.receiveAsFlow()

    /** Counts the changes made here, so that a read that began before one does not put the old state back. */
    private var changes = 0

    /** Reads the page every [POLL_MILLIS] until cancelled: a computer's requests add to the log meanwhile. */
    suspend fun poll() {
        var reported = false
        while (true) {
            try {
                read()
                reported = false
            } catch (error: CoreException) {
                if (!reported) _events.send(SettingsEvent.Message(error.message.orEmpty()))
                reported = true
            }
            delay(POLL_MILLIS)
        }
    }

    fun setEnabled(enabled: Boolean) = change {
        val status = core.setPhoneMcpEnabled(enabled)
        _state.update { it.copy(status = status) }
        null
    }

    /** Saves the three settings together; the client turns actions off with reading. */
    fun setAccess(access: AgentAccess) = change {
        val saved = core.setAgentAccess(access)
        _state.update { it.copy(status = it.status?.copy(access = saved)) }
        null
    }

    /** Calls the computer of a scanned [code]; the answer waits for [confirm]. */
    fun pair(code: String, phoneName: String) {
        if (_state.value.connecting) return
        val text = code.trim()
        if (!text.startsWith(CODE_PREFIX)) {
            viewModelScope.launch { _events.send(SettingsEvent.Resource(R.string.computer_not_a_code)) }
            return
        }
        _state.update { it.copy(connecting = true) }
        viewModelScope.launch {
            try {
                val computer = core.pairComputer(text, phoneName)
                changes += 1
                _state.update { it.copy(status = (it.status ?: PhoneMcpStatus()).copy(pending = computer)) }
            } catch (error: CoreException) {
                _events.send(SettingsEvent.Message(error.message.orEmpty()))
            } finally {
                _state.update { it.copy(connecting = false) }
            }
        }
    }

    fun confirm(computer: PairedComputer) = change {
        val status = core.confirmComputer(computer.id)
        _state.update { it.copy(status = status) }
        // The new computer shows in the list, so there is nothing to announce.
        null
    }

    fun cancelPairing() = change {
        val status = core.cancelPairing()
        _state.update { it.copy(status = status) }
        null
    }

    fun remove(computer: PairedComputer) = change {
        val status = core.removeComputer(computer.id)
        _state.update { it.copy(status = status) }
        SettingsEvent.Resource(R.string.computer_removed)
    }

    fun clearLog() = change {
        core.clearAgentAccessLog()
        _state.update { it.copy(log = emptyList()) }
        SettingsEvent.Resource(R.string.computer_log_cleared)
    }

    private suspend fun read() {
        val before = changes
        val status = core.phoneMcpStatus()
        val log = core.agentAccessLog()
        if (before == changes) _state.update { it.copy(status = status, log = log) }
    }

    /** One change at a time; after a refusal the page is read again, as a part of the change may hold. */
    private fun change(command: suspend () -> SettingsEvent?) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            try {
                changes += 1
                command()?.let { _events.send(it) }
            } catch (error: CoreException) {
                _events.send(SettingsEvent.Message(error.message.orEmpty()))
                try {
                    read()
                } catch (again: CoreException) {
                    // The poll reads it later.
                }
            } finally {
                changes += 1
                _state.update { it.copy(busy = false) }
            }
        }
    }

    private companion object {
        const val POLL_MILLIS = 2_000L

        /** The start of every pairing code (`client_mcp::link`). */
        const val CODE_PREFIX = "anxpair1:"
    }
}

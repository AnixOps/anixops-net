package io.anixops.net.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** AI tools on a paired computer (docs/mcp-mobile.md): the answers of the `phone_mcp_*` and `agent_access*` commands. */

/** A computer the phone paired with, or waits to be confirmed; [id] is its certificate's fingerprint. */
@Serializable
data class PairedComputer(val id: String, val name: String)

/** What AI tools may do. [act] only together with [read]; [content] is `summary`, `headers` or `bodies`. */
@Serializable
data class AgentAccess(val read: Boolean = false, val act: Boolean = false, val content: String = "summary")

@Serializable
data class PhoneMcpStatus(
    /** The user's switch: computers are answered while it is on. */
    val enabled: Boolean = false,
    /** The port is open now: the switch is on, a computer is paired and the client is connected. */
    val listening: Boolean = false,
    val port: Int? = null,
    val computers: List<PairedComputer> = emptyList(),
    val access: AgentAccess = AgentAccess(),
    /** A computer that answered a scanned code and waits for the user's confirmation. */
    val pending: PairedComputer? = null,
    /** Why the phone does not listen although it should. */
    val error: String? = null,
)

/** One request of a computer and what came of it; [outcome] is `allowed`, `granted`, `denied`, `no_answer` or `refused`. */
@Serializable
data class AgentAccessEntry(
    @SerialName("at_ms") val atMillis: Long,
    val call: String,
    val outcome: String,
    val computer: String? = null,
    @SerialName("computer_id") val computerId: String? = null,
)

package io.anixops.net.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/**
 * What the shared view (`view.address_plan`) reads out of the address and range fields: a blank address is the
 * automatic one only when the kernel accepts it ([autoAddress]); otherwise it is `address_missing`. [hintId] names the
 * sentence under the address field, [problem] is the shared problem code, or null.
 */
@Serializable
data class MeshAddressPlan(
    val mode: String = "fixed",
    val address: String? = null,
    val range: String? = null,
    val problem: String? = null,
    val hintId: String? = null,
    val autoAddress: Boolean = false,
)

/** The 「正在取得虚拟地址」 banner (`view.address_acquiring`): [reasonId] is null for an unknown reason. */
@Serializable
data class MeshAcquiring(
    val id: String,
    val reasonId: String? = null,
    /** `network_settings` when the user must set the range, else null. */
    val action: String? = null,
)

/** The shared view's comparison and peer validation for 编辑网络, with the plan of its address and range fields. */
@Serializable
data class MeshNetworkReview(
    val changed: Boolean,
    val fields: List<String>,
    val invalidPeer: String? = null,
    val invalidAddress: Boolean = false,
    val invalidListen: Boolean = false,
    val peers: JsonArray? = null,
    /** The answer of `view.address_plan` for the draft; not part of `view.mesh_form`. */
    val plan: MeshAddressPlan? = null,
) {
    fun problem(draft: MeshNetworkDraft): MeshNetworkDraft.Problem? = when {
        invalidPeer != null -> MeshNetworkDraft.Problem.Peer(invalidPeer)
        peers.isNullOrEmpty() -> MeshNetworkDraft.Problem.Peers
        plan?.problem != null -> MeshNetworkDraft.Problem.of(plan.problem)
        plan == null && invalidAddress -> MeshNetworkDraft.Problem.Address
        plan == null -> MeshNetworkDraft.Problem.AddressPending
        draft.forwardSecrecy == null -> MeshNetworkDraft.Problem.EncryptionMissing
        else -> null
    }
}

/** A saved 组网 network as the backend lists it (`mesh_networks`): never its secret. */
@Serializable
data class MeshSavedNetwork(
    val name: String,
    val joined: Boolean,
    /** `forward_secrecy`, `standard` or `none`. */
    val security: String,
    val peers: Int = 0,
    val address: String? = null,
)

/**
 * What the 添加网络 form holds (docs/mesh-ui.md, 添加网络): name, secret, peers, virtual address and encryption. The
 * region is assigned by the network. The phone is an access node: no listening port, no relay, no advertised
 * subnets. The same rules as the Apple form (`MeshNetworkDraft`).
 */
data class MeshNetworkDraft(
    val name: String = "",
    val secret: String = "",
    /** One peer per line: `host:port`, `[v6]:port` or `host`, optionally with `tcp://` or `udp://` in front. */
    val peers: String = "",
    /**
     * The IPv4 virtual address with its prefix, such as `192.0.2.5/24`. Blank means the kernel assigns one, when it
     * accepts that (`MeshAddressPlan.autoAddress`); otherwise a blank address is `address_missing`. Read only by the
     * shared view (`view.address_plan`).
     */
    val address: String = "",
    /**
     * The encryption mode: true is forward secrecy, false the older mode of a network in migration (still encrypted).
     * Null until the user chooses: nothing is preselected, detected or assumed, and the form is not valid without it.
     */
    val forwardSecrecy: Boolean? = null,
    /**
     * The saved listening port of the network being edited, kept as the shared form gave it and never shown (the
     * phone is an access node). It is sent back to the shared review unchanged, so a saved port is neither dropped
     * nor rewritten. Empty for a new network.
     */
    val listen: String = "",
    /** The range of an automatic address (`node.auto_network`); only with a blank address. */
    val range: String = "",
    /** Whether the network resolves internal domain names; a network added here starts with it on. */
    val dns: Boolean = true,
    /** Whether the kernel took a blank address when the saved network was read (the edit form's answer). */
    val autoAddress: Boolean = false,
) {
    sealed interface Problem {
        data object Name : Problem
        data object Secret : Problem
        data object Peers : Problem
        data class Peer(val line: String) : Problem
        /** The address is empty and the kernel does not assign one. */
        data object AddressMissing : Problem
        data object Address : Problem
        data object Range : Problem
        data object RangeWithAddress : Problem
        /** A blank address with forward secrecy: only the standard mode is assigned an address. */
        data object AutoNeedsStandard : Problem
        /** The shared view has not read the address and range yet. */
        data object AddressPending : Problem
        /** The shared view could not be asked; the form cannot be joined until the next answer. */
        data object AddressUnreadable : Problem
        /** No encryption mode is chosen. */
        data object EncryptionMissing : Problem

        companion object {
            /** The problem a shared plan code (`view.address_plan`) stands for. */
            /** The plan code of a question the shared view could not answer; it is made here, not by the shared view. */
            const val UNREADABLE = "unreadable"

            fun of(code: String?): Problem = when (code) {
                "address_missing" -> AddressMissing
                "range" -> Range
                "range_with_address" -> RangeWithAddress
                "auto_needs_standard" -> AutoNeedsStandard
                UNREADABLE -> AddressUnreadable
                else -> Address
            }
        }
    }

    data class Peer(val server: String, val port: Int, val transport: String)

    private val peerLines: List<String>
        get() = peers.lines().map { it.trim() }.filter { it.isNotEmpty() }

    /**
     * The first thing wrong with the fields the form checks itself; the address and range are read by the shared view
     * ([problem] with a plan).
     */
    val problem: Problem?
        get() {
            val name = name.trim()
            if (name.isEmpty() || name.codePointCount(0, name.length) > 64 || name.contains('/') ||
                name.any { it == '\n' || it == '\r' }
            ) {
                return Problem.Name
            }
            if (secret.isEmpty()) return Problem.Secret
            val lines = peerLines
            if (lines.isEmpty()) return Problem.Peers
            lines.firstOrNull { peer(it) == null }?.let { return Problem.Peer(it) }
            return null
        }

    /** [problem], then the problem of the address and range as the shared view [plan] reads them, then the mode. */
    fun problem(plan: MeshAddressPlan?): Problem? {
        problem?.let { return it }
        if (plan == null) return Problem.AddressPending
        plan.problem?.let { return Problem.of(it) }
        return if (forwardSecrecy == null) Problem.EncryptionMissing else null
    }

    /** The trimmed name the network is saved under. */
    val networkName: String get() = name.trim()

    /**
     * `save_mesh_network`'s `config`, secret included; null while [problem] is not null. An automatic address writes
     * no `node.address`, only the range beside it (`node.auto_network`), when there is one.
     */
    fun config(plan: MeshAddressPlan?): JsonObject? {
        if (problem(plan) != null || plan == null) return null
        val forwardSecrecy = forwardSecrecy ?: return null
        return buildJsonObject {
            put("config_version", 1)
            putJsonObject("network") {
                put("name", networkName)
                put("secret", secret)
                put("kind", if (forwardSecrecy) "managed" else "legacy")
                put("secure_mode", forwardSecrecy)
            }
            putJsonObject("node") {
                put("role", "access")
                plan.address?.let { put("address", it) }
                plan.range?.let { put("auto_network", it) }
            }
            putJsonObject("dns") { put("enabled", dns) }
            putJsonArray("peers") {
                peerLines.mapNotNull(::peer).forEach { peer ->
                    addJsonObject {
                        put("server", peer.server)
                        put("port", peer.port)
                        put("transport", peer.transport)
                    }
                }
            }
        }
    }

    companion object {
        /** The default listening port of mesh members. */
        const val DEFAULT_PORT = 11010

        /** A peer line: `[tcp://|udp://]host[:port]`, with IPv6 hosts in brackets. */
        fun peer(line: String): Peer? {
            var rest = line.trim()
            var transport = "tcp"
            for (scheme in listOf("tcp", "udp")) {
                if (rest.lowercase().startsWith("$scheme://")) {
                    transport = scheme
                    rest = rest.substring(scheme.length + 3)
                }
            }
            var port = DEFAULT_PORT
            val host: String
            if (rest.startsWith("[")) {
                val close = rest.indexOf(']')
                if (close < 0) return null
                host = rest.substring(1, close)
                val after = rest.substring(close + 1)
                if (after.isNotEmpty()) {
                    if (!after.startsWith(":")) return null
                    port = validPort(after.substring(1)) ?: return null
                }
                if (!isIpv6(host)) return null
            } else {
                val parts = rest.split(":")
                if (parts.size > 2 || parts[0].isEmpty()) return null
                host = parts[0]
                if (parts.size == 2) port = validPort(parts[1]) ?: return null
                if (!host.all { it.isAsciiLetterOrDigit() || it == '.' || it == '-' }) return null
            }
            return Peer(host, port, transport)
        }

        private fun validPort(text: String): Int? =
            text.takeIf { it.isNotEmpty() && it.all(Char::isDigit) && it.length <= 5 }
                ?.toInt()?.takeIf { it in 1..65535 }

        private fun Char.isAsciiLetterOrDigit() = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9'

        internal fun isIpv4(text: String): Boolean {
            val parts = text.split(".")
            return parts.size == 4 && parts.all { part ->
                part.isNotEmpty() && part.length <= 3 && part.all(Char::isDigit) && part.toInt() <= 255 &&
                    (part.length == 1 || part[0] != '0')
            }
        }

        internal fun isIpv6(text: String): Boolean {
            if (text.isEmpty() || !text.contains(':')) return false
            val double = text.indexOf("::")
            if (double >= 0 && text.indexOf("::", double + 1) >= 0) return false
            val groups = text.split(":")
            var count = 0
            for ((index, group) in groups.withIndex()) {
                if (group.isEmpty()) continue
                if (index == groups.lastIndex && group.contains('.')) {
                    if (!isIpv4(group)) return false
                    count += 2
                    continue
                }
                if (group.length > 4 || !group.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }) return false
                count += 1
            }
            return if (double >= 0) count < 8 else count == 8 && groups.none { it.isEmpty() }
        }
    }
}

package io.anixops.net.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

/**
 * What the status snapshot says of this device's attempt to reach a member directly (`members[].direct`, kernel 0.5
 * and later) and of this device's NAT (`self.nat.type`). The same rules as the Windows, Linux and Apple windows
 * (docs/mesh-ui.md, 直连与中转); the app chooses the words from [Word], [Reason] and [Nat].
 */
data class MeshDirect(val state: String, val reason: String?, val failures: Long, val method: String?) {
    /** The state in words: one case per sentence of the shared catalogue. */
    sealed interface Word {
        data object Connected : Word
        data object ConnectedListener : Word
        data object ConnectedPunch : Word
        data object Trying : Word

        /** Waiting to retry after [failures] failures in a row (at least 1). */
        data class Backoff(val failures: Long) : Word
        data object BackoffWait : Word
        data object Disabled : Word
        data object NotAttempted : Word
    }

    /**
     * The reasons that have a sentence. Any other one (`all_candidates_failed`, `rpc_failed`, `connection_ended`)
     * says nothing a person can act on, so the row is left out.
     */
    enum class Reason(val code: String) {
        PeerDisableP2p("peer_disable_p2p"),
        SymmetricNat("symmetric_nat"),
        PunchFailed("punch_failed"),
        NoCandidates("no_candidates"),
        NatUnknown("nat_unknown"),
        OnDemandIdle("on_demand_idle"),
    }

    /** `self.nat.type`. */
    enum class Nat(val code: String) { Open("open"), Cone("cone"), Symmetric("symmetric"), Unknown("unknown") }

    /** The state in words; null for a state this version does not know. */
    val word: Word?
        get() = when (state) {
            "connected" -> when (method) {
                "listener" -> Word.ConnectedListener
                "punch" -> Word.ConnectedPunch
                else -> Word.Connected
            }
            "trying" -> Word.Trying
            "backoff" -> if (failures > 0) Word.Backoff(failures) else Word.BackoffWait
            "disabled" -> Word.Disabled
            "not_attempted" -> Word.NotAttempted
            else -> null
        }

    /** The reason, only where one is shown: a waiting or refused state, with a reason that has a sentence. */
    val shownReason: Reason?
        get() = if (state in setOf("backoff", "disabled", "not_attempted")) Reason.entries.firstOrNull { it.code == reason } else null

    companion object {
        /**
         * The `direct` object of a member; null when the member has none (an older kernel, or a member not recorded
         * yet), it is not an object, or it has no state.
         */
        fun read(member: JsonElement?): MeshDirect? {
            val direct = (member as? JsonObject)?.get("direct") as? JsonObject ?: return null
            val state = text(direct, "state") ?: return null
            val failures = (direct["failures"] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull ?: 0L
            return MeshDirect(state, text(direct, "reason"), maxOf(0L, failures), text(direct, "method"))
        }

        /** The member of the snapshot with this id, or null. */
        fun member(status: JsonElement, id: String): JsonObject? =
            ((status as? JsonObject)?.get("members") as? JsonArray)
                ?.firstNotNullOfOrNull { (it as? JsonObject)?.takeIf { member -> text(member, "id") == id } }

        /** This device's NAT type from the snapshot's `self`; null for none or an unknown one. */
        fun nat(status: JsonElement): Nat? {
            val own = (status as? JsonObject)?.get("self") as? JsonObject ?: return null
            val type = text((own["nat"] as? JsonObject) ?: return null, "type") ?: return null
            return Nat.entries.firstOrNull { it.code == type }
        }

        private fun text(obj: JsonObject, name: String): String? =
            (obj[name] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull?.takeIf { it.isNotEmpty() }
    }
}

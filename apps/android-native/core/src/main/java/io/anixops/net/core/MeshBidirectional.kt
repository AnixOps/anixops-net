package io.anixops.net.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// `view.mesh_bidirectional` (crates/client-view/src/mesh/bidirectional.rs, docs/architecture/mesh-client.md,
// 双向路径与双向途经点): the state words, reasons and consequences of the bidirectional custom paths, and the waypoint
// owner's setting. Words arrive as catalogue keys with the member's name to fill in; the screens map them to strings.

/** A sentence of the shared layer: its catalogue [key] (null where the reason has no sentence) and the member to fill in. */
@Serializable
data class MeshWord(val key: String? = null, val member: String? = null)

/** What one gateway's destinations came to: the counts and one line per kind of problem. */
@Serializable
data class MeshDestination(
    val gateway: String? = null,
    val active: Long = 0,
    val fallback: Long = 0,
    val problems: List<MeshDestinationProblem> = emptyList(),
)

@Serializable
data class MeshDestinationProblem(
    val key: String? = null,
    val member: String? = null,
    /** The key of 「双向不可用」. */
    val state: String = "mesh.path.bidirectional_fallback",
    /** The key of what becomes of new connections. */
    val consequence: String = "mesh.path.bidirectional_default",
    val count: Long = 0,
)

/** One path that is configured bidirectional, joined to the path rows by [id]. */
@Serializable
data class MeshBidirectionalRow(
    val id: String = "",
    val state: String = "unknown",
    /** The state word's key; 「状态未知」 for a state this client does not know. */
    val stateKey: String = "mesh.path.state_unknown",
    /** `good`, `warning` or `neutral`. */
    val tone: String = "neutral",
    val problem: MeshWord? = null,
    /** The key of what becomes of new connections (a fallen-back path only). */
    val consequence: String? = null,
    val destinations: List<MeshDestination> = emptyList(),
    /** The key of 「尚未确认目的」 (scoped or mixed without tracked destinations). */
    val untracked: String? = null,
    /** The key of 「当前内核不支持双向路径」: the engine cannot edit the path; it is kept and shown. */
    val locked: String? = null,
    /** The keys of the explanations of the path's detail: source, bridge, reply, MTU. */
    val notes: List<String> = emptyList(),
)

/** A grant: the verified member's key, `peer` (one member address) or `subnet`, the target, and the member's name when it is there. */
@Serializable
data class MeshGrant(
    val memberKey: String = "",
    val kind: String = "subnet",
    val target: String = "",
    val name: String? = null,
)

/** A member with a verified key: the only kind a grant can name. */
@Serializable
data class MeshGrantMember(
    val id: String = "",
    val name: String = "",
    val key: String? = null,
    val address: String? = null,
)

/** The waypoint owner's setting 「作为双向途经点」. */
@Serializable
data class MeshWaypoint(
    /** The network runs and this device is a full node. */
    val offered: Boolean = false,
    val canEdit: Boolean = false,
    /** `managed` or `not_saved` when the setting is read-only for that reason. */
    val note: String? = null,
    val enabled: Boolean = false,
    /** The first unmet prerequisite for turning it on: `not_full`, `not_secure`, `relay_off`, `forward_off`. */
    val blocker: String? = null,
    val grants: List<MeshGrant> = emptyList(),
    val members: List<MeshGrantMember> = emptyList(),
    val unverified: Int = 0,
) {
    /** The switch can be pressed: it can be edited, and it is on or may be turned on. */
    val canSwitch: Boolean get() = canEdit && (enabled || blocker == null)

    /** The catalogue key of the sentence under the switch: why it is read-only, what it lacks, or what it does. */
    val sentenceKey: String
        get() = when {
            note != null -> "mesh.waypoint.$note"
            blocker != null && !enabled -> "mesh.waypoint.blocker_$blocker"
            else -> "mesh.waypoint.note"
        }
}

@Serializable
data class MeshBidirectional(
    /** The add and edit path forms offer 「双向」. */
    val canEdit: Boolean = false,
    val canSetWaypoint: Boolean = false,
    val rows: List<MeshBidirectionalRow> = emptyList(),
    /** The target asked about holds an external network behind a bridge. */
    val bridge: Boolean = false,
    val waypoint: MeshWaypoint = MeshWaypoint(),
) {
    fun row(id: String): MeshBidirectionalRow? = rows.firstOrNull { it.id == id }

    /** The setting is drawn: offered, and either the engine takes it or a note says why it is read-only. */
    val waypointShown: Boolean get() = waypoint.offered && (canSetWaypoint || waypoint.note != null)
}

/** The waypoint setting as `mesh_set_bidirectional_waypoint` replaces it, and the edits of its grant list. */
object MeshWaypointEdit {
    /** The grants show this many rows until the person asks for all of them (N26). */
    const val GRANTS_FOLDED = 5

    /** The whole setting: `{ enabled, grants: [{ member_key, to_peer | to_subnet }] }`. */
    fun setting(enabled: Boolean, grants: List<MeshGrant>): JsonObject = buildJsonObject {
        put("enabled", enabled)
        put(
            "grants",
            JsonArray(
                grants.map { grant ->
                    buildJsonObject {
                        put("member_key", grant.memberKey)
                        put(if (grant.kind == "peer") "to_peer" else "to_subnet", grant.target)
                    }
                },
            ),
        )
    }

    /**
     * The grant of the dialog: the chosen member and the typed target, a subnet when it has a prefix length and one
     * member address otherwise. Null for no member, no key or an empty target; the core checks the rest and says why not.
     */
    fun newGrant(member: MeshGrantMember?, target: String): MeshGrant? {
        val text = target.trim()
        val key = member?.key
        return if (member == null || key.isNullOrEmpty() || text.isEmpty()) {
            null
        } else {
            MeshGrant(key, if ('/' in text) "subnet" else "peer", text, member.name)
        }
    }

    /** The grants with [grant] put back at [place] (undoing a removal); unchanged when the same member and target are already there. */
    fun withGrantAt(grants: List<MeshGrant>, grant: MeshGrant, place: Int): List<MeshGrant> =
        if (grants.any { it.memberKey == grant.memberKey && it.target == grant.target }) {
            grants
        } else {
            grants.toMutableList().also { it.add(place.coerceIn(0, it.size), grant) }
        }
}

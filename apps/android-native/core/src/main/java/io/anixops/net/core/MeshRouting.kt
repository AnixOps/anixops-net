package io.anixops.net.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

/**
 * Custom paths (docs/mesh-ui.md, 路径; kernel 0.5). The snapshot names members by id; `mesh_set_paths` takes the
 * kernel's `routing.paths`, which names them by virtual address, and the whole list each time. The same as the
 * desktop's `routingPaths` (mesh.ts) and the Apple `MeshPaths`.
 */
object MeshRouting {
    /** The most waypoints a path may name. */
    const val MAX_WAYPOINTS = 6

    /**
     * A path as the editor holds it: a member id ([member]) or a subnet, the waypoints by member id, and whether the
     * replies come back the same way ([bidirectional], 「双向」).
     */
    data class Draft(val member: Boolean, val target: String, val via: List<String>, val bidirectional: Boolean = false)

    /** The snapshot's paths: id to draft, in order. */
    fun current(status: JsonElement?): List<Pair<String, Draft>> =
        array(field(status, "paths")).map { path ->
            val target = field(path, "target")
            val via = array(field(path, "via")).mapNotNull { text(it) }
            val id = text(field(path, "id")).orEmpty()
            val peer = text(field(target, "peer"))
            val both = (field(path, "bidirectional") as? JsonPrimitive)?.booleanOrNull == true
            if (peer != null) id to Draft(true, peer, via, both) else id to Draft(false, text(field(target, "subnet")).orEmpty(), via, both)
        }

    /**
     * `mesh_set_paths`' `paths` after removing the path [remove] (an id) and adding [add], which replaces a path to
     * the same target. Null when a member has no virtual address in the snapshot, or [add] names no waypoint or too
     * many.
     */
    fun paths(status: JsonElement?, remove: String? = null, add: Draft? = null): JsonArray? {
        val known = addresses(status)
        val saved = current(status)
        val drafts = saved.filter { it.first != remove }.map { it.second }.toMutableList()
        if (add != null) {
            if (add.target.isEmpty() || add.via.isEmpty() || add.via.size > MAX_WAYPOINTS) return null
            drafts.removeAll { it.member == add.member && it.target == add.target }
            drafts += add
        }
        val entries = drafts.map { draft ->
            val via = draft.via.map { addressOf(known, it) ?: return null }
            buildJsonObject {
                if (draft.member) put("to_peer", addressOf(known, draft.target) ?: return null) else put("to_subnet", draft.target)
                put("via", JsonArray(via.map { JsonPrimitive(it) }))
                // Written when it is on, and written off for a path that had it: a list never drops it by saying nothing.
                val had = saved.any { it.second.bidirectional && it.second.member == draft.member && it.second.target == draft.target }
                if (draft.bidirectional || had) put("bidirectional", draft.bidirectional)
            }
        }
        return JsonArray(entries)
    }

    /**
     * The virtual address of a member id. The snapshot names a node that is not a member now by the address itself,
     * which is sent back as it is: otherwise one such path would keep every path from being removed or changed.
     */
    private fun addressOf(known: Map<String, String>, id: String): String? = known[id] ?: id.takeIf { ADDRESS.matches(it) }

    /** An IPv4 or IPv6 address, told apart from a member id by its form alone (nothing is looked up). */
    private val ADDRESS = Regex("""(\d{1,3}\.){3}\d{1,3}|[0-9a-fA-F.]*:[0-9a-fA-F:.]*""")

    /** Member id to virtual address without its prefix, this device included. */
    private fun addresses(status: JsonElement?): Map<String, String> {
        val rows = listOfNotNull(field(status, "self")) + array(field(status, "members"))
        return rows.mapNotNull { row ->
            val id = text(field(row, "id")) ?: return@mapNotNull null
            val address = text(field(row, "address"))?.substringBefore('/')?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null
            id to address
        }.toMap()
    }

    private fun field(element: JsonElement?, key: String): JsonElement? = (element as? JsonObject)?.get(key)

    private fun array(element: JsonElement?): List<JsonElement> = (element as? JsonArray).orEmpty()

    private fun text(element: JsonElement?): String? = (element as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull
}

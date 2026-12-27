package io.anixops.net.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** One node as `list_nodes` lists it (`bridge.ts` `NodeSummary`). */
@Serializable
data class NodeSummary(
    val id: String,
    val label: String,
    val protocol: String,
    val selected: Boolean = false,
    val group: String? = null,
    val editable: Boolean = false,
)

/** A node's edit form (`node_form`); [keepReason] says why it cannot be removed. */
@Serializable
data class NodeForm(
    val name: String,
    val server: String,
    val port: Int,
    val keepReason: String? = null,
)

/** One subscription's row on the proxies page (`view.subscriptions`, crates/client-view). */
@Serializable
data class SubscriptionRow(
    val id: String,
    /** The core's name; for [pasted] links the window writes its own wording instead. */
    val name: String,
    val pasted: Boolean = false,
    val selected: Boolean = false,
    /** A link that can be downloaded again, not a file or pasted links. */
    val refreshable: Boolean = false,
    /** Null when the core has not counted them. */
    val nodes: Int? = null,
    /** When it was last downloaded, in the core's words. */
    val updated: String? = null,
    /** Why the last update did not work, in the app's words ([Core.subscriptions]). */
    val error: String? = null,
    /** Bytes used, up and down together; null when the server did not say. */
    val used: Long? = null,
    /** Bytes allowed; null when the server did not say. */
    val total: Long? = null,
    /** Unix seconds; null when it does not expire or the server did not say. */
    val expire: Long? = null,
    val expired: Boolean = false,
    /** Hours between automatic updates, 0 by hand; read from `list_subscriptions`. */
    val intervalHours: Int = 0,
    /** Present only when the core says the nodes were imported by an earlier version and lack what a new import adds. */
    val needsReimport: Boolean = false,
)

@Serializable
internal data class SubscriptionsView(val subscriptions: List<SubscriptionRow> = emptyList())

/** The part of a `list_subscriptions` entry the page needs beside `view.subscriptions`. */
@Serializable
internal data class SubscriptionInterval(val id: String, val updateIntervalHours: Int = 0)

/** One node's result in a batch delay test (`test_node_delays`). */
@Serializable
data class NodeDelay(
    val nodeId: String,
    val delayMs: Long? = null,
    val error: String? = null,
)

/** One connection as the engine tracks it (`runtime_control` `connections`). */
@Serializable
data class ConnectionSnapshot(
    val id: Long,
    val network: String,
    val host: String? = null,
    val destination: String,
    val rule: String = "",
    val chain: List<String> = emptyList(),
    val outbound: String = "",
    @SerialName("started_at_ms") val startedAtMs: Long = 0,
    val upload: Long = 0,
    val download: Long = 0,
    val error: String? = null,
) {
    /** What the user recognises: the domain when the engine knows it, else the address. */
    val name: String get() = host?.takeIf { it.isNotBlank() } ?: destination

    /** Where it left: the last hop of the chain, else the outbound. */
    val via: String get() = chain.lastOrNull() ?: outbound
}

@Serializable
data class ConnectionsSnapshot(
    /** Oldest first. */
    val active: List<ConnectionSnapshot> = emptyList(),
)

/**
 * One open connection as the shared view lists it (`connections`): where it goes by name, the rule that matched and
 * the route it takes by name (policy groups, then the exit), and the bytes moved so far.
 */
@Serializable
data class ConnectionEntry(
    val id: Long = 0,
    val target: String = "",
    val network: String = "",
    val rule: String = "",
    val route: List<String> = emptyList(),
    val upload: Long = 0,
    val download: Long = 0,
    /** How the route was decided; null for a connection opened before the engine recorded it. */
    val trace: RouteTrace? = null,
    val detail: ConnectionDetail? = null,
) {
    val bytes: Long get() = upload + download

    /** [target] without its port: the name traffic is grouped by. */
    val host: String
        get() {
            val colon = target.lastIndexOf(':')
            if (colon <= 0 || target.substring(colon + 1).toIntOrNull() == null) return target
            val address = target.substring(0, colon)
            val bracketed = address.startsWith("[") && address.endsWith("]")
            return if (bracketed) address.substring(1, address.length - 1) else if (':' in address) target else address
        }

    /** Where the connection leaves: the last hop of its route. */
    val exit: String get() = route.lastOrNull().orEmpty()
}

/**
 * What a search of the open connections leaves (`connections`): whether an engine answered, how many are open
 * whatever the search, and the ones it leaves, newest first.
 */
@Serializable
data class ConnectionSearch(
    val running: Boolean = false,
    val total: Int = 0,
    val connections: List<ConnectionEntry> = emptyList(),
)

/** A destination and what it moved over the open connections: one line of the traffic ranking. */
data class TrafficRank(val name: String, val bytes: Long, val connections: Int)

/** The destinations that moved the most bytes over [entries] (up and down together), most first; ones that moved none are left out. */
fun topTraffic(entries: List<ConnectionEntry>, limit: Int = 5): List<TrafficRank> = entries
    .groupBy { it.host }
    .map { (name, group) -> TrafficRank(name, group.sumOf { it.bytes }, group.size) }
    .filter { it.bytes > 0 }
    .sortedWith(compareByDescending<TrafficRank> { it.bytes }.thenBy { it.name })
    .take(limit)

/** One exit's part of the open connections: its bytes and connections, and [share] of the total (0 to 1). */
data class ExitShare(val exit: String, val bytes: Long, val connections: Int, val share: Float)

/**
 * How the open connections spread over their exits (the last hop of each route): by bytes, or by count while none
 * has moved any. Biggest first; a connection with no route counts as the exit [unknown].
 */
fun exitDistribution(entries: List<ConnectionEntry>, unknown: String = ""): List<ExitShare> {
    if (entries.isEmpty()) return emptyList()
    val groups = entries.groupBy { it.exit.ifEmpty { unknown } }
    val byBytes = entries.sumOf { it.bytes } > 0
    val total = (if (byBytes) entries.sumOf { it.bytes } else entries.size.toLong()).toFloat()
    return groups
        .map { (exit, group) ->
            val bytes = group.sumOf { it.bytes }
            ExitShare(exit, bytes, group.size, (if (byBytes) bytes else group.size.toLong()) / total)
        }
        .sortedWith(compareByDescending<ExitShare> { it.share }.thenBy { it.exit })
}

/** The exit as seen from outside (`network_probe`). */
@Serializable
data class NetworkProbe(
    val exitIp: String? = null,
    /** Two-letter country code of the exit. */
    val exitLocation: String? = null,
    /** Milliseconds a site reached around the proxy took; null when it did not answer or was not asked. */
    val directMs: Long? = null,
)

/** The overview page (`view.overview`, crates/client-view). */
@Serializable
data class Overview(
    /** `connected`, `disconnected`, `failed` or `core_error`. */
    val state: String,
    /** `direct` or `node`. */
    val egress: String,
    val node: NodeSummary? = null,
    val canConnect: Boolean = false,
    /** Why the client is not connected, in the app's words ([Core.overview]); the client's refusal as it kept it. */
    val error: String? = null,
    val traffic: Traffic? = null,
)

/** Rates in bytes per second, totals in bytes, open connections. */
@Serializable
data class Traffic(
    val uploadRate: Long,
    val downloadRate: Long,
    val uploadTotal: Long,
    val downloadTotal: Long,
    val connections: Long,
)

/** The proxies page (`view.proxies`, crates/client-view): nodes searched and split by subscription. */
@Serializable
data class ProxiesView(
    val total: Int = 0,
    val shown: Int = 0,
    val sections: List<NodeSection> = emptyList(),
)

/** How the proxies page orders the nodes of each subscription (P4). */
enum class NodeSort(val key: String) {
    /** The order the subscription lists them in. */
    Default("default"),
    Name("name"),

    /** Fastest first; nodes that timed out come after the ones that answered, untested ones last. */
    Latency("latency"),
    ;

    companion object {
        fun of(key: String?): NodeSort = entries.firstOrNull { it.key == key } ?: Default
    }
}

/** The protocols the page's nodes use (VLESS, Trojan, ...), each once, sorted by name (P3). */
fun ProxiesView.protocols(): List<String> =
    sections.flatMap { section -> section.nodes.map { it.protocol } }
        .filter { it.isNotBlank() }
        .distinctBy { it.lowercase() }
        .sortedBy { it.lowercase() }

/**
 * The view with only the nodes of [protocol] (null for every protocol), each subscription's nodes ordered by [sort];
 * subscriptions left with no node are dropped and [ProxiesView.shown] counts what is left. [ProxiesView.total] is
 * how many nodes there are in all.
 */
fun ProxiesView.arranged(protocol: String?, sort: NodeSort): ProxiesView {
    if (protocol == null && sort == NodeSort.Default) return this
    val kept = sections.mapNotNull { section ->
        val nodes = section.nodes.filter { protocol == null || it.protocol.equals(protocol, ignoreCase = true) }
        if (nodes.isEmpty()) null else section.copy(nodes = sorted(nodes, sort))
    }
    return copy(shown = kept.sumOf { it.nodes.size }, sections = kept)
}

private fun sorted(nodes: List<NodeRow>, sort: NodeSort): List<NodeRow> = when (sort) {
    NodeSort.Default -> nodes
    NodeSort.Name -> nodes.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.label })
    NodeSort.Latency -> nodes.sortedWith(
        compareBy<NodeRow> { node ->
            when {
                node.delay?.ms != null -> 0
                node.delay != null -> 1
                else -> 2
            }
        }.thenBy { it.delay?.ms ?: 0L },
    )
}

@Serializable
data class NodeSection(
    /** The subscription's name; null for nodes that belong to none. */
    val group: String? = null,
    /** The subscription's id. */
    val source: String? = null,
    /** Share links pasted into the client: the window writes its own heading. */
    val pasted: Boolean = false,
    val nodes: List<NodeRow>,
)

@Serializable
data class NodeRow(
    val id: String,
    val label: String,
    val protocol: String,
    val group: String? = null,
    val selected: Boolean = false,
    /** Null when never tested. */
    val delay: Delay? = null,
)

/** The last delay test: [ms] null when it got no answer; [tone] `fast`, `slow` or `failed`. */
@Serializable
data class Delay(
    val ms: Long? = null,
    val tone: String,
)

/**
 * A node checkup (`node_checkup`) as the core words it: its rows, their order and which are marked come from
 * `client-view` (`crates/client-view/src/checkup.rs`); the window words each row from its id and writes its value
 * by [CheckupRow.kind].
 */
@Serializable
data class NodeCheckup(val name: String = "", val sections: List<CheckupSection> = emptyList())

/** `latency`, then `download` when the download ran; [capped] says the download stopped at its limit. */
@Serializable
data class CheckupSection(val id: String, val rows: List<CheckupRow> = emptyList(), val capped: Boolean = false)

/** One measure: [kind] is `ms`, `pct`, `mbps`, `bytes` or `failure`; a null [value] had no successful sample. */
@Serializable
data class CheckupRow(
    val id: String,
    val kind: String = "",
    val value: JsonElement? = null,
    val warn: Boolean = false,
)

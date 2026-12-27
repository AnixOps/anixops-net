package io.anixops.net.core

import kotlinx.serialization.Serializable

/** One probed address under the gateway or DNS hop: its delay, or why there is none. */
@Serializable
data class PathProbe(val address: String = "", val ms: Long? = null, val error: String? = null)

/**
 * One station of the path: `gateway`, `dns`, `node` or `target`, `measured`, `pending` or `unavailable`; [tone] as a
 * node's delay (`fast`, `slow`, `failed`).
 */
@Serializable
data class PathHop(
    val kind: String,
    val state: String,
    val ms: Long? = null,
    val error: String? = null,
    val tone: String? = null,
    val probes: List<PathProbe> = emptyList(),
)

/** The slowest measured hop and its share of the total in whole percent. */
@Serializable
data class PathSlowest(val kind: String, val share: Int)

/** The path latency section as `path_latency` answers it (`view.path_latency`). */
@Serializable
data class PathLatency(
    val running: Boolean = false,
    val measuredAtMs: Long? = null,
    val hops: List<PathHop> = emptyList(),
    val totalMs: Long? = null,
    val slowest: PathSlowest? = null,
)

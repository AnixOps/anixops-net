package io.anixops.net.core

/**
 * One request of a connection on the timeline of the one opened: when it started relative to it, and how it went.
 * [index] is its place in the connection's exchanges, the same as [RequestKey.index].
 */
data class TimelineEntry(
    val index: Int,
    val method: String,
    val status: Int?,
    val url: String,
    val startedAtMs: Long,
    val endedAtMs: Long?,
    /** Milliseconds from the start of the opened request to this one's start; negative for an earlier one. */
    val offsetMs: Long,
    val current: Boolean,
) {
    val durationMs: Long? get() = endedAtMs?.let { (it - startedAtMs).coerceAtLeast(0) }
}

/**
 * The requests that went over one connection ([http] in the order of their places, as `capture_connection` lists
 * them) in the order they started, each placed against request [current]'s start. A keep-alive or HTTP/2 connection
 * carries several, which is how a stalled one shows up next to the ones around it.
 */
fun connectionTimeline(http: List<CaptureExchange>, current: Int): List<TimelineEntry> {
    val origin = http.getOrNull(current)?.startedAtMs ?: return emptyList()
    return http.mapIndexed { index, exchange ->
        TimelineEntry(
            index = index,
            method = exchange.method,
            status = exchange.status,
            url = exchange.url,
            startedAtMs = exchange.startedAtMs,
            endedAtMs = exchange.endedAtMs,
            offsetMs = exchange.startedAtMs - origin,
            current = index == current,
        )
    }.sortedWith(compareBy<TimelineEntry> { it.startedAtMs }.thenBy { it.index })
}

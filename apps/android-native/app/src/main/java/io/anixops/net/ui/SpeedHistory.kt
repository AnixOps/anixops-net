package io.anixops.net.ui

/** One reading of the speed: bytes per second. */
data class SpeedSample(val upload: Long, val download: Long)

/** A site whose delay through the node in use the overview shows. */
data class DelaySite(val name: String, val url: String)

/** The sites of the overview's delay panel, in this order, as on the other clients. */
val DelaySites = listOf(
    DelaySite("gstatic", "https://www.gstatic.com/generate_204"),
    DelaySite("Google", "https://www.google.com/generate_204"),
    DelaySite("YouTube", "https://www.youtube.com/generate_204"),
    DelaySite("Cloudflare", "https://cp.cloudflare.com/generate_204"),
)

/**
 * The speed the overview has seen while connected: the last [CAPACITY] readings for the chart, and the highest of
 * all readings for the peak.
 */
data class SpeedHistory(
    val samples: List<SpeedSample> = emptyList(),
    val peakUpload: Long = 0,
    val peakDownload: Long = 0,
) {
    fun add(upload: Long, download: Long): SpeedHistory = SpeedHistory(
        samples = (samples + SpeedSample(upload, download)).takeLast(CAPACITY),
        peakUpload = maxOf(peakUpload, upload),
        peakDownload = maxOf(peakDownload, download),
    )

    /** The two lines as heights between 0 and 1 on the scale of the highest reading kept: download, upload. */
    fun heights(): Pair<List<Float>, List<Float>> {
        val top = samples.maxOfOrNull { maxOf(it.upload, it.download) } ?: 0L
        fun scale(value: Long) = if (top == 0L) 0f else value.toFloat() / top
        return samples.map { scale(it.download) } to samples.map { scale(it.upload) }
    }

    companion object {
        /** Two minutes at one reading a second. */
        const val CAPACITY = 120
    }
}

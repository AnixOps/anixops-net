package io.anixops.net.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import io.anixops.net.R
import io.anixops.net.core.PathHop
import io.anixops.net.core.PathLatency
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

internal const val PATH_LATENCY_TAG = "activity.path_latency"

/** 链路时延: this device, then gateway, DNS, node and target with their delays; [poll] runs while the section is composed. */
@Composable
internal fun PathLatencySection(path: PathLatency?, poll: suspend () -> Unit) {
    LaunchedEffect(Unit) { poll() }
    Section(stringResource(R.string.path_title), modifier = Modifier.testTag(PATH_LATENCY_TAG)) {
        if (path == null || !path.running) {
            Text(
                stringResource(if (path == null) R.string.path_pending else R.string.path_not_connected),
                style = MaterialTheme.typography.bodyMedium,
                color = LocalBrandPalette.current.text2,
                modifier = Modifier.padding(BrandSpacing.md),
            )
        } else {
            DeviceRow()
            path.hops.forEach { hop ->
                RowDivider()
                HopRow(hop)
            }
            PathSummary(path)
        }
    }
}

/** Where the path starts. It is not measured, and the core's hops begin at the gateway. */
@Composable
private fun DeviceRow() {
    val name = stringResource(R.string.path_hop_device)
    Box(
        Modifier
            .testTag("$PATH_LATENCY_TAG.hop.device")
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {},
    ) {
        PathBlock {
            OpticalColumn(name, Modifier.fillMaxWidth()) {
                Text(name, style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

/** A hop's name and delay on one line; under it the probed addresses, or why there is nothing to probe. */
@Composable
private fun HopRow(hop: PathHop) {
    val name = stringResource(hopName(hop.kind))
    val value = hop.ms?.let { stringResource(R.string.duration_ms, it) }
        ?: stringResource(if (hop.state == "pending") R.string.path_pending else R.string.path_unavailable)
    val palette = LocalBrandPalette.current
    val color = when (hop.tone) {
        "fast" -> palette.success
        "slow" -> palette.warning
        "failed" -> palette.danger
        else -> palette.text2
    }
    val lines = hopLines(hop)
    Box(
        Modifier
            .testTag("$PATH_LATENCY_TAG.hop.${hop.kind}")
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {},
    ) {
        PathBlock {
            OpticalColumn(name, Modifier.fillMaxWidth(), spacing = BrandSpacing.xxs) {
                Row(horizontalArrangement = Arrangement.spacedBy(BrandSpacing.md)) {
                    Text(name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.alignByBaseline())
                    Text(
                        value,
                        style = MaterialTheme.typography.bodyLarge.copy(fontFeatureSettings = "tnum"),
                        color = color,
                        textAlign = TextAlign.End,
                        modifier = Modifier.weight(1f).alignByBaseline(),
                    )
                }
                lines.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = palette.text2) }
            }
        }
    }
}

@Composable
private fun hopLines(hop: PathHop): List<String> {
    if (hop.probes.isEmpty()) {
        val reason = hop.error?.let { stringResource(errorName(it)) }
            ?: stringResource(R.string.path_no_gateway).takeIf { hop.kind == "gateway" && hop.ms == null }
        return listOfNotNull(reason)
    }
    return hop.probes.map { probe ->
        val result = probe.ms?.let { stringResource(R.string.duration_ms, it) }
            ?: stringResource(errorName(probe.error))
        stringResource(R.string.path_probe, probe.address, result)
    }
}

/** The total, the slowest hop and when it was measured; what the answer does not say is left out. */
@Composable
private fun PathSummary(path: PathLatency) {
    val locale = LocalConfiguration.current.locales[0]
    val total = path.totalMs?.let { stringResource(R.string.path_total, it.toString()) }
    val slowest = path.slowest?.let {
        stringResource(R.string.path_slowest, stringResource(hopName(it.kind)), it.share.toString())
    }
    val measured = path.measuredAtMs?.let { stringResource(R.string.path_measured_at, formatClock(it, locale)) }
    val lines = listOfNotNull(total, slowest, measured)
    if (lines.isEmpty()) return
    RowDivider()
    PathBlock {
        // One text of up to three lines: a row of its own kind, not measured against the hops' rows.
        OpticalColumn(lines.first(), Modifier.fillMaxWidth(), MaterialTheme.typography.bodySmall) {
            Text(
                lines.joinToString("\n"),
                style = MaterialTheme.typography.bodySmall,
                color = LocalBrandPalette.current.text2,
            )
        }
    }
}

/** One row of the card: its text centred in at least a row's height. */
@Composable
private fun PathBlock(content: @Composable () -> Unit) {
    Column(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .heightIn(min = RowMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.sm),
        verticalArrangement = Arrangement.Center,
    ) {
        content()
    }
}

private fun hopName(kind: String): Int = when (kind) {
    "gateway" -> R.string.path_hop_gateway
    "dns" -> R.string.path_hop_dns
    "node" -> R.string.path_hop_node
    else -> R.string.path_hop_target
}

/** An error this app does not know reads as unreachable, as in the shared view. */
private fun errorName(error: String?): Int = when (error) {
    "timeout" -> R.string.path_error_timeout
    "not_permitted" -> R.string.path_error_not_permitted
    "unsupported" -> R.string.path_error_unsupported
    else -> R.string.path_error_unreachable
}

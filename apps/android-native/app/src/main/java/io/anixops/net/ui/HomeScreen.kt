package io.anixops.net.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.ConnectionEntry
import io.anixops.net.core.ConnectionSnapshot
import io.anixops.net.core.exitDistribution
import io.anixops.net.core.topTraffic
import io.anixops.net.core.Overview
import io.anixops.net.core.Traffic
import io.anixops.net.ui.theme.Brand
import io.anixops.net.ui.theme.BrandPalette
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette
import java.net.URI
import kotlin.math.roundToInt

private val StatusDot = 10.dp

/** The routing modes, in the order the other clients offer them. Public builds ship no preset list modes. */
internal val RoutingModes = listOf("rule", "global", "direct")

/** How many open connections the page lists; the rest are counted in the traffic card. */
private const val ConnectionRows = 20

/** How many of the latest connections the recent list shows. */
private const val RecentRows = 5

/** What the overview page can ask for. */
data class HomeActions(
    val connect: () -> Unit = {},
    val disconnect: () -> Unit = {},
    val setRoutingMode: (String) -> Unit = {},
    val closeConnection: (Long) -> Unit = {},
    val closeAll: () -> Unit = {},
    /** Clears [UiState.notice] (the connection's own error stays until the next attempt). */
    val dismissNotice: () -> Unit = {},
    /** Opens the import form on 代理, from the hero card while there is nothing to connect with. */
    val openImport: () -> Unit = {},
    /** Searches the open connections (where they go, the rule, the route); blank shows them all. */
    val setConnectionQuery: (String) -> Unit = {},
    /** Downloads the subscription in use again. */
    val updateSubscription: () -> Unit = {},
    /** Times the fixed sites through the node in use again. */
    val retestSites: () -> Unit = {},
    /** HTTPS decryption, as on 扩展: turning it on asks for the user's confirmation first, once. */
    val enableDecryption: () -> Unit = {},
    val disableDecryption: () -> Unit = {},
    val confirmDecryption: () -> Unit = {},
)

/** 首页: the connection switch on the brand hero card, live traffic, what the connection uses, open connections. */
@Composable
fun HomeScreen(
    state: UiState,
    actions: HomeActions,
    modifier: Modifier = Modifier,
    mesh: MeshState = MeshState(),
    meshActions: MeshActions = MeshActions(),
    openMesh: () -> Unit = {},
    /** Whether the user has confirmed once that decryption is only for traffic they may see. */
    decryptionConsented: Boolean = true,
) {
    val snapshot = state.snapshot
    val overview = state.overview
    // The full list of open connections is a page of its own, opened from the row under the exit address.
    var listing by rememberSaveable { mutableStateOf(false) }
    if (listing) {
        BackTo { listing = false }
        Page(stringResource(R.string.home_connections_all), modifier, onBack = { listing = false }) {
            ConnectionsSearch(state, actions)
            ConnectionsSection(state, actions, limit = null)
        }
        return
    }
    Page(stringResource(R.string.nav_home), modifier) {
        ConnectionCard(overview, state.busy, state.nodeCount, actions)
        val error = state.problem()
        if (error != null) ErrorCard(error)
        // 组网, only while the engine has the mesh module (docs/mesh-ui.md, 入口与导航).
        mesh.page?.entry?.takeIf { it.available }?.let { entry -> MeshEntrySection(entry, mesh.busy, meshActions, openMesh) }
        TrafficSection(overview?.traffic, state.speed)
        Section(title = null) {
            InfoRow(
                stringResource(R.string.home_egress),
                when {
                    overview?.egress == "direct" -> stringResource(R.string.home_egress_direct)
                    else -> overview?.node?.label ?: stringResource(R.string.home_no_node)
                },
            )
            InfoRow(
                stringResource(R.string.home_subscription),
                snapshot?.subscription?.let(::subscriptionName) ?: stringResource(R.string.home_no_subscription),
                divider = true,
                valueTag = "overview.subscription",
            )
            // Only a subscription with a URL can be refreshed; with none, the row would offer nothing.
            if (snapshot?.subscription?.let { it.startsWith("http://") || it.startsWith("https://") } == true) {
                InfoRow(
                    stringResource(R.string.home_subscription_update),
                    stringResource(if (state.updatingSubscription) R.string.status_working else R.string.home_subscription_update_action),
                    divider = true,
                    onClick = actions.updateSubscription,
                    enabled = snapshot?.subscription != null && !state.updatingSubscription,
                    tag = "overview.subscription_update",
                )
            }
            RoutingRow(snapshot?.routingMode, enabled = snapshot != null && !state.busy, onChoose = actions.setRoutingMode)
            InfoRow(
                stringResource(R.string.home_exit_ip),
                state.probe?.let { probe -> probe.exitIp?.let { listOfNotNull(it, probe.exitLocation).joinToString(" · ") } }
                    ?: stringResource(R.string.home_after_connect),
                divider = true,
                valueTag = "overview.egress_ip",
            )
            InfoRow(
                stringResource(R.string.home_direct_probe),
                state.probe?.let { probe ->
                    probe.directMs?.let { stringResource(R.string.duration_ms, it) } ?: stringResource(R.string.home_delay_none)
                } ?: stringResource(R.string.home_after_connect),
                divider = true,
                valueTag = "overview.direct_probe",
            )
            InfoRow(
                stringResource(R.string.home_connections_all),
                if (state.connections.isEmpty()) {
                    stringResource(R.string.home_no_connections)
                } else {
                    pluralStringResource(R.plurals.home_connection_count, state.connections.size, state.connections.size)
                },
                divider = true,
                onClick = { listing = true },
                enabled = overview?.state == "connected",
                tag = "overview.connections.open",
            )
        }
        DecryptionSwitch(snapshot?.httpsDecryptionEnabled == true, snapshot != null && !state.busy, decryptionConsented, actions)
        SessionSection(state)
        DelaySection(state, actions)
        if (overview?.state == "connected") {
            TrafficRankingSection(state.connectionEntries)
            ExitSplitSection(state.connectionEntries)
            RecentSection(state.connections)
            ConnectionsSearch(state, actions)
            ConnectionsSection(state, actions)
        }
    }
}

/** The hero card (brand moment, E1): always the dark brand gradient, so its colours are the dark palette's. */
@Composable
private fun ConnectionCard(overview: Overview?, busy: Boolean, nodeCount: Int, actions: HomeActions) {
    val palette = LocalBrandPalette.current
    val heroText = BrandPalette.Dark
    val state = overview?.state ?: "disconnected"
    val connected = state == "connected"
    val status = if (busy) stringResource(R.string.status_working) else statusLabel(state)
    val dot = when (state) {
        "connected" -> heroText.success
        "failed", "core_error" -> heroText.danger
        else -> Brand.lineMuted
    }
    val node = overview?.node
    // Nothing to connect with: the switch would only sit there disabled, so the card says why and offers the import.
    val needsImport = overview != null && !connected && !overview.canConnect && nodeCount == 0
    val detail = when {
        overview == null -> ""
        needsImport -> stringResource(R.string.home_import_first)
        overview.egress == "direct" -> stringResource(R.string.home_egress_direct)
        node != null -> node.label
        else -> stringResource(R.string.home_choose_node)
    }
    val switchLabel = stringResource(R.string.home_connection)
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.large)
            .background(Brush.linearGradient(listOf(palette.heroStart, palette.heroEnd)))
            .padding(BrandSpacing.lg),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
            ) {
                Text(switchLabel, style = MaterialTheme.typography.labelMedium, color = Brand.lineMuted)
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
                ) {
                    Box(
                        Modifier
                            .size(StatusDot)
                            .clip(CircleShape)
                            .background(dot),
                    )
                    Text(
                        status,
                        style = MaterialTheme.typography.titleLarge,
                        color = Brand.line,
                        modifier = Modifier.testTag("overview.state"),
                    )
                }
                Text(detail, style = MaterialTheme.typography.bodyMedium, color = Brand.lineMuted)
            }
            if (needsImport) {
                Button(onClick = actions.openImport) { Text(stringResource(R.string.subscription_import)) }
            } else {
                Switch(
                    checked = connected,
                    enabled = !busy && overview != null && (connected || overview.canConnect),
                    onCheckedChange = { on -> if (on) actions.connect() else actions.disconnect() },
                    modifier = Modifier
                        .testTag(CONNECT_SWITCH_TAG)
                        .semantics {
                            contentDescription = switchLabel
                            stateDescription = status
                        },
                )
            }
        }
    }
}

@Composable
private fun TrafficSection(traffic: Traffic?, speed: SpeedHistory) {
    Section(stringResource(R.string.home_traffic)) {
        if (traffic == null) {
            // A row of its own, so the card's top padding is the row's (alignment.md G7), as in the connected state.
            Box(Modifier.testTag(ROW_ITEM_TAG).fillMaxWidth().padding(BrandSpacing.md)) {
                Text(
                    stringResource(R.string.home_after_connect),
                    style = MaterialTheme.typography.bodyMedium,
                    color = LocalBrandPalette.current.text2,
                )
            }
        } else {
            Row(modifier = Modifier.testTag(ROW_ITEM_TAG).padding(BrandSpacing.md)) {
                TrafficFigure(
                    stringResource(R.string.home_upload),
                    traffic.uploadRate,
                    traffic.uploadTotal,
                    Modifier.weight(1f),
                    rateTag = "overview.upload",
                )
                TrafficFigure(
                    stringResource(R.string.home_download),
                    traffic.downloadRate,
                    traffic.downloadTotal,
                    Modifier.weight(1f),
                    end = true,
                    rateTag = "overview.download",
                )
            }
        }
        // The chart is a picture between the figures and the peak, not a row: the section's first and last rows stay
        // the rows of text that alignment.md G7 measures. With fewer than two readings there is no line to draw, so
        // no chart (an empty card would look broken).
        if (traffic != null && speed.samples.size >= 2) SpeedChart(speed)
        // Not connected, or nothing to show: the placeholder row above already says "after connecting".
        if (traffic != null) {
            RowDivider()
            InfoRow(
                stringResource(R.string.home_peak),
                if (speed.samples.isEmpty()) {
                    "—"
                } else {
                    stringResource(R.string.home_peak_value, formatRate(speed.peakUpload), formatRate(speed.peakDownload))
                },
                valueTag = "overview.traffic_peak",
            )
        }
    }
}

/** What the session is doing now: the connection with the core's state, and whether the configuration passes its check. */
@Composable
private fun SessionSection(state: UiState) {
    val snapshot = state.snapshot
    Section(stringResource(R.string.home_session)) {
        InfoRow(
            stringResource(R.string.home_session_state),
            stringResource(R.string.home_session_value, statusLabel(state.overview?.state ?: "disconnected"), coreLabel(snapshot?.core?.label)),
            valueTag = "activity.session",
        )
        InfoRow(
            stringResource(R.string.home_config_check),
            when {
                snapshot == null -> stringResource(R.string.core_reading)
                snapshot.configurationError != null -> snapshot.configurationError.orEmpty()
                else -> stringResource(R.string.home_config_ok)
            },
            divider = true,
            valueTag = "activity.config_check",
        )
    }
}

/** The HTTPS decryption switch (the same one as on 扩展); the first time it is turned on, the confirmation comes first. */
@Composable
private fun DecryptionSwitch(decrypting: Boolean, enabled: Boolean, consented: Boolean, actions: HomeActions) {
    var asking by rememberSaveable { mutableStateOf(false) }
    Section(title = null) {
        SwitchRow(
            stringResource(R.string.decryption_switch),
            stringResource(R.string.decryption_switch_hint),
            checked = decrypting,
            enabled = enabled,
            onChange = { on ->
                when {
                    !on -> actions.disableDecryption()
                    consented -> actions.enableDecryption()
                    else -> asking = true
                }
            },
            tag = "overview.decrypt",
        )
    }
    if (asking) {
        ConsentDialog(
            onConfirm = {
                asking = false
                actions.confirmDecryption()
                actions.enableDecryption()
            },
            onDismiss = { asking = false },
        )
    }
}

/** The last two minutes of upload and download on one scale: download in the accent, upload fainter. */
@Composable
private fun SpeedChart(speed: SpeedHistory) {
    val palette = LocalBrandPalette.current
    val (download, upload) = speed.heights()
    val description = stringResource(R.string.home_chart)
    Box(
        Modifier
            .testTag("overview.traffic_chart")
            .semantics { contentDescription = description }
            .fillMaxWidth()
            .height(ChartHeight + BrandSpacing.md)
            .padding(start = BrandSpacing.md, end = BrandSpacing.md, bottom = BrandSpacing.md),
    ) {
        Canvas(Modifier.fillMaxWidth().height(ChartHeight)) {
            val stroke = Stroke(width = 2.dp.toPx())
            fun draw(values: List<Float>, color: Color) {
                if (values.size < 2) return
                val path = Path()
                values.forEachIndexed { index, value ->
                    // The newest reading is at the right edge; the line fills from there.
                    val x = size.width * (SpeedHistory.CAPACITY - values.size + index) / (SpeedHistory.CAPACITY - 1)
                    val y = size.height - 1f - value * (size.height - 2f)
                    if (index == 0) path.moveTo(x, y) else path.lineTo(x, y)
                }
                drawPath(path, color, style = stroke)
            }
            draw(upload, palette.text2)
            draw(download, palette.primary)
        }
    }
}

private val ChartHeight = 48.dp

/** The delay to the fixed sites through the node in use, with the button that measures them again. */
@Composable
private fun DelaySection(state: UiState, actions: HomeActions) {
    val connected = state.overview?.state == "connected" && state.overview.node != null
    Section(
        stringResource(R.string.home_delay),
        action = {
            TextButton(
                onClick = actions.retestSites,
                enabled = connected && !state.testingSites,
                modifier = Modifier.testTag("overview.delay_retest"),
            ) {
                Text(stringResource(if (state.testingSites) R.string.status_working else R.string.home_delay_retest))
            }
        },
        modifier = Modifier.testTag("overview.delay"),
    ) {
        DelaySites.forEachIndexed { index, site ->
            InfoRow(
                site.name,
                when {
                    site.name !in state.siteDelays -> stringResource(if (connected) R.string.home_delay_untested else R.string.home_after_connect)
                    else -> state.siteDelays[site.name]?.let { stringResource(R.string.duration_ms, it) }
                        ?: stringResource(R.string.home_delay_none)
                },
                divider = index > 0,
            )
        }
    }
}

@Composable
private fun TrafficFigure(
    label: String,
    rate: Long,
    total: Long,
    modifier: Modifier = Modifier,
    end: Boolean = false,
    rateTag: String? = null,
) {
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs),
        horizontalAlignment = if (end) Alignment.End else Alignment.Start,
    ) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = LocalBrandPalette.current.text2)
        Text(
            formatRate(rate),
            style = MaterialTheme.typography.titleLarge,
            modifier = if (rateTag != null) Modifier.testTag(rateTag) else Modifier,
        )
        Text(
            stringResource(R.string.home_total, formatBytes(total)),
            style = MaterialTheme.typography.bodySmall,
            color = LocalBrandPalette.current.text2,
        )
    }
}

@Composable
private fun RoutingRow(mode: String?, enabled: Boolean, onChoose: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        InfoRow(
            stringResource(R.string.home_routing),
            routingLabel(mode),
            divider = true,
            onClick = if (enabled) ({ open = true }) else null,
            tag = "overview.routing_mode",
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            RoutingModes.forEach { option ->
                DropdownMenuItem(
                    text = { Text(routingLabel(option)) },
                    onClick = {
                        open = false
                        if (option != mode) onChoose(option)
                    },
                )
            }
        }
    }
}

/** The search field over the connection list, there while there is something to search (or a search to clear). */
@Composable
private fun ConnectionsSearch(state: UiState, actions: HomeActions) {
    if (state.connections.isEmpty() && state.connectionQuery.isBlank()) return
    OutlinedTextField(
        value = state.connectionQuery,
        onValueChange = actions.setConnectionQuery,
        singleLine = true,
        leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
        placeholder = { Text(stringResource(R.string.home_connections_search)) },
        modifier = Modifier.fillMaxWidth().testTag(CONNECTION_SEARCH_TAG),
    )
}

@Composable
private fun ConnectionsSection(state: UiState, actions: HomeActions, limit: Int? = ConnectionRows) {
    val connections = visibleConnections(state.connections, state.matchedConnections)
    val searching = state.matchedConnections != null
    Section(
        title = stringResource(R.string.home_connections) + " · " + if (searching) {
            stringResource(R.string.home_connections_found, connections.size, state.connections.size)
        } else {
            pluralStringResource(R.plurals.home_connection_count, connections.size, connections.size)
        },
        action = {
            if (state.connections.isNotEmpty()) {
                TextButton(onClick = actions.closeAll, modifier = Modifier.testTag("connections.close_all")) {
                    Text(stringResource(R.string.home_close_all))
                }
            }
        },
    ) {
        if (connections.isEmpty()) {
            Text(
                stringResource(if (searching) R.string.home_connections_none_found else R.string.home_no_connections),
                style = MaterialTheme.typography.bodyMedium,
                color = LocalBrandPalette.current.text2,
                modifier = Modifier.padding(BrandSpacing.md),
            )
        }
        // Newest first.
        (limit?.let { connections.take(it) } ?: connections).forEachIndexed { index, connection ->
            if (index > 0) RowDivider()
            ConnectionRow(connection, onClose = { actions.closeConnection(connection.id) }, closeTag = "connections.close".takeIf { index == 0 })
        }
    }
}

/** The destinations that moved the most over the open connections. */
@Composable
private fun TrafficRankingSection(entries: List<ConnectionEntry>) {
    val ranking = topTraffic(entries)
    // Always present while connected, so the card does not depend on whether traffic has flowed yet.
    val top = (ranking.firstOrNull()?.bytes ?: 0L).toFloat()
    Section(stringResource(R.string.home_ranking), modifier = Modifier.testTag(RANKING_TAG)) {
        if (ranking.isEmpty()) {
            Text(
                stringResource(R.string.home_ranking_empty),
                style = MaterialTheme.typography.bodyMedium,
                color = LocalBrandPalette.current.text2,
                modifier = Modifier.padding(BrandSpacing.md),
            )
        }
        ranking.forEachIndexed { index, rank ->
            if (index > 0) RowDivider()
            ShareRow(rank.name, formatBytes(rank.bytes), rank.bytes / top)
        }
    }
}

/** How the open connections spread over their exits. */
@Composable
private fun ExitSplitSection(entries: List<ConnectionEntry>) {
    val unknown = stringResource(R.string.home_exit_unknown)
    val split = exitDistribution(entries, unknown)
    if (split.isEmpty()) return
    Section(stringResource(R.string.home_exit_split), modifier = Modifier.testTag(EXIT_SPLIT_TAG)) {
        split.forEachIndexed { index, exit ->
            if (index > 0) RowDivider()
            ShareRow(
                exit.exit,
                pluralStringResource(R.plurals.home_connection_count, exit.connections, exit.connections) +
                    " · " + percent(exit.share),
                exit.share,
            )
        }
    }
}

/** The latest few connections, newest first; the full list with its close buttons follows below. */
@Composable
private fun RecentSection(connections: List<ConnectionSnapshot>) {
    if (connections.isEmpty()) return
    Section(stringResource(R.string.home_recent), modifier = Modifier.testTag(RECENT_TAG)) {
        connections.take(RecentRows).forEachIndexed { index, connection ->
            if (index > 0) RowDivider()
            InfoRow(connection.name, connection.via.ifBlank { connection.network.uppercase() })
        }
    }
}

/**
 * A name and its figure in one style on one line, like every other key-value row; the bar is a picture laid over the
 * row's bottom padding, so it does not make the row taller than its text block and the text stays centred.
 */
@Composable
private fun ShareRow(name: String, figure: String, fraction: Float) {
    Box(
        Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth(),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(BrandSpacing.md),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
        ) {
            Text(
                name,
                style = MaterialTheme.typography.bodyLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(figure, style = MaterialTheme.typography.bodyLarge, color = LocalBrandPalette.current.text2)
        }
        ShareBar(
            fraction,
            Modifier
                .align(Alignment.BottomStart)
                .padding(start = BrandSpacing.md, end = BrandSpacing.md, bottom = BrandSpacing.xs),
        )
    }
}

/** A thin bar filled to [fraction] (0 to 1); the figures next to it say the same, so it is no more than a picture. */
@Composable
private fun ShareBar(fraction: Float, modifier: Modifier = Modifier) {
    val palette = LocalBrandPalette.current
    Box(
        modifier
            .fillMaxWidth()
            .height(ShareBarHeight)
            .clip(CircleShape)
            .background(palette.border),
    ) {
        Box(
            Modifier
                .fillMaxWidth(fraction.coerceIn(0f, 1f))
                .height(ShareBarHeight)
                .clip(CircleShape)
                .background(palette.primary),
        )
    }
}

private val ShareBarHeight = 4.dp

/** The close button's own 4 dp of reach past its icon: with this the row's trailing inset equals its leading one (G7). */
private val CloseButtonInset = BrandSpacing.md - 4.dp

/** A share as a whole percent, under 1 % as such. */
internal fun percent(share: Float): String {
    val value = share * 100
    return if (value > 0 && value < 1) "<1%" else "${value.roundToInt()}%"
}

internal const val CONNECTION_SEARCH_TAG = "connections.search"
internal const val RANKING_TAG = "overview.top_traffic"
internal const val EXIT_SPLIT_TAG = "overview.egress_split"
internal const val RECENT_TAG = "overview.recent"

@Composable
private fun ConnectionRow(connection: ConnectionSnapshot, onClose: () -> Unit, closeTag: String? = null) {
    Row(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .heightIn(min = RowMinHeight)
            .padding(start = BrandSpacing.md, end = CloseButtonInset, top = BrandSpacing.xs, bottom = BrandSpacing.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs)) {
            Text(
                connection.name,
                style = MaterialTheme.typography.bodyLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                listOf(connection.network.uppercase(), connection.via, formatBytes(connection.upload + connection.download))
                    .filter { it.isNotBlank() }
                    .joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = LocalBrandPalette.current.text2,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        IconButton(onClick = onClose, modifier = if (closeTag != null) Modifier.testTag(closeTag) else Modifier) {
            Icon(
                Icons.Filled.Close,
                contentDescription = stringResource(R.string.home_close_connection, connection.name),
                tint = LocalBrandPalette.current.text3,
            )
        }
    }
}

@Composable
private fun ErrorCard(message: String) {
    val palette = LocalBrandPalette.current
    Surface(
        shape = MaterialTheme.shapes.medium,
        color = palette.dangerSoft,
        contentColor = palette.text,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.padding(BrandSpacing.md),
            verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs),
        ) {
            Text(
                stringResource(R.string.home_last_error),
                style = MaterialTheme.typography.labelMedium,
                color = palette.danger,
            )
            Text(message, style = MaterialTheme.typography.bodyMedium, color = palette.text, modifier = Modifier.testTag(NOTICE_TAG))
        }
    }
}

@Composable
internal fun statusLabel(state: String): String = stringResource(
    when (state) {
        "connected" -> R.string.status_connected
        "failed" -> R.string.status_failed
        "core_error" -> R.string.status_core_error
        else -> R.string.status_not_connected
    },
)

@Composable
internal fun routingLabel(mode: String?): String = when (mode) {
    "direct" -> stringResource(R.string.routing_direct)
    "rule" -> stringResource(R.string.routing_rule)
    "global" -> stringResource(R.string.routing_global)
    else -> mode.orEmpty()
}

/** A subscription by its host only: the address carries the user's token. */
private fun subscriptionName(url: String): String =
    runCatching { URI(url).host }.getOrNull() ?: url

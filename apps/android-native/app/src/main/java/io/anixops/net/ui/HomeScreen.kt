package io.anixops.net.ui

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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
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
) {
    val snapshot = state.snapshot
    val overview = state.overview
    Page(stringResource(R.string.nav_home), modifier) {
        ConnectionCard(overview, state.busy, state.nodeCount, actions)
        val error = state.problem()
        if (error != null) ErrorCard(error)
        // 组网, only while the engine has the mesh module (docs/mesh-ui.md, 入口与导航).
        mesh.page?.entry?.takeIf { it.available }?.let { entry -> MeshEntrySection(entry, mesh.busy, meshActions, openMesh) }
        TrafficSection(overview?.traffic)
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
            RoutingRow(snapshot?.routingMode, enabled = snapshot != null && !state.busy, onChoose = actions.setRoutingMode)
            InfoRow(
                stringResource(R.string.home_exit_ip),
                state.probe?.let { probe -> probe.exitIp?.let { listOfNotNull(it, probe.exitLocation).joinToString(" · ") } }
                    ?: stringResource(R.string.home_after_connect),
                divider = true,
                valueTag = "overview.egress_ip",
            )
        }
        if (overview?.state == "connected") {
            TrafficRankingSection(state.connectionEntries)
            ExitSplitSection(state.connectionEntries)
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
private fun TrafficSection(traffic: Traffic?) {
    Section(stringResource(R.string.home_traffic)) {
        if (traffic == null) {
            Text(
                stringResource(R.string.home_after_connect),
                style = MaterialTheme.typography.bodyMedium,
                color = LocalBrandPalette.current.text2,
                modifier = Modifier.padding(BrandSpacing.md),
            )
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
private fun ConnectionsSection(state: UiState, actions: HomeActions) {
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
        connections.take(ConnectionRows).forEachIndexed { index, connection ->
            if (index > 0) RowDivider()
            ConnectionRow(connection, onClose = { actions.closeConnection(connection.id) }, closeTag = "connections.close".takeIf { index == 0 })
        }
    }
}

/** The destinations that moved the most over the open connections. */
@Composable
private fun TrafficRankingSection(entries: List<ConnectionEntry>) {
    val ranking = topTraffic(entries)
    if (ranking.isEmpty()) return
    val top = ranking.first().bytes.toFloat()
    Section(stringResource(R.string.home_ranking), modifier = Modifier.testTag(RANKING_TAG)) {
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

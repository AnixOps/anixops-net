package io.anixops.net.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.ConnectionEntry
import io.anixops.net.core.ConnectionSnapshot
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

/** The close button's own 4 dp of reach past its icon: with this the row's trailing inset equals its leading one (G7). */
private val CloseButtonInset = BrandSpacing.md - 4.dp

/** The test tags of one row's buttons; only the first row of a list carries them. */
internal data class ConnectionRowTags(val close: String? = null, val detail: String? = null)

/**
 * One open connection with its close button. With [entry] (the full list) a second button opens how its route was
 * decided, closed at first; the caller keys the row by the connection, so the choice and the focus survive a poll.
 */
@Composable
internal fun ConnectionRow(
    connection: ConnectionSnapshot,
    onClose: () -> Unit,
    entry: ConnectionEntry? = null,
    onRedirect: (() -> Unit)? = null,
    tags: ConnectionRowTags = ConnectionRowTags(),
    initiallyOpen: Boolean = false,
) {
    var open by rememberSaveable { mutableStateOf(initiallyOpen) }
    Column {
        Row(
            modifier = Modifier
                .testTag(ROW_ITEM_TAG)
                .fillMaxWidth()
                .heightIn(min = RowMinHeight)
                .padding(start = BrandSpacing.md, end = CloseButtonInset, top = BrandSpacing.xs, bottom = BrandSpacing.xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ConnectionSummary(connection, Modifier.weight(1f))
            if (entry != null) DecisionToggle(connection.name, open, tags.detail) { open = !open }
            IconButton(onClick = onClose, modifier = tags.close?.let { Modifier.testTag(it) } ?: Modifier) {
                Icon(
                    Icons.Filled.Close,
                    contentDescription = stringResource(R.string.home_close_connection, connection.name),
                    tint = LocalBrandPalette.current.text3,
                )
            }
        }
        if (entry != null && open) {
            RouteDecisionView(entry)
            if (onRedirect != null) {
                TextButton(
                    onClick = onRedirect,
                    modifier = Modifier.padding(horizontal = BrandSpacing.xs).testTag("connections.redirect"),
                ) { Text(stringResource(R.string.environment_go)) }
            }
        }
    }
}

@Composable
private fun ConnectionSummary(connection: ConnectionSnapshot, modifier: Modifier) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs)) {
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
}

@Composable
private fun DecisionToggle(name: String, open: Boolean, tag: String?, onToggle: () -> Unit) {
    val action = stringResource(if (open) R.string.connection_trace_hide else R.string.connection_trace_show)
    IconButton(onClick = onToggle, modifier = tag?.let { Modifier.testTag(it) } ?: Modifier) {
        Icon(
            if (open) Icons.Filled.KeyboardArrowUp else Icons.Filled.KeyboardArrowDown,
            contentDescription = stringResource(R.string.connection_trace_named, action, name),
            tint = LocalBrandPalette.current.text3,
        )
    }
}

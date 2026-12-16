package io.anixops.net.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import io.anixops.net.R
import io.anixops.net.core.MeshMonitors
import io.anixops.net.core.MeshPage

/** Test tag of the 监测节点 group and of its fold button. */
const val MONITOR_GROUP_TAG = "mesh-monitors"
const val MONITOR_FOLD_TAG = "mesh-monitors-fold"

/**
 * The 监测节点 group at the end of the member list (docs/mesh-ui.md): the online monitoring service's short-lived
 * instances, folded by default (open while a search or filter matches one) with the count in the title. The
 * answer's `monitors` is built by the shared layer, which also leaves them out of the member and online counts.
 */
@Composable
internal fun MonitorGroup(page: MeshPage, monitors: MeshMonitors, detail: String?, toggle: (String) -> Unit) {
    var opened by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val open = opened ?: monitors.open
    val title = stringResource(R.string.mesh_monitors) + " · " +
        pluralStringResource(R.plurals.mesh_members_count, monitors.count, monitors.count)
    Section(
        title,
        modifier = Modifier.testTag(MONITOR_GROUP_TAG).fillMaxWidth(),
        action = {
            TextButton(onClick = { opened = !open }, modifier = Modifier.testTag(MONITOR_FOLD_TAG)) {
                Text(stringResource(if (open) R.string.mesh_fold else R.string.mesh_unfold))
            }
        },
    ) {
        if (open) {
            monitors.rows.forEachIndexed { index, row ->
                if (index > 0) RowDivider()
                MemberRow(page, row, detail == row.id) { toggle(row.id) }
            }
        }
    }
}

package io.anixops.net.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import io.anixops.net.R
import io.anixops.net.core.AgentAccess
import io.anixops.net.core.AgentAccessEntry
import io.anixops.net.core.PairedComputer
import io.anixops.net.core.PhoneMcpStatus
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.BrandType
import io.anixops.net.ui.theme.LocalBrandPalette

/** What 外部工具访问 can ask for; [scan] opens the camera, which is the app's job. */
data class ComputerAccessActions(
    val setEnabled: (Boolean) -> Unit = {},
    val setAccess: (AgentAccess) -> Unit = {},
    val scan: () -> Unit = {},
    val confirm: (PairedComputer) -> Unit = {},
    val cancelPairing: () -> Unit = {},
    val remove: (PairedComputer) -> Unit = {},
    val clearLog: () -> Unit = {},
)

private val ContentLevels = listOf("summary", "headers", "bodies")

/** 外部工具访问: the switch, what computers may do, the paired computers and what they asked (docs/mcp-mobile.md). */
@Composable
fun ComputerAccessScreen(
    state: ComputerAccessState,
    actions: ComputerAccessActions,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val status = state.status
    val ready = status != null && !state.busy
    var removing by remember { mutableStateOf<PairedComputer?>(null) }
    var clearing by remember { mutableStateOf(false) }
    Page(stringResource(R.string.computer_access), modifier, onBack = onBack) {
        Column {
            Section(null) {
                SwitchRow(
                    stringResource(R.string.computer_access_enabled),
                    stringResource(R.string.computer_access_enabled_hint),
                    checked = status?.enabled == true,
                    enabled = ready,
                    onChange = actions.setEnabled,
                    tag = "settings.mcp.enabled",
                )
            }
            Note(statusText(status))
        }
        PermissionsSection(status?.access ?: AgentAccess(), ready, actions.setAccess)
        Column {
            Section(
                stringResource(R.string.computer_paired_title),
                action = {
                    TextButton(
                        onClick = actions.scan,
                        enabled = ready && !state.connecting,
                        modifier = Modifier.testTag("settings.mcp.pair"),
                    ) { Text(stringResource(R.string.computer_pair)) }
                },
            ) {
                val computers = status?.computers.orEmpty()
                if (computers.isEmpty()) {
                    EmptyRow(stringResource(if (status == null) R.string.computer_reading else R.string.computer_none))
                } else {
                    FoldedList(computers) { computer -> ComputerRow(computer, ready) { removing = computer } }
                }
            }
            Note(stringResource(if (state.connecting) R.string.computer_connecting else R.string.computer_pair_hint))
        }
        LogSection(state.log, ready) { clearing = true }
    }
    status?.pending?.let { computer ->
        AlertDialog(
            onDismissRequest = actions.cancelPairing,
            title = { Text(stringResource(R.string.computer_pair_confirm_title, computer.name)) },
            text = { Text(stringResource(R.string.computer_pair_confirm_body, fingerprint(computer.id))) },
            confirmButton = {
                TextButton(onClick = { actions.confirm(computer) }, enabled = !state.busy) {
                    Text(stringResource(R.string.computer_pair_confirm))
                }
            },
            dismissButton = {
                TextButton(onClick = actions.cancelPairing, enabled = !state.busy) { Text(stringResource(R.string.action_cancel)) }
            },
        )
    }
    removing?.let { computer ->
        ConfirmDialog(
            stringResource(R.string.computer_remove_confirm, computer.name),
            onConfirm = {
                removing = null
                actions.remove(computer)
            },
            onDismiss = { removing = null },
        )
    }
    if (clearing) {
        AlertDialog(
            onDismissRequest = { clearing = false },
            title = { Text(stringResource(R.string.computer_log_clear_confirm)) },
            confirmButton = {
                TextButton(
                    onClick = {
                        clearing = false
                        actions.clearLog()
                    },
                ) { Text(stringResource(R.string.computer_log_clear), color = LocalBrandPalette.current.danger) }
            },
            dismissButton = { TextButton(onClick = { clearing = false }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }
}

/** Whether a computer can reach the phone now, and why not. */
@Composable
private fun statusText(status: PhoneMcpStatus?): String = when {
    status == null -> stringResource(R.string.computer_reading)
    status.error != null -> stringResource(R.string.computer_status_error, status.error.orEmpty())
    !status.enabled -> stringResource(R.string.computer_status_off)
    status.computers.isEmpty() -> stringResource(R.string.computer_status_unpaired)
    status.listening -> stringResource(R.string.computer_status_listening, (status.port ?: 0).toString())
    else -> stringResource(R.string.computer_status_waiting)
}

@Composable
private fun PermissionsSection(access: AgentAccess, enabled: Boolean, setAccess: (AgentAccess) -> Unit) {
    Section(stringResource(R.string.computer_permissions)) {
        SwitchRow(
            stringResource(R.string.computer_read),
            stringResource(R.string.computer_read_hint),
            checked = access.read,
            enabled = enabled,
            onChange = { setAccess(access.copy(read = it, act = access.act && it)) },
            tag = "settings.mcp.read",
        )
        RowDivider()
        SwitchRow(
            stringResource(R.string.computer_act),
            stringResource(R.string.computer_act_hint),
            checked = access.act,
            enabled = enabled && access.read,
            onChange = { setAccess(access.copy(act = it)) },
            tag = "settings.mcp.act",
        )
        var choosing by remember { mutableStateOf(false) }
        Box {
            InfoRow(
                stringResource(R.string.computer_content),
                stringResource(contentLabel(access.content)),
                divider = true,
                onClick = { choosing = true },
                enabled = enabled && access.read,
                tag = "settings.mcp.content",
            )
            DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                ContentLevels.forEach { level ->
                    DropdownMenuItem(
                        text = { Text(stringResource(contentLabel(level))) },
                        trailingIcon = { if (level == access.content) Icon(Icons.Filled.Check, contentDescription = null) },
                        onClick = {
                            choosing = false
                            if (level != access.content) setAccess(access.copy(content = level))
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun EmptyRow(text: String) {
    Row(
        Modifier.testTag(ROW_TAG).fillMaxWidth().heightIn(min = RowMinHeight).padding(horizontal = BrandSpacing.md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, style = MaterialTheme.typography.bodyLarge, color = LocalBrandPalette.current.text2)
    }
}

@Composable
private fun ComputerRow(computer: PairedComputer, enabled: Boolean, onRemove: () -> Unit) {
    Row(
        Modifier.testTag(ROW_TAG).fillMaxWidth().heightIn(min = RowMinHeight).padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
    ) {
        OpticalColumn(computer.name, Modifier.weight(1f), spacing = BrandSpacing.xxs) {
            Text(computer.name, style = MaterialTheme.typography.bodyLarge)
            Text(
                stringResource(R.string.computer_fingerprint, fingerprint(computer.id)),
                style = MaterialTheme.typography.bodySmall,
                fontFamily = BrandType.mono,
                color = LocalBrandPalette.current.text2,
            )
        }
        IconButton(onClick = onRemove, enabled = enabled) {
            Icon(Icons.Filled.Delete, contentDescription = stringResource(R.string.computer_remove, computer.name))
        }
    }
}

/** The newest first; each line says which computer, what it asked, what came of it and when. */
@Composable
private fun LogSection(log: List<AgentAccessEntry>?, enabled: Boolean, onClear: () -> Unit) {
    val locale = LocalConfiguration.current.locales[0]
    Column {
        Section(
            stringResource(R.string.computer_log),
            modifier = Modifier.testTag("settings.mcp.log"),
            action = if (log.isNullOrEmpty()) {
                null
            } else {
                { TextButton(onClick = onClear, enabled = enabled) { Text(stringResource(R.string.computer_log_clear)) } }
            },
        ) {
            if (log.isNullOrEmpty()) {
                EmptyRow(stringResource(if (log == null) R.string.computer_reading else R.string.computer_log_empty))
            } else {
                FoldedList(log.asReversed()) { entry ->
                    val title = stringResource(
                        R.string.computer_log_entry,
                        entry.computer ?: stringResource(R.string.computer_this_phone),
                        callText(entry.call),
                    )
                    OpticalColumn(
                        title,
                        Modifier.testTag(ROW_TAG).fillMaxWidth().padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs),
                        spacing = BrandSpacing.xxs,
                    ) {
                        Text(title, style = MaterialTheme.typography.bodyLarge)
                        Text(
                            stringResource(
                                R.string.computer_log_detail,
                                outcomeText(entry.outcome),
                                formatTime(entry.atMillis, locale),
                            ),
                            style = MaterialTheme.typography.bodySmall,
                            color = LocalBrandPalette.current.text2,
                        )
                    }
                }
            }
        }
        Note(stringResource(R.string.computer_log_note))
    }
}

/** A request's name (`AccessEntry.call`); a request without one of its own is shown as the client names it. */
@Composable
private fun callText(call: String): String = when (call) {
    "status" -> stringResource(R.string.computer_call_status)
    "nodes" -> stringResource(R.string.computer_call_nodes)
    "logs" -> stringResource(R.string.computer_call_logs)
    "connect" -> stringResource(R.string.computer_action_connect)
    "disconnect" -> stringResource(R.string.computer_action_disconnect)
    "set_mode" -> stringResource(R.string.computer_call_set_mode)
    "select_node" -> stringResource(R.string.computer_call_select_node)
    "test_node_delays" -> stringResource(R.string.computer_action_test_node_delays)
    "set_capture" -> stringResource(R.string.computer_call_set_capture)
    "clear_capture" -> stringResource(R.string.computer_action_clear_capture)
    "close_connection" -> stringResource(R.string.computer_call_close_connection)
    else -> stringResource(R.string.computer_call_read, call)
}

@Composable
private fun outcomeText(outcome: String): String = stringResource(
    when (outcome) {
        "allowed" -> R.string.computer_outcome_allowed
        "granted" -> R.string.computer_outcome_granted
        "denied" -> R.string.computer_outcome_denied
        "no_answer" -> R.string.computer_outcome_no_answer
        else -> R.string.computer_outcome_refused
    },
)

@StringRes
private fun contentLabel(content: String): Int = when (content) {
    "headers" -> R.string.computer_content_headers
    "bodies" -> R.string.computer_content_bodies
    else -> R.string.computer_content_summary
}

/** The start of a certificate's fingerprint, enough to tell two computers of one name apart. */
internal fun fingerprint(id: String): String = id.take(FINGERPRINT_SHOWN)

private const val FINGERPRINT_SHOWN = 12

package io.anixops.net.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.window.DialogProperties
import io.anixops.net.R
import io.anixops.net.platform.ComputerAction
import io.anixops.net.platform.ComputerRequest
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette
import kotlinx.coroutines.delay

/** 允许 takes a tap only this long after a question appears, so that a tap meant for what was there before does not allow. */
internal const val CONFIRM_ARM_MILLIS = 1_000L

internal const val CONFIRM_ALLOW_TAG = "computer.confirm.allow"
internal const val CONFIRM_GRANT_TAG = "computer.confirm.grant"

/**
 * A paired computer asks for [request]'s action (docs/mcp-mobile.md). Back refuses; a tap outside does nothing.
 * Taps are dropped while another app draws over the dialog.
 */
@Composable
fun ComputerConfirmDialog(request: ComputerRequest, onAnswer: (allow: Boolean, forKind: Boolean) -> Unit) {
    // A question of its own each time: nothing chosen or armed carries over to the next one.
    key(request.id) {
        var forKind by remember { mutableStateOf(false) }
        var armed by remember { mutableStateOf(false) }
        LaunchedEffect(Unit) {
            delay(CONFIRM_ARM_MILLIS)
            armed = true
        }
        AlertDialog(
            onDismissRequest = { onAnswer(false, false) },
            properties = DialogProperties(dismissOnClickOutside = false),
            title = { Text(stringResource(R.string.computer_confirm_title, request.computerName)) },
            text = {
                val view = LocalView.current
                DisposableEffect(view) {
                    view.rootView.filterTouchesWhenObscured = true
                    onDispose {}
                }
                Column(verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm)) {
                    Text(actionText(request.action), style = MaterialTheme.typography.bodyLarge)
                    Row(
                        Modifier
                            .testTag(CONFIRM_GRANT_TAG)
                            .fillMaxWidth()
                            .heightIn(min = RowMinHeight)
                            .toggleable(value = forKind, role = Role.Switch, onValueChange = { forKind = it }),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
                    ) {
                        Text(
                            stringResource(R.string.computer_confirm_grant),
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.weight(1f),
                        )
                        Switch(checked = forKind, onCheckedChange = null)
                    }
                    Text(
                        stringResource(R.string.computer_confirm_note),
                        style = MaterialTheme.typography.bodySmall,
                        color = LocalBrandPalette.current.text2,
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = { onAnswer(true, forKind) },
                    enabled = armed,
                    modifier = Modifier.testTag(CONFIRM_ALLOW_TAG),
                ) { Text(stringResource(R.string.action_allow)) }
            },
            dismissButton = {
                TextButton(onClick = { onAnswer(false, false) }) { Text(stringResource(R.string.computer_confirm_deny)) }
            },
        )
    }
}

@Composable
private fun actionText(action: ComputerAction): String = when (action.kind) {
    "connect" -> stringResource(R.string.computer_action_connect)
    "disconnect" -> stringResource(R.string.computer_action_disconnect)
    "set_mode" -> stringResource(
        R.string.computer_action_set_mode,
        stringResource(
            when (action.mode) {
                "global" -> R.string.routing_global
                "direct" -> R.string.routing_direct
                else -> R.string.routing_rule
            },
        ),
    )
    "select_node" -> action.group?.let { stringResource(R.string.computer_action_select_node_group, it, action.node.orEmpty()) }
        ?: stringResource(R.string.computer_action_select_node, action.node.orEmpty())
    "test_node_delays" -> stringResource(R.string.computer_action_test_node_delays)
    "set_capture" -> stringResource(
        if (action.enabled == true) R.string.computer_action_capture_start else R.string.computer_action_capture_stop,
    )
    "clear_capture" -> stringResource(R.string.computer_action_clear_capture)
    "close_connection" -> stringResource(R.string.computer_action_close_connection, (action.connection ?: 0L).toString())
    // A kind this app does not know is shown as the client names it, never as one it does.
    else -> action.kind
}

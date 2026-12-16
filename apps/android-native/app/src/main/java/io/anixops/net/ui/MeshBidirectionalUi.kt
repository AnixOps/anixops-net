package io.anixops.net.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.MeshBidirectional
import io.anixops.net.core.MeshBidirectionalRow
import io.anixops.net.core.MeshGrant
import io.anixops.net.core.MeshPage
import io.anixops.net.core.MeshWaypointEdit
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.BrandType
import io.anixops.net.ui.theme.LocalBrandPalette

// 双向路径 and 「作为双向途经点」 (docs/mesh-ui.md, 路径 and 本机): what the shared layer answers in `view.mesh_bidirectional`,
// drawn. The state, the reasons and what becomes of new connections are the shared layer's catalogue keys; this file
// only maps them to the app's strings.

internal const val MESH_BOTH_SWITCH_TAG = "mesh-path-bidirectional"
internal const val MESH_WAYPOINT_TAG = "mesh-waypoint"
internal const val MESH_GRANT_ADD_TAG = "mesh-grant-add"
internal const val MESH_GRANT_UNDO_TAG = "mesh-grant-undo"
internal const val MESH_GRANT_TAG = "mesh-grant"

/** The catalogue keys the shared layer answers with, and the app's strings for them. */
private val Words: Map<String, Int> = mapOf(
    "mesh.path.bidirectional" to R.string.mesh_path_bidirectional,
    "mesh.path.bidirectional_active" to R.string.mesh_path_bidirectional_active,
    "mesh.path.bidirectional_fallback" to R.string.mesh_path_bidirectional_fallback,
    "mesh.path.bidirectional_locked" to R.string.mesh_path_bidirectional_locked,
    "mesh.path.bidirectional_source" to R.string.mesh_path_bidirectional_source,
    "mesh.path.bidirectional_bridge" to R.string.mesh_path_bidirectional_bridge,
    "mesh.path.bidirectional_reply" to R.string.mesh_path_bidirectional_reply,
    "mesh.path.bidirectional_mtu" to R.string.mesh_path_bidirectional_mtu,
    "mesh.path.bidirectional_default" to R.string.mesh_path_bidirectional_default,
    "mesh.path.bidirectional_rejected" to R.string.mesh_path_bidirectional_rejected,
    "mesh.path.bidirectional_unsupported" to R.string.mesh_path_bidirectional_unsupported,
    "mesh.path.bidirectional_denied" to R.string.mesh_path_bidirectional_denied,
    "mesh.path.bidirectional_unavailable" to R.string.mesh_path_bidirectional_unavailable,
    "mesh.path.bidirectional_capacity" to R.string.mesh_path_bidirectional_capacity,
    "mesh.path.scoped" to R.string.mesh_path_scoped,
    "mesh.path.mixed" to R.string.mesh_path_mixed,
    "mesh.path.state_unknown" to R.string.mesh_path_state_unknown,
    "mesh.path.untracked" to R.string.mesh_path_untracked,
    "mesh.path.pending" to R.string.mesh_path_pending,
    "mesh.mark.first_hop_only" to R.string.mesh_first_hop_only,
    "mesh.path.hop_limit" to R.string.mesh_hop_limit,
    "mesh.path.no_echo" to R.string.mesh_member_no_echo,
    "mesh.path.pending_timeout" to R.string.mesh_member_pending_timeout,
    "mesh.path.no_forward" to R.string.mesh_member_no_forward,
    "mesh.path.unreachable" to R.string.mesh_member_unreachable,
)

/** The words of a catalogue [key], with the [member]'s name filled in; null for a key the app has no words for. */
@Composable
internal fun meshWord(key: String?, member: String? = null): String? {
    val id = key?.let(Words::get) ?: return null
    return if (member != null) stringResource(id, member) else stringResource(id)
}

/** The words of a refusal of the 「双向」 paths and the waypoint setting; null for any other code. */
@StringRes
internal fun bidirectionalFailure(code: String?): Int? = when (code) {
    "bidirectional_invalid" -> R.string.mesh_failure_bidirectional_invalid
    "bidirectional_unsupported" -> R.string.mesh_failure_bidirectional_unsupported
    "waypoint_unsupported" -> R.string.mesh_failure_waypoint_unsupported
    "waypoint_invalid" -> R.string.mesh_failure_waypoint_invalid
    "waypoint_not_secure" -> R.string.mesh_failure_waypoint_not_secure
    "waypoint_not_full" -> R.string.mesh_failure_waypoint_not_full
    "waypoint_relay_off" -> R.string.mesh_failure_waypoint_relay_off
    "waypoint_forward_off" -> R.string.mesh_failure_waypoint_forward_off
    "waypoint_not_saved" -> R.string.mesh_failure_waypoint_not_saved
    "waypoint_not_restored" -> R.string.mesh_failure_waypoint_not_restored
    else -> null
}

// The path rows.

/** The state word of a bidirectional path and its colour. */
@Composable
internal fun bidirectionalState(row: MeshBidirectionalRow): Pair<String, Color> {
    val palette = LocalBrandPalette.current
    val color = when (row.tone) {
        "good" -> palette.success
        "warning" -> palette.amberText
        else -> palette.text2
    }
    return (meshWord(row.stateKey) ?: stringResource(R.string.mesh_path_state_unknown)) to color
}

/**
 * What follows the state of a bidirectional path, one line each: the reason, what becomes of new connections, the
 * results by gateway, that nothing is confirmed yet, and that the engine cannot change the path. Then the explanations
 * (source, bridge, reply, MTU) behind 「说明」.
 */
@Composable
internal fun BidirectionalDetail(row: MeshBidirectionalRow) {
    val palette = LocalBrandPalette.current
    val lines = mutableListOf<String>()
    meshWord(row.problem?.key, row.problem?.member)?.let { lines += it }
    meshWord(row.consequence)?.let { lines += it }
    for (gateway in row.destinations) {
        val name = gateway.gateway ?: stringResource(R.string.mesh_path_gateway_unknown)
        lines += stringResource(R.string.mesh_path_destination_summary, name, gateway.active.toString(), gateway.fallback.toString())
        // 「双向不可用」 once for the gateway, then each result's reason and what becomes of its new connections.
        gateway.problems.firstOrNull()?.let { meshWord(it.state) }?.let { lines += it }
        for (problem in gateway.problems) {
            meshWord(problem.key, problem.member)?.let { lines += stringResource(R.string.mesh_path_destination_problem, it, problem.count.toString()) }
            meshWord(problem.consequence)?.let { lines += it }
        }
    }
    meshWord(row.untracked)?.let { lines += it }
    meshWord(row.locked)?.let { lines += it }
    val notes = row.notes.mapNotNull { meshWord(it) }
    var open by rememberSaveable(row.id) { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs)) {
        lines.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = palette.text2) }
        if (notes.isNotEmpty()) {
            TextButton(onClick = { open = !open }, modifier = Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.mesh_path_notes)) }
            if (open) notes.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = palette.text2) }
        }
    }
}

// The add path form.

/**
 * The 「双向」 switch of the add path form with what to know before turning it on: where the peer sees the traffic come
 * from, the bridge's address for an external host ([bridge]), how the replies return, and the MTU. Instant, so a switch.
 */
@Composable
internal fun BidirectionalOption(checked: Boolean, bridge: Boolean, onChange: (Boolean) -> Unit) {
    Section(null) {
        SwitchRow(stringResource(R.string.mesh_path_bidirectional), null, checked, enabled = true, tag = MESH_BOTH_SWITCH_TAG, onChange = onChange)
    }
    val keys = listOf("mesh.path.bidirectional_source") +
        (if (bridge) listOf("mesh.path.bidirectional_bridge") else emptyList()) +
        listOf("mesh.path.bidirectional_reply", "mesh.path.bidirectional_mtu")
    Note(keys.mapNotNull { meshWord(it) }.joinToString("\n"))
}

// The waypoint setting.

/**
 * 「作为双向途经点」 (docs/mesh-ui.md, 本机): the switch, then the grants: a verified member and the one address or
 * subnet it may reach through this device. Nothing is drawn where the shared layer does not offer it (this device is
 * not a full node, the network does not run, or the engine lacks the command and nothing makes it read-only).
 */
@Composable
internal fun MeshWaypointSection(page: MeshPage, state: MeshState, actions: MeshActions) {
    val both: MeshBidirectional = page.bidirectional?.takeIf { it.waypointShown } ?: return
    val waypoint = both.waypoint
    var adding by rememberSaveable { mutableStateOf(false) }
    val palette = LocalBrandPalette.current
    state.removedGrant?.let { removed ->
        val name = removed.grant.name ?: stringResource(R.string.mesh_waypoint_key_unknown)
        Row(Modifier.fillMaxWidth().padding(start = BrandSpacing.md, end = BrandSpacing.xs), verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.mesh_waypoint_grant_removed, name, removed.grant.target),
                style = MaterialTheme.typography.bodyMedium,
                color = palette.text2,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = actions.undoGrantRemoval, enabled = !state.busy, modifier = Modifier.testTag(MESH_GRANT_UNDO_TAG)) {
                Text(stringResource(R.string.mesh_undo))
            }
        }
    }
    Section(null) {
        SwitchRow(
            stringResource(R.string.mesh_waypoint_title),
            waypointSentence(waypoint.sentenceKey),
            waypoint.enabled,
            enabled = waypoint.canSwitch && !state.busy,
            tag = MESH_WAYPOINT_TAG,
            onChange = actions.setWaypoint,
        )
    }
    if (waypoint.grants.isNotEmpty() || waypoint.canEdit) {
        Section(
            stringResource(R.string.mesh_waypoint_grants),
            action = if (waypoint.canEdit) ({
                TextButton(onClick = { adding = true }, enabled = !state.busy, modifier = Modifier.testTag(MESH_GRANT_ADD_TAG)) {
                    Text(stringResource(R.string.mesh_waypoint_grant_add))
                }
            }) else null,
        ) {
            if (waypoint.grants.isEmpty()) Note(stringResource(R.string.mesh_waypoint_grant_none))
            FoldedList(waypoint.grants.withIndex().toList(), collapsed = MeshWaypointEdit.GRANTS_FOLDED) { (place, grant) ->
                GrantRow(grant, if (waypoint.canEdit) ({ actions.removeGrant(place) }) else null, enabled = !state.busy)
            }
        }
        Note(stringResource(R.string.mesh_waypoint_revoke_note))
    }
    if (adding) {
        GrantDialog(both, state.busy, close = { adding = false }, add = { grant ->
            adding = false
            actions.addGrant(grant)
        })
    }
}

@Composable
private fun waypointSentence(key: String): String? = when (key) {
    "mesh.waypoint.note" -> stringResource(R.string.mesh_waypoint_note)
    "mesh.waypoint.managed" -> stringResource(R.string.mesh_waypoint_managed)
    "mesh.waypoint.not_saved" -> stringResource(R.string.mesh_waypoint_not_saved)
    "mesh.waypoint.blocker_not_full" -> stringResource(R.string.mesh_waypoint_blocker_not_full)
    "mesh.waypoint.blocker_not_secure" -> stringResource(R.string.mesh_waypoint_blocker_not_secure)
    "mesh.waypoint.blocker_relay_off" -> stringResource(R.string.mesh_waypoint_blocker_relay_off)
    "mesh.waypoint.blocker_forward_off" -> stringResource(R.string.mesh_waypoint_blocker_forward_off)
    else -> null
}

/** A grant: the member's name (or the sentence for a key whose member is not there) and the target in monospace, then 「移除授权」. */
@Composable
private fun GrantRow(grant: MeshGrant, remove: (() -> Unit)?, enabled: Boolean) {
    val name = grant.name ?: stringResource(R.string.mesh_waypoint_key_unknown)
    Row(
        Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .padding(start = BrandSpacing.md, end = if (remove != null) BrandSpacing.xxs else BrandSpacing.md),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
    ) {
        Text(
            name,
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).padding(vertical = BrandSpacing.sm).testTag(MESH_GRANT_TAG),
        )
        Text(grant.target, style = MaterialTheme.typography.bodyMedium, fontFamily = BrandType.mono, color = LocalBrandPalette.current.text2)
        if (remove != null) {
            val label = stringResource(R.string.mesh_grant_remove_for, name, grant.target)
            IconButton(onClick = remove, enabled = enabled, modifier = Modifier.semantics { contentDescription = label }) {
                Icon(Icons.Filled.Close, contentDescription = null, tint = LocalBrandPalette.current.text2)
            }
        }
    }
}

/** 「添加授权」: a member with a verified key and the target; whether the grant is valid is the core's, which says why not. */
@Composable
private fun GrantDialog(both: MeshBidirectional, busy: Boolean, close: () -> Unit, add: (MeshGrant) -> Unit) {
    val members = both.waypoint.members.filter { !it.key.isNullOrEmpty() }
    var key by rememberSaveable { mutableStateOf(members.firstOrNull()?.key.orEmpty()) }
    var target by rememberSaveable { mutableStateOf("") }
    var discarding by remember { mutableStateOf(false) }
    val grant = MeshWaypointEdit.newGrant(members.firstOrNull { it.key == key }, target)
    val leave = { if (target.isBlank()) close() else discarding = true }
    AlertDialog(
        onDismissRequest = leave,
        title = { Text(stringResource(R.string.mesh_waypoint_grant_add)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm)) {
                Picker(
                    label = stringResource(R.string.mesh_waypoint_member),
                    value = members.firstOrNull { it.key == key }?.name.orEmpty(),
                    options = members.map { it.key.orEmpty() to it.name },
                ) { key = it }
                OutlinedTextField(
                    value = target,
                    onValueChange = { target = it },
                    singleLine = true,
                    textStyle = TextStyle(fontFamily = BrandType.mono),
                    label = { Text(stringResource(R.string.mesh_waypoint_target)) },
                    supportingText = { Text(stringResource(R.string.mesh_waypoint_target_hint)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                if (members.isEmpty()) Note(stringResource(R.string.mesh_waypoint_no_verified))
            }
        },
        confirmButton = {
            TextButton(onClick = { grant?.let(add) }, enabled = grant != null && !busy) { Text(stringResource(R.string.mesh_waypoint_grant_add)) }
        },
        dismissButton = { TextButton(onClick = leave) { Text(stringResource(R.string.action_cancel)) } },
    )
    if (discarding) {
        AlertDialog(
            onDismissRequest = { discarding = false },
            title = { Text(stringResource(R.string.mesh_edit_discard_title)) },
            confirmButton = {
                TextButton(onClick = close) { Text(stringResource(R.string.mesh_edit_discard), color = LocalBrandPalette.current.danger) }
            },
            dismissButton = { TextButton(onClick = { discarding = false }) { Text(stringResource(R.string.mesh_edit_continue)) } },
        )
    }
}

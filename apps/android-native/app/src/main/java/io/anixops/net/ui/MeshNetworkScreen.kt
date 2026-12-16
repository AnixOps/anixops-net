package io.anixops.net.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.MeshAddressPlan
import io.anixops.net.core.MeshNetworkDraft
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

internal const val MESH_ADD_JOIN_TAG = "mesh-add-join"
internal const val MESH_EDIT_SAVE_TAG = "mesh-edit-save"
internal const val MESH_ADD_RANGE_TAG = "mesh.add.range"
internal const val MESH_ADD_DNS_TAG = "mesh.add.dns"

/**
 * 添加网络 (docs/mesh-ui.md): name, secret, peers, virtual address and encryption; the region is assigned by the
 * network. The primary action 加入 spans the width at the end (P3). [taken] are the saved networks' names, which a
 * new network may not reuse. The address and range fields are read by the shared view: [askPlan] asks after every
 * change and [plan] is its latest answer, and 加入 stays off until the answer fits the fields.
 */
@Composable
fun MeshNetworkScreen(
    taken: Set<String>,
    plan: MeshAddPlan?,
    askPlan: (MeshNetworkDraft) -> Unit,
    join: (MeshNetworkDraft) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var name by rememberSaveable { mutableStateOf("") }
    var secret by rememberSaveable { mutableStateOf("") }
    var peers by rememberSaveable { mutableStateOf("") }
    var address by rememberSaveable { mutableStateOf("") }
    var range by rememberSaveable { mutableStateOf("") }
    // A network added here starts with internal domain names on.
    var dns by rememberSaveable { mutableStateOf(true) }
    // Null until the user taps a mode: nothing is preselected.
    var forwardSecrecy by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val draft = MeshNetworkDraft(name, secret, peers, address, forwardSecrecy, range = range, dns = dns)
    val duplicate = draft.networkName in taken
    val read = plan?.takeIf { it.matches(draft) }?.plan
    LaunchedEffect(address, range, forwardSecrecy) { askPlan(draft) }
    BackTo(onBack)
    Page(stringResource(R.string.mesh_add_network), modifier, onBack = onBack) {
        MeshNetworkFields(draft, editing = false, enabled = true, plan = read) {
            name = it.name
            secret = it.secret
            peers = it.peers
            address = it.address
            range = it.range
            dns = it.dns
            forwardSecrecy = it.forwardSecrecy
        }
        val typed = draft.problem(read)
        val problem = when {
            typed is MeshNetworkDraft.Problem.Peer -> problemText(typed)
            typed == MeshNetworkDraft.Problem.Name && name.isNotBlank() -> problemText(typed)
            typed == MeshNetworkDraft.Problem.EncryptionMissing -> problemText(typed)
            typed == MeshNetworkDraft.Problem.AddressUnreadable -> problemText(typed)
            duplicate -> stringResource(R.string.mesh_add_duplicate)
            else -> null
        }
        problem?.let { Text(it, color = LocalBrandPalette.current.danger) }
        Button(
            onClick = { join(draft) },
            enabled = draft.problem(read) == null && !duplicate,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag(MESH_ADD_JOIN_TAG),
        ) { Text(stringResource(R.string.mesh_join)) }
    }
}

@Composable
internal fun MeshEditNetworkScreen(state: MeshNetworkEdit, actions: MeshActions, modifier: Modifier = Modifier) {
    val draft = state.draft ?: return
    var discarding by remember { mutableStateOf(false) }
    val close = {
        if (!state.pending) {
            if (state.review?.changed ?: (draft != state.initial)) discarding = true else actions.closeNetworkEdit()
        }
    }
    BackTo(close)
    Page(stringResource(R.string.mesh_edit_title, state.network), modifier, onBack = close, backEnabled = !state.pending) {
        MeshNetworkFields(
            draft,
            editing = true,
            enabled = !state.pending,
            plan = state.review?.plan,
            onChange = actions.updateNetworkEdit,
        )
        val problem = state.review?.problem(draft)
        if (problem !in AddressProblems) {
            problemText(problem)?.let { Text(it, color = LocalBrandPalette.current.danger) }
        }
        val refusal = state.targetRefusal ?: state.refusal
        if (refusal != null) {
            MeshEditNotice(
                refusal.code,
                retry = if (refusal.code == "edit_review_failed") ({ actions.updateNetworkEdit(draft) }) else null,
                fallback = R.string.mesh_edit_save_failed,
            )
        }
        Note(stringResource(R.string.mesh_edit_reconnect))
        Button(
            onClick = actions.saveNetworkEdit,
            enabled = state.canSave,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag(MESH_EDIT_SAVE_TAG),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs), verticalAlignment = Alignment.CenterVertically) {
                if (state.progress) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Text(stringResource(if (state.slow) R.string.mesh_edit_saving else R.string.action_save))
            }
        }
        TextButton(onClick = close, enabled = !state.pending, modifier = Modifier.fillMaxWidth()) {
            Text(stringResource(R.string.action_cancel))
        }
    }
    if (discarding) {
        AlertDialog(
            onDismissRequest = { discarding = false },
            title = { Text(stringResource(R.string.mesh_edit_discard_title)) },
            confirmButton = {
                TextButton(onClick = actions.closeNetworkEdit) {
                    Text(stringResource(R.string.mesh_edit_discard), color = LocalBrandPalette.current.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { discarding = false }) { Text(stringResource(R.string.mesh_edit_continue)) }
            },
        )
    }
}

@Composable
private fun MeshNetworkFields(
    draft: MeshNetworkDraft,
    editing: Boolean,
    enabled: Boolean,
    plan: MeshAddressPlan?,
    onChange: (MeshNetworkDraft) -> Unit,
) {
    if (!editing) {
        OutlinedTextField(
            value = draft.name,
            onValueChange = { onChange(draft.copy(name = it)) },
            singleLine = true,
            label = { Text(stringResource(R.string.mesh_add_name)) },
            modifier = Modifier.fillMaxWidth(),
        )
    }
    OutlinedTextField(
        value = draft.secret,
        onValueChange = { onChange(draft.copy(secret = it)) },
        enabled = enabled,
        singleLine = true,
        label = { Text(stringResource(R.string.mesh_add_secret)) },
        visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        supportingText = if (editing) ({ Text(stringResource(R.string.mesh_edit_keep_secret)) }) else null,
        modifier = Modifier.fillMaxWidth(),
    )
    OutlinedTextField(
        value = draft.peers,
        onValueChange = { onChange(draft.copy(peers = it)) },
        enabled = enabled,
        minLines = 2,
        label = { Text(stringResource(R.string.mesh_add_peers)) },
        placeholder = { Text(PEER_EXAMPLE) },
        supportingText = { Text(stringResource(R.string.mesh_add_peers_hint)) },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        modifier = Modifier.fillMaxWidth(),
    )
    // The sentence under the address and whether the kernel takes a blank address come from the shared view; before
    // its first answer (and for a kernel that does not take one) the address is required.
    val autoAddress = plan?.autoAddress ?: (editing && draft.autoAddress)
    val problem = plan?.problem
    val addressError = problem == "address" || problem == "auto_needs_standard" || (editing && problem == "address_missing")
    OutlinedTextField(
        value = draft.address,
        onValueChange = { onChange(draft.copy(address = it)) },
        enabled = enabled,
        singleLine = true,
        label = { Text(stringResource(R.string.mesh_address)) },
        placeholder = { Text(ADDRESS_EXAMPLE) },
        isError = addressError,
        supportingText = {
            Text(
                stringResource(
                    when {
                        problem == "address" -> R.string.mesh_add_problem_address
                        problem == "auto_needs_standard" -> R.string.mesh_add_problem_auto_needs_standard
                        editing && problem == "address_missing" -> R.string.mesh_add_problem_address_missing
                        plan?.hintId == "mesh.add.address_hint" -> R.string.mesh_add_address_hint
                        else -> R.string.mesh_add_address_hint_required
                    },
                ),
            )
        },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        modifier = Modifier.fillMaxWidth(),
    )
    // The range of an automatic address: only where the kernel assigns addresses.
    if (autoAddress) {
        val rangeError = problem == "range" || problem == "range_with_address"
        OutlinedTextField(
            value = draft.range,
            onValueChange = { onChange(draft.copy(range = it)) },
            enabled = enabled,
            singleLine = true,
            label = { Text(stringResource(R.string.mesh_add_range)) },
            placeholder = { Text(RANGE_EXAMPLE) },
            isError = rangeError,
            supportingText = {
                Text(
                    stringResource(
                        when (problem) {
                            "range" -> R.string.mesh_add_problem_range
                            "range_with_address" -> R.string.mesh_add_problem_range_with_address
                            else -> R.string.mesh_add_range_hint
                        },
                    ),
                )
            },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
            modifier = Modifier.fillMaxWidth().testTag(MESH_ADD_RANGE_TAG),
        )
    }
    Text(stringResource(R.string.mesh_security))
    SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
        val options = listOf(
            true to stringResource(R.string.mesh_security_forward),
            false to stringResource(R.string.mesh_add_standard),
        )
        options.forEachIndexed { index, (value, label) ->
            SegmentedButton(
                selected = value == draft.forwardSecrecy,
                enabled = enabled,
                onClick = { onChange(draft.copy(forwardSecrecy = value)) },
                shape = SegmentedButtonDefaults.itemShape(index, options.size),
            ) { Text(label) }
        }
    }
    if (draft.forwardSecrecy == false) Note(stringResource(R.string.mesh_add_standard_note))
    // Instant-effect setting of the new network: a native switch, on unless the user turns it off. The saved
    // networks' switch is in their settings, not in this form.
    if (!editing) {
        val label = stringResource(R.string.mesh_add_dns)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .testTag(MESH_ADD_DNS_TAG)
                .toggleable(value = draft.dns, enabled = enabled, role = Role.Switch) { onChange(draft.copy(dns = it)) },
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label)
            Switch(checked = draft.dns, onCheckedChange = null, enabled = enabled)
        }
    }
}

private val AddressProblems = setOf(
    MeshNetworkDraft.Problem.Address,
    MeshNetworkDraft.Problem.AddressMissing,
    MeshNetworkDraft.Problem.Range,
    MeshNetworkDraft.Problem.RangeWithAddress,
    MeshNetworkDraft.Problem.AutoNeedsStandard,
    MeshNetworkDraft.Problem.AddressPending,
)

private const val PEER_EXAMPLE = "203.0.113.10:11010"
private const val ADDRESS_EXAMPLE = "192.0.2.5/24"
private const val RANGE_EXAMPLE = "10.88.0.0/24"

@Composable
private fun problemText(problem: MeshNetworkDraft.Problem?): String? = when (problem) {
    null -> null
    MeshNetworkDraft.Problem.Name -> stringResource(R.string.mesh_add_problem_name)
    MeshNetworkDraft.Problem.Secret -> stringResource(R.string.mesh_add_problem_secret)
    MeshNetworkDraft.Problem.Peers -> stringResource(R.string.mesh_add_problem_peers)
    is MeshNetworkDraft.Problem.Peer -> stringResource(R.string.mesh_add_problem_peer, problem.line)
    MeshNetworkDraft.Problem.AddressMissing -> stringResource(R.string.mesh_add_problem_address_missing)
    MeshNetworkDraft.Problem.Address -> stringResource(R.string.mesh_add_problem_address)
    MeshNetworkDraft.Problem.Range -> stringResource(R.string.mesh_add_problem_range)
    MeshNetworkDraft.Problem.RangeWithAddress -> stringResource(R.string.mesh_add_problem_range_with_address)
    MeshNetworkDraft.Problem.AutoNeedsStandard -> stringResource(R.string.mesh_add_problem_auto_needs_standard)
    MeshNetworkDraft.Problem.AddressPending -> null
    MeshNetworkDraft.Problem.AddressUnreadable -> stringResource(R.string.mesh_add_failed)
    MeshNetworkDraft.Problem.EncryptionMissing -> stringResource(R.string.mesh_add_problem_encryption_missing)
}

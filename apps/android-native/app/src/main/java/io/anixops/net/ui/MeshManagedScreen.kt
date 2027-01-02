package io.anixops.net.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.MeshManagedNetwork
import io.anixops.net.core.MeshManagedView
import io.anixops.net.ui.theme.LocalBrandPalette

const val MESH_MANAGED_TAG = "mesh-managed"
const val MESH_MANAGED_CONTROL_TAG = "mesh-managed-control"
const val MESH_MANAGED_CREDENTIAL_TAG = "mesh-managed-credential"
const val MESH_MANAGED_JOIN_TAG = "mesh-managed-join"
const val MESH_MANAGED_LEAVE_TAG = "mesh-managed-leave"
const val MESH_MANAGED_RESET_TAG = "mesh-managed-reset"
const val MESH_MANAGED_CONFIRM_TAG = "mesh-managed-confirm"
const val MESH_NATIVE_TAG = "mesh-native-"

/** A question that comes before a change: leaving managed access, resetting it, or leaving a network. */
private data class Question(val title: String, val message: String, val accept: String, val act: () -> Unit)

@Composable
private fun managedText(key: String?): String? = key?.let { MeshManagedTexts[it] }?.let { stringResource(it) }

/** 放弃更改？ before the page is left with a credential typed in and not sent. */
@Composable
private fun DiscardDialog(discard: () -> Unit, keep: () -> Unit) {
    AlertDialog(
        onDismissRequest = keep,
        title = { Text(stringResource(R.string.mesh_edit_discard_title)) },
        confirmButton = {
            TextButton(onClick = discard) { Text(stringResource(R.string.mesh_edit_discard), color = LocalBrandPalette.current.danger) }
        },
        dismissButton = { TextButton(onClick = keep) { Text(stringResource(R.string.mesh_edit_continue)) } },
    )
}

/** 受管接入 (docs/mesh-ui.md): joining with a credential, leaving, and the native protocol switches. */
@Composable
fun MeshManagedScreen(
    view: MeshManagedView,
    refusal: String?,
    busy: Boolean,
    actions: MeshActions,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var control by rememberSaveable { mutableStateOf("") }
    // The credential is not saved with the instance state: it is a secret that is used once.
    var credential by remember { mutableStateOf("") }
    var question by remember { mutableStateOf<Question?>(null) }
    var discarding by remember { mutableStateOf(false) }
    val leavePage = { if (credential.isBlank()) onBack() else discarding = true }
    LaunchedEffect(view.canJoin) {
        if (view.canJoin && control.isEmpty()) control = view.control.orEmpty()
        if (!view.canJoin) credential = ""
    }
    BackTo(leavePage)
    if (discarding) DiscardDialog(discard = onBack, keep = { discarding = false })
    Page(stringResource(R.string.mesh_managed_title), modifier, onBack = leavePage) {
        Note(stringResource(R.string.mesh_managed_note))
        managedText(view.status)?.let { Note(it) }
        view.control?.takeUnless { view.canJoin }?.let { address ->
            Section(null) { InfoRow(stringResource(R.string.mesh_managed_control), address) }
        }
        (listOfNotNull(view.failure) + view.notices).forEach { key -> managedText(key)?.let { Note(it) } }
        refusal?.let { code ->
            Note(
                managedText("mesh.managed.error.$code")
                    ?: stringResource(R.string.mesh_managed_error_other),
            )
        }
        if (view.canJoin) {
            OutlinedTextField(
                value = control,
                onValueChange = { control = it },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                label = { Text(stringResource(R.string.mesh_managed_control)) },
                modifier = Modifier.fillMaxWidth().testTag(MESH_MANAGED_CONTROL_TAG),
            )
            OutlinedTextField(
                value = credential,
                onValueChange = { credential = it },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                label = { Text(stringResource(R.string.mesh_managed_credential)) },
                modifier = Modifier.fillMaxWidth().testTag(MESH_MANAGED_CREDENTIAL_TAG),
            )
            Button(
                onClick = { actions.enrollManaged(control, credential) },
                enabled = !busy && control.isNotBlank() && credential.isNotBlank(),
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag(MESH_MANAGED_JOIN_TAG),
            ) { Text(stringResource(R.string.mesh_managed_join)) }
        }
        view.networks.forEach { network -> NativeNetwork(network, busy, actions) { question = it } }
        if (view.canLeave) {
            val leave = Question(
                stringResource(R.string.mesh_managed_leave_title),
                stringResource(R.string.mesh_managed_leave_message),
                stringResource(R.string.mesh_managed_leave),
                actions.leaveManaged,
            )
            TextButton(onClick = { question = leave }, enabled = !busy, modifier = Modifier.testTag(MESH_MANAGED_LEAVE_TAG)) {
                Text(stringResource(R.string.mesh_managed_leave), color = LocalBrandPalette.current.danger)
            }
        }
        if (view.canReset) {
            val reset = Question(
                stringResource(R.string.mesh_managed_reset_title),
                stringResource(R.string.mesh_managed_reset_message),
                stringResource(R.string.mesh_managed_reset_accept),
                actions.resetManaged,
            )
            TextButton(onClick = { question = reset }, enabled = !busy, modifier = Modifier.testTag(MESH_MANAGED_RESET_TAG)) {
                Text(stringResource(R.string.mesh_managed_reset), color = LocalBrandPalette.current.danger)
            }
        }
    }
    question?.let { asked ->
        AlertDialog(
            onDismissRequest = { question = null },
            title = { Text(asked.title) },
            text = { Text(asked.message) },
            confirmButton = {
                TextButton(
                    onClick = {
                        question = null
                        asked.act()
                    },
                    modifier = Modifier.testTag(MESH_MANAGED_CONFIRM_TAG),
                ) { Text(asked.accept, color = LocalBrandPalette.current.danger) }
            },
            dismissButton = { TextButton(onClick = { question = null }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }
}

/** The native protocol switch of one network, what is said under it and the paths to its members. */
@Composable
private fun NativeNetwork(network: MeshManagedNetwork, busy: Boolean, actions: MeshActions, ask: (Question) -> Unit) {
    val lines = network.lines.mapNotNull { managedText(it) }
    val leave = network.confirm?.let { confirm ->
        // The question names the network.
        val title = MeshManagedTexts["mesh.native.confirm.$confirm.title"]?.let { stringResource(it, network.id) }
        val message = managedText("mesh.native.confirm.$confirm.message")
        val accept = managedText("mesh.native.confirm.$confirm.accept")
        if (title == null || message == null || accept == null) {
            null
        } else {
            Question(title, message, accept) { actions.setNative(network.id, false) }
        }
    }
    Section(network.id) {
        SwitchRow(
            stringResource(R.string.mesh_native_switch),
            lines.joinToString("\n"),
            checked = network.checked,
            enabled = network.available && !busy,
            tag = MESH_NATIVE_TAG + network.id,
        ) { on ->
            if (!on && leave != null) ask(leave) else actions.setNative(network.id, on)
        }
        network.peers.forEach { peer ->
            InfoRow(peer.address, managedText(peer.path).orEmpty(), divider = true)
        }
    }
}

package io.anixops.net.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.MeshPage
import io.anixops.net.core.MeshRegionPanel
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

internal const val MESH_REGION_SUBMIT_TAG = "mesh-region-submit"
internal const val MESH_REGION_WITHDRAW_TAG = "mesh-region-withdraw"

private const val REASON_LIMIT = 500

/**
 * 地区 on phones (docs/mesh-ui.md, 地区; kernel 0.4): the region and what it was assigned by, the state of a change
 * request (suggested, pending, rejected) and the request form. [openForm] opens it on the form; otherwise the form
 * follows a 申请变更 action, and shows at once when there is neither a suggestion nor a request. A refusal of the
 * command (`unsupported`, `not_found`) shows as the error below; nothing retries.
 */
@Composable
fun MeshRegionScreen(
    page: MeshPage,
    panel: MeshRegionPanel,
    state: MeshState,
    actions: MeshActions,
    openForm: Boolean,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val palette = LocalBrandPalette.current
    val request = panel.request
    val pending = request?.state == "pending"
    val rejected = request?.state == "rejected"
    var formOpen by rememberSaveable { mutableStateOf(openForm || (panel.suggestion == null && request == null)) }
    val showForm = !pending && formOpen
    var target by rememberSaveable { mutableStateOf(panel.suggestion?.region ?: request?.region.orEmpty()) }
    var reason by rememberSaveable { mutableStateOf("") }
    BackTo(onBack)
    Page(stringResource(R.string.mesh_region), modifier, onBack = onBack) {
        Section(null) {
            val name = regionLabel(panel.name?.takeIf { it.isNotEmpty() } ?: page.head.regionName(panel.code))
            val border = panel.basis?.border
            InfoRow(
                stringResource(R.string.mesh_region),
                if (border != null) stringResource(R.string.mesh_region_basis, name, border) else name,
            )
        }
        if (pending && request != null) {
            Note(stringResource(R.string.mesh_region_pending_text, regionLabel(request.regionName.ifEmpty { request.region })))
        }
        if (rejected && request != null) {
            Note(stringResource(R.string.mesh_region_rejected))
            request.rejectReason?.let { Note(stringResource(R.string.mesh_region_reject_reason, it)) }
        }
        val suggestion = panel.suggestion
        if (suggestion != null && !pending) {
            Note(stringResource(R.string.mesh_region_suggestion, regionLabel(suggestion.regionName.ifEmpty { suggestion.region })))
        }
        if (!pending && !formOpen) {
            Button(
                onClick = { formOpen = true },
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp),
            ) { Text(stringResource(R.string.mesh_region_request)) }
        }
        if (showForm) {
            Section(stringResource(R.string.mesh_region_target)) {
                panel.targets.forEachIndexed { index, option ->
                    if (index > 0) RowDivider()
                    Row(
                        Modifier
                            .testTag(ROW_ITEM_TAG)
                            .fillMaxWidth()
                            .clickable { target = option.code }
                            .semantics { role = Role.RadioButton }
                            .heightIn(min = 48.dp)
                            .padding(horizontal = BrandSpacing.md),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
                    ) {
                        RadioButton(selected = option.code == target, onClick = null, modifier = Modifier.testTag(RADIO_TAG))
                        Text(regionLabel(option.name.ifEmpty { option.code }), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                        option.latencyMs?.let {
                            Text(stringResource(R.string.mesh_latency_ms, it.toString()), style = MaterialTheme.typography.bodySmall, color = palette.text2)
                        }
                    }
                }
            }
            OutlinedTextField(
                value = reason,
                onValueChange = { reason = it.take(REASON_LIMIT) },
                label = { Text(stringResource(R.string.mesh_region_reason)) },
                minLines = 2,
                modifier = Modifier.fillMaxWidth(),
            )
            Note(stringResource(R.string.mesh_region_warning))
            Button(
                onClick = { actions.requestRegion(target, reason.trim().ifEmpty { null }) },
                enabled = target.isNotEmpty() && !state.busy,
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .testTag(MESH_REGION_SUBMIT_TAG),
            ) { Text(stringResource(R.string.mesh_region_submit)) }
        }
        if (panel.canWithdraw) {
            OutlinedButton(
                onClick = actions.withdrawRegionRequest,
                enabled = !state.busy,
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .testTag(MESH_REGION_WITHDRAW_TAG),
            ) { Text(stringResource(R.string.mesh_region_withdraw)) }
        }
        state.refusal?.let { refusal -> RegionError(refusal.code, refusal.detail, actions.dismissRefusal) }
    }
}

/** The error of a refused region command, in the same card as the other refusals of the mesh page. */
@Composable
private fun RegionError(code: String, detail: String?, dismiss: () -> Unit) {
    MeshRefusalCard(code, detail, dismiss)
}

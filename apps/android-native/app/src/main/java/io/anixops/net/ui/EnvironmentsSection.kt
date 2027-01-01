package io.anixops.net.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import io.anixops.net.R
import io.anixops.net.core.EnvironmentEntry
import io.anixops.net.core.EnvironmentStatus
import io.anixops.net.core.ProbeAnswer
import io.anixops.net.core.RedirectDraft
import io.anixops.net.core.RedirectEnvironment
import io.anixops.net.core.RedirectEnvironments
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

/**
 * The test environments above the redirects: the one in use, its direct switch, its entries with what the engine
 * counted for them, and the connection test.
 */
@Composable
fun EnvironmentsSection(state: ExtensionsState, actions: ExtensionsActions) {
    val environments = state.environments
    val active = environments.activeEnvironment
    val enabled = !state.busy && state.loaded
    // The name being typed: "" for a new environment, else the id of the one renamed.
    var naming by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf<String?>(null) }
    var removingEntry by rememberSaveable { mutableStateOf<String?>(null) }
    Column {
        Section(
            stringResource(R.string.environments),
            modifier = Modifier.testTag("environments"),
            action = {
                TextButton(onClick = { naming = "" }, enabled = enabled, modifier = Modifier.testTag("environments.new")) {
                    Text(stringResource(R.string.environment_new))
                }
            },
        ) {
            Row(
                modifier = Modifier
                    .testTag(ROW_ITEM_TAG)
                    .fillMaxWidth()
                    .heightIn(min = RowMinHeight)
                    .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    stringResource(R.string.environment_active),
                    style = MaterialTheme.typography.bodyLarge,
                    modifier = Modifier.weight(1f),
                )
                EnvironmentPicker(
                    active?.name ?: stringResource(R.string.environment_none),
                    listOf<Pair<String?, String>>(null to stringResource(R.string.environment_none)) +
                        environments.environments.map { it.id to it.name },
                    enabled,
                ) { if (it != environments.active) actions.activateEnvironment(it) }
                if (active != null) {
                    OverflowMenu(stringResource(R.string.proxies_more, active.name), enabled) { close ->
                        MenuItem(R.string.environment_rename, close) { naming = active.id }
                        MenuItem(R.string.action_remove, close) { removing = active.id }
                    }
                }
            }
            if (active != null) {
                RowDivider()
                SwitchRow(
                    stringResource(R.string.environment_direct),
                    stringResource(R.string.environment_direct_hint),
                    active.direct,
                    enabled,
                    tag = "environments.direct",
                ) { actions.setEnvironmentDirect(active.id, it) }
                if (active.entries.isEmpty()) {
                    RowDivider()
                    EmptyRows(
                        stringResource(R.string.environment_entries_empty),
                        stringResource(R.string.environment_entries_empty_body),
                    )
                }
                // Five rows at first, as every list the person adds to (N26).
                if (active.entries.isNotEmpty()) {
                    FoldedList(active.entries, leadingDivider = true) { entry ->
                        Column {
                            EnvironmentEntryRows(active, entry, state.environmentStatus, state.probes, enabled, actions) {
                                removingEntry = entry.id
                            }
                        }
                    }
                }
                RowDivider()
                TextButton(
                    onClick = { actions.editEnvironmentEntry(null) },
                    enabled = enabled,
                    modifier = Modifier.padding(horizontal = BrandSpacing.xs).testTag("environments.add_entry"),
                ) { Text(stringResource(R.string.environment_add_entry)) }
            }
        }
        Note(stringResource(R.string.environment_note))
    }
    naming?.let { id ->
        EnvironmentNameDialog(
            renaming = id.isNotEmpty(),
            initial = environments.environments.firstOrNull { it.id == id }?.name.orEmpty(),
            busy = state.busy,
            onSave = { name ->
                naming = null
                if (id.isEmpty()) actions.createEnvironment(name) else actions.renameEnvironment(id, name)
            },
            onDismiss = { naming = null },
        )
    }
    environments.environments.firstOrNull { it.id == removing }?.let { environment ->
        ConfirmDialog(
            stringResource(R.string.environment_remove_title, environment.name),
            onConfirm = {
                removing = null
                actions.removeEnvironment(environment.id, environment.name)
            },
            onDismiss = { removing = null },
        )
    }
    val entry = active?.entries?.firstOrNull { it.id == removingEntry }
    if (active != null && entry != null) {
        val label = redirectLabel(entry.redirect)
        ConfirmDialog(
            stringResource(R.string.plugin_confirm_remove, label),
            onConfirm = {
                removingEntry = null
                actions.removeEnvironmentEntry(active.id, active.entries.filter { it.id != entry.id }, label)
            },
            onDismiss = { removingEntry = null },
        )
    }
}

/** An entry's row and, while the engine counts and tests, what it said under it. */
@Composable
private fun EnvironmentEntryRows(
    environment: RedirectEnvironment,
    entry: EnvironmentEntry,
    status: EnvironmentStatus,
    probes: Map<String, ProbeAnswer?>,
    enabled: Boolean,
    actions: ExtensionsActions,
    onRemove: () -> Unit,
) {
    ToggleLine(
        redirectLabel(entry.redirect),
        "→ " + entry.target,
        entry.enabled,
        enabled,
        onToggle = { on ->
            actions.saveEnvironmentEntries(
                environment.id,
                environment.entries.map { if (it.id == entry.id) it.copy(enabled = on) else it },
            )
        },
    ) { close ->
        if (entry.draft != null) MenuItem(R.string.action_edit, close) { actions.editEnvironmentEntry(entry) }
        MenuItem(R.string.redirect_remove, close, onRemove)
    }
    if (!status.supported) return
    val lines = mutableListOf<String>()
    status.entries.firstOrNull { it.id == entry.id }?.let { counted ->
        lines += stringResource(R.string.environment_stats, counted.hits, counted.failures)
        lines += when {
            counted.lastAtMs == null -> stringResource(R.string.environment_no_traffic)
            counted.lastError == null -> stringResource(R.string.environment_last_ok)
            else -> stringResource(R.string.environment_last_failed, counted.lastError.orEmpty())
        }
    }
    // While a test runs its own button says so and takes no second press.
    val testing = entry.id in probes && probes[entry.id] == null
    probes[entry.id]?.let { answer ->
        lines += when {
            answer.ok -> stringResource(R.string.environment_probe_ok, answer.elapsedMs ?: 0L)
            else -> stringResource(R.string.environment_probe_failed, answer.error.orEmpty())
        }
    }
    if (entry.probe == null) {
        lines += stringResource(if (entry.udp) R.string.environment_probe_udp else R.string.environment_probe_no_target)
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = BrandSpacing.md, end = BrandSpacing.xs, bottom = BrandSpacing.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            lines.joinToString(" · "),
            style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"),
            color = LocalBrandPalette.current.text2,
            modifier = Modifier.weight(1f),
        )
        if (entry.probe != null) {
            TextButton(onClick = { actions.probeEntry(entry, environment.direct) }, enabled = enabled && !testing) {
                Text(stringResource(if (testing) R.string.environment_probing else R.string.environment_probe))
            }
        }
    }
}

/** A text button showing the choice, which opens the menu of the others. */
@Composable
private fun EnvironmentPicker(
    shown: String,
    options: List<Pair<String?, String>>,
    enabled: Boolean,
    onChoose: (String?) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }, enabled = enabled, modifier = Modifier.testTag("environments.picker")) {
            Text(shown)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (id, name) ->
                DropdownMenuItem(
                    text = { Text(name) },
                    onClick = {
                        open = false
                        onChoose(id)
                    },
                )
            }
        }
    }
}

@Composable
private fun EnvironmentNameDialog(
    renaming: Boolean,
    initial: String,
    busy: Boolean,
    onSave: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(if (renaming) R.string.environment_rename_title else R.string.environment_new)) },
        text = { Field(stringResource(R.string.environment_name), name) { name = it } },
        confirmButton = {
            TextButton(onClick = { onSave(name.trim()) }, enabled = !busy && name.isNotBlank()) {
                Text(stringResource(if (renaming) R.string.action_save else R.string.environment_confirm_new))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/** Sends what a connection goes to to a test server: the environment, chosen or new, and the new target. */
@Composable
fun ConnectionRedirectDialog(
    matching: RedirectDraft,
    environments: RedirectEnvironments,
    busy: Boolean,
    onSave: (environment: String?, name: String, draft: RedirectDraft) -> Unit,
    onDismiss: () -> Unit,
) {
    // The one in use is ready; without one, the first; with none saved, a new one.
    var chosen by rememberSaveable(matching) {
        mutableStateOf(environments.active ?: environments.environments.firstOrNull()?.id)
    }
    var name by rememberSaveable(matching) { mutableStateOf("") }
    var target by rememberSaveable(matching) { mutableStateOf("") }
    val ports = if (matching.ports.isEmpty()) "" else ":" + matching.ports
    val network = if (matching.network == "any") "" else " " + matching.network.uppercase()
    val newName = stringResource(R.string.environment_new)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.environment_go_title)) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
            ) {
                Text(matching.source + ports + network, style = MaterialTheme.typography.bodyMedium)
                EnvironmentPicker(
                    environments.environments.firstOrNull { it.id == chosen }?.name ?: newName,
                    environments.environments.map<RedirectEnvironment, Pair<String?, String>> { it.id to it.name } +
                        (null to newName),
                    enabled = true,
                ) { chosen = it }
                if (chosen == null) Field(stringResource(R.string.environment_name), name) { name = it }
                Field(stringResource(R.string.redirect_target), target, keyboard = KeyboardType.Uri) { target = it }
                Text(
                    stringResource(R.string.environment_go_note),
                    style = MaterialTheme.typography.bodySmall,
                    color = LocalBrandPalette.current.text2,
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onSave(chosen, name.trim(), matching.copy(target = target.trim())) },
                enabled = !busy && target.isNotBlank() && (chosen != null || name.isNotBlank()),
            ) { Text(stringResource(R.string.action_save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

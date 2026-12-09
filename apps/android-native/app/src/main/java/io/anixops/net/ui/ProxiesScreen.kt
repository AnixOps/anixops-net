package io.anixops.net.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import io.anixops.net.R
import io.anixops.net.core.NodeForm
import io.anixops.net.core.NodeRow
import io.anixops.net.core.NodeSort
import io.anixops.net.core.NodeSection
import io.anixops.net.core.SubscriptionRow
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette
import kotlinx.coroutines.launch

/** What the proxies page can ask for. */
data class ProxiesActions(
    val search: (String) -> Unit = {},
    val select: (String) -> Unit = {},
    val testAll: () -> Unit = {},
    val testNode: (String) -> Unit = {},
    val selectFastest: () -> Unit = {},
    val share: (id: String, label: String) -> Unit = { _, _ -> },
    val loadForm: suspend (String) -> NodeForm? = { null },
    val edit: (id: String, name: String, server: String, port: String) -> Unit = { _, _, _, _ -> },
    val remove: (String) -> Unit = {},
    val importSubscription: (String) -> Unit = {},
    /** Imports pasted configuration text: its source's name, then the text. */
    val importText: (name: String, content: String) -> Unit = { _, _ -> },
    val setProtocol: (String?) -> Unit = {},
    val setSort: (NodeSort) -> Unit = {},
    val checkProfile: () -> Unit = {},
    /** The import form took the link an `anixops://import` link brought. */
    val takeImport: () -> Unit = {},
    val useSubscription: (String) -> Unit = {},
    val updateSubscription: (String) -> Unit = {},
    val renameSubscription: (id: String, name: String) -> Unit = { _, _ -> },
    val setInterval: (id: String, hours: Int) -> Unit = { _, _ -> },
    val removeSubscription: (String) -> Unit = {},
    val openCheckup: (id: String, label: String) -> Unit = { _, _ -> },
    val runCheckup: (throughput: Boolean) -> Unit = {},
    val closeCheckup: () -> Unit = {},
)

/** A dialog the page has open. */
private sealed interface ProxiesDialog {
    data class Import(val scanned: String = "") : ProxiesDialog

    data object Scan : ProxiesDialog

    data class Rename(val subscription: SubscriptionRow) : ProxiesDialog

    data class Interval(val subscription: SubscriptionRow) : ProxiesDialog

    data class RemoveSubscription(val subscription: SubscriptionRow) : ProxiesDialog

    data class Edit(val node: NodeRow, val form: NodeForm) : ProxiesDialog

    data class RemoveNode(val node: NodeRow) : ProxiesDialog
}

/**
 * Keeps an open dialog across a rotation and while another page shows: its kind and the ids it is about, looked up
 * again in [subscriptions] when restored (a subscription since removed closes it). An import keeps its link, which
 * may have come from an `anixops://import` link; an edit keeps the form, whose fields keep what was typed.
 */
private fun proxiesDialogSaver(subscriptions: () -> List<SubscriptionRow>) = Saver<ProxiesDialog?, ArrayList<String>>(
    save = { dialog ->
        when (dialog) {
            null -> null
            is ProxiesDialog.Import -> arrayListOf("import", dialog.scanned)
            ProxiesDialog.Scan -> arrayListOf("scan")
            is ProxiesDialog.Rename -> arrayListOf("rename", dialog.subscription.id)
            is ProxiesDialog.Interval -> arrayListOf("interval", dialog.subscription.id)
            is ProxiesDialog.RemoveSubscription -> arrayListOf("removeSubscription", dialog.subscription.id)
            is ProxiesDialog.Edit -> arrayListOf(
                "edit",
                dialog.node.id,
                dialog.node.label,
                dialog.form.name,
                dialog.form.server,
                dialog.form.port.toString(),
                dialog.form.keepReason.orEmpty(),
            )
            is ProxiesDialog.RemoveNode -> arrayListOf("removeNode", dialog.node.id, dialog.node.label)
        }
    },
    restore = { saved -> restoreProxiesDialog(saved, subscriptions()) },
)

/** The dialog [saved] by [proxiesDialogSaver]; null when what it was about is gone. */
internal fun restoreProxiesDialogKind(saved: List<String>, subscriptions: List<SubscriptionRow>): String? =
    restoreProxiesDialog(saved, subscriptions)?.let { it::class.simpleName }

private fun restoreProxiesDialog(saved: List<String>, subscriptions: List<SubscriptionRow>): ProxiesDialog? {
    val subscription = { subscriptions.firstOrNull { it.id == saved.getOrNull(1) } }
    return when (saved.firstOrNull()) {
        "import" -> ProxiesDialog.Import(saved.getOrNull(1).orEmpty())
        "scan" -> ProxiesDialog.Scan
        "rename" -> subscription()?.let { ProxiesDialog.Rename(it) }
        "interval" -> subscription()?.let { ProxiesDialog.Interval(it) }
        "removeSubscription" -> subscription()?.let { ProxiesDialog.RemoveSubscription(it) }
        "edit" -> if (saved.size >= 7) {
            ProxiesDialog.Edit(
                NodeRow(id = saved[1], label = saved[2], protocol = ""),
                NodeForm(saved[3], saved[4], saved[5].toIntOrNull() ?: 0, saved[6].ifEmpty { null }),
            )
        } else {
            null
        }
        "removeNode" -> if (saved.size >= 3) ProxiesDialog.RemoveNode(NodeRow(saved[1], saved[2], "")) else null
        else -> null
    }
}

/**
 * 代理: subscriptions, then every node by subscription, with search, delay tests and node management. Debug mode's
 * 出口 shows the same page under its own [title], with its exit choice in [header]. The nodes are a lazy list, so a
 * subscription with thousands of them composes only the rows on screen, each kept by its node.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ProxiesScreen(
    state: ProxiesState,
    actions: ProxiesActions,
    modifier: Modifier = Modifier,
    title: String = stringResource(R.string.nav_proxies),
    header: @Composable ColumnScope.() -> Unit = {},
) {
    val subscriptions by rememberUpdatedState(state.subscriptions)
    var dialog by rememberSaveable(stateSaver = proxiesDialogSaver { subscriptions }) {
        mutableStateOf<ProxiesDialog?>(null)
    }
    val scope = rememberCoroutineScope()
    state.pendingImport?.let { link ->
        LaunchedEffect(link) {
            dialog = ProxiesDialog.Import(scanned = link)
            actions.takeImport()
        }
    }
    val view = state.page.view
    val empty = state.loaded && view.total == 0
    val palette = LocalBrandPalette.current
    LazyColumn(
        modifier = modifier
            .fillMaxSize()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .testTag("proxies.list"),
        horizontalAlignment = Alignment.CenterHorizontally,
        contentPadding = PaddingValues(vertical = BrandSpacing.lg),
    ) {
        item(key = "top", contentType = "top") {
            Column(Modifier.content(), verticalArrangement = Arrangement.spacedBy(BrandSpacing.lg)) {
                Text(title, style = MaterialTheme.typography.headlineSmall)
                header()
                SubscriptionsSection(
                    state.subscriptions,
                    enabled = !state.busy,
                    actions = actions,
                    onImport = { dialog = ProxiesDialog.Import() },
                    onRename = { dialog = ProxiesDialog.Rename(it) },
                    onInterval = { dialog = ProxiesDialog.Interval(it) },
                    onRemove = { dialog = ProxiesDialog.RemoveSubscription(it) },
                )
                if (empty) {
                    EmptyNodes()
                } else {
                    OutlinedTextField(
                        value = state.query,
                        onValueChange = actions.search,
                        singleLine = true,
                        leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
                        placeholder = { Text(stringResource(R.string.proxies_search)) },
                        modifier = Modifier.fillMaxWidth().testTag("proxies.search"),
                    )
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
                        verticalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
                    ) {
                        OutlinedButton(
                            onClick = actions.testAll,
                            enabled = !state.testing && view.shown > 0,
                            modifier = Modifier.testTag("proxies.test"),
                        ) {
                            Text(stringResource(if (state.testing) R.string.proxies_testing else R.string.proxies_test_all))
                        }
                        OutlinedButton(
                            onClick = actions.selectFastest,
                            enabled = !state.busy && view.total > 0,
                            modifier = Modifier.testTag("proxies.select_fastest"),
                        ) {
                            Text(stringResource(R.string.proxies_fastest))
                        }
                        OutlinedButton(
                            onClick = actions.checkProfile,
                            enabled = !state.busy,
                            modifier = Modifier.testTag(CHECK_PROFILE_TAG),
                        ) {
                            Text(stringResource(R.string.proxies_check_profile))
                        }
                    }
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
                        verticalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
                    ) {
                        ProtocolMenu(state.protocol, state.protocols, actions.setProtocol)
                        SortMenu(state.sort, actions.setSort)
                    }
                    if (state.loaded && view.shown == 0) {
                        Text(
                            stringResource(R.string.proxies_no_match),
                            style = MaterialTheme.typography.bodyMedium,
                            color = palette.text2,
                        )
                    }
                }
            }
        }
        if (!empty) {
            view.sections.forEachIndexed { number, section ->
                // Sections and their nodes are keyed by subscription, so the same node id in two subscriptions stays
                // apart; the position keeps two sections without a subscription apart too.
                val group = "$number:${section.source.orEmpty()}:${section.pasted}"
                item(key = "section/$group", contentType = "heading") {
                    Text(
                        sectionTitle(section) + " · " +
                            pluralStringResource(R.plurals.proxies_node_count, section.nodes.size, section.nodes.size),
                        style = MaterialTheme.typography.labelMedium,
                        color = palette.text2,
                        modifier = Modifier
                            .content()
                            .padding(start = BrandSpacing.md, top = BrandSpacing.lg, bottom = BrandSpacing.xs),
                    )
                }
                itemsIndexed(
                    section.nodes,
                    key = { _, node -> "node/$group/${node.id}" },
                    contentType = { _, _ -> "node" },
                ) { index, node ->
                    Surface(
                        shape = lineShape(first = index == 0, last = index == section.nodes.lastIndex),
                        color = palette.surface,
                        contentColor = palette.text,
                        modifier = Modifier.content(),
                    ) {
                        Column {
                            if (index > 0) RowDivider()
                            NodeLine(
                                node,
                                editable = node.id in state.page.editable,
                                enabled = !state.busy,
                                onSelect = { actions.select(node.id) },
                                onTest = { actions.testNode(node.id) },
                                menuTag = "proxies.node_menu".takeIf { number == 0 && index == 0 },
                                onShare = { actions.share(node.id, node.label) },
                                onCheckup = { actions.openCheckup(node.id, node.label) },
                                onEdit = {
                                    scope.launch {
                                        actions.loadForm(node.id)?.let { dialog = ProxiesDialog.Edit(node, it) }
                                    }
                                },
                                onRemove = { dialog = ProxiesDialog.RemoveNode(node) },
                            )
                        }
                    }
                }
            }
        }
    }
    ProxiesDialogs(dialog, actions, onChange = { dialog = it })
    state.checkup?.let { checkup ->
        CheckupDialog(checkup, onRun = actions.runCheckup, onDismiss = actions.closeCheckup)
    }
}

/** The protocol filter (P3): every protocol, or one of those the nodes use. */
@Composable
private fun ProtocolMenu(protocol: String?, protocols: List<String>, onChoose: (String?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val all = stringResource(R.string.proxies_protocol_all)
    Box {
        OutlinedButton(onClick = { open = true }, modifier = Modifier.testTag(PROTOCOL_FILTER_TAG)) {
            Text(
                stringResource(R.string.proxies_choice, stringResource(R.string.proxies_protocol), protocol ?: all),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(text = { Text(all) }, onClick = { open = false; onChoose(null) })
            protocols.forEach { option ->
                DropdownMenuItem(text = { Text(option) }, onClick = { open = false; onChoose(option) })
            }
        }
    }
}

/** The node order (P4): the subscription's own, by name, or by delay. */
@Composable
private fun SortMenu(sort: NodeSort, onChoose: (NodeSort) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { open = true }, modifier = Modifier.testTag(NODE_SORT_TAG)) {
            Text(
                stringResource(R.string.proxies_choice, stringResource(R.string.proxies_sort), sortLabel(sort)),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            NodeSort.entries.forEach { option ->
                DropdownMenuItem(text = { Text(sortLabel(option)) }, onClick = { open = false; onChoose(option) })
            }
        }
    }
}

@Composable
private fun sortLabel(sort: NodeSort): String = stringResource(
    when (sort) {
        NodeSort.Default -> R.string.proxies_sort_default
        NodeSort.Name -> R.string.proxies_sort_name
        NodeSort.Latency -> R.string.proxies_sort_latency
    },
)

internal const val PROTOCOL_FILTER_TAG = "proxies.protocol_filter"
internal const val NODE_SORT_TAG = "proxies.sort"
internal const val CHECK_PROFILE_TAG = "proxies.check_profile"
internal const val IMPORT_TEXT_TAG = "proxies.import.text"

/** A subscription's name; pasted links are named in the app's language rather than the core's. */
@Composable
private fun subscriptionName(subscription: SubscriptionRow): String =
    if (subscription.pasted) stringResource(R.string.proxies_pasted) else subscription.name

/** A node section's heading: its subscription, pasted links, or nodes that belong to none. */
@Composable
private fun sectionTitle(section: NodeSection): String = when {
    section.pasted -> stringResource(R.string.proxies_pasted)
    else -> section.group ?: stringResource(R.string.proxies_other_nodes)
}

@Composable
private fun EmptyNodes() {
    Section(title = null) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(BrandSpacing.md),
            verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs),
        ) {
            Text(stringResource(R.string.proxies_empty), style = MaterialTheme.typography.titleMedium)
            Text(
                stringResource(R.string.proxies_empty_body),
                style = MaterialTheme.typography.bodyMedium,
                color = LocalBrandPalette.current.text2,
            )
        }
    }
}

@Composable
private fun SubscriptionsSection(
    subscriptions: List<SubscriptionRow>,
    enabled: Boolean,
    actions: ProxiesActions,
    onImport: () -> Unit,
    onRename: (SubscriptionRow) -> Unit,
    onInterval: (SubscriptionRow) -> Unit,
    onRemove: (SubscriptionRow) -> Unit,
) {
    Section(
        stringResource(R.string.subscriptions),
        action = {
            val current = subscriptions.firstOrNull { it.selected } ?: subscriptions.firstOrNull()
            Row {
                TextButton(
                    onClick = { current?.let { actions.updateSubscription(it.id) } },
                    enabled = enabled && current?.refreshable == true,
                    modifier = Modifier.testTag("proxies.update_current"),
                ) {
                    Text(stringResource(R.string.subscription_update))
                }
                TextButton(onClick = onImport, enabled = enabled, modifier = Modifier.testTag("proxies.import")) {
                    Text(stringResource(R.string.subscription_import))
                }
            }
        },
    ) {
        subscriptions.forEachIndexed { index, subscription ->
            if (index > 0) RowDivider()
            SubscriptionLine(
                subscription,
                enabled = enabled,
                first = index == 0,
                onUse = { actions.useSubscription(subscription.id) },
                onUpdate = { actions.updateSubscription(subscription.id) },
                onRename = { onRename(subscription) },
                onInterval = { onInterval(subscription) },
                onRemove = { onRemove(subscription) },
            )
        }
        if (subscriptions.isEmpty()) {
            Text(
                stringResource(R.string.home_no_subscription),
                style = MaterialTheme.typography.bodyMedium,
                color = LocalBrandPalette.current.text2,
                modifier = Modifier.padding(BrandSpacing.md),
            )
        }
    }
}

@Composable
private fun SubscriptionLine(
    subscription: SubscriptionRow,
    enabled: Boolean,
    first: Boolean,
    onUse: () -> Unit,
    onUpdate: () -> Unit,
    onRename: () -> Unit,
    onInterval: () -> Unit,
    onRemove: () -> Unit,
) {
    val palette = LocalBrandPalette.current
    val locale = LocalConfiguration.current.locales[0]
    val facts = buildList {
        subscription.nodes?.let { add(pluralStringResource(R.plurals.proxies_node_count, it, it)) }
        if (!subscription.pasted) {
            add(
                subscription.updated?.let { stringResource(R.string.subscription_updated_at, it) }
                    ?: stringResource(R.string.subscription_never),
            )
        }
    }
    val usage = buildList {
        val used = subscription.used
        val total = subscription.total
        if (used != null && total != null) {
            add(stringResource(R.string.subscription_used_of, formatBytes(used), formatBytes(total)))
        } else if (used != null) {
            add(stringResource(R.string.subscription_used, formatBytes(used)))
        }
        subscription.expire?.let {
            add(
                if (subscription.expired) stringResource(R.string.subscription_expired)
                else stringResource(R.string.subscription_expires, formatDay(it, locale)),
            )
        }
    }
    val name = subscriptionName(subscription)
    Row(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .clickable(enabled = enabled && !subscription.selected, onClick = onUse)
            .heightIn(min = RowMinHeight)
            .padding(start = BrandSpacing.md, end = BrandSpacing.sm, top = BrandSpacing.sm, bottom = BrandSpacing.sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs)) {
            Row(horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    name,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (subscription.selected) {
                    // A pill, as the mesh page's tags: the status of this subscription, not a line of its text.
                    Tag(stringResource(R.string.proxies_in_use), palette.primary, palette.soft)
                }
            }
            if (facts.isNotEmpty()) {
                Text(facts.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = palette.text2)
            }
            if (usage.isNotEmpty()) {
                Text(
                    usage.joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (subscription.expired) palette.warning else palette.text2,
                )
            }
            if (subscription.needsReimport) {
                Text(
                    stringResource(
                        if (subscription.refreshable) R.string.subscription_needs_reimport_update else R.string.subscription_needs_reimport_import,
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.warning,
                    modifier = Modifier.testTag("subscriptions.needs_reimport"),
                )
            }
            subscription.error?.let {
                Text(
                    stringResource(R.string.subscription_error, it),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.danger,
                )
            }
        }
        // The first subscription's menu is where the manifest's `proxies.subscriptions` opens; its items are tagged for the
        // one menu that is open at a time.
        OverflowMenu(stringResource(R.string.proxies_more, name), enabled, buttonTag = "proxies.subscriptions".takeIf { first }) { close ->
            if (!subscription.selected) TaggedMenuItem(R.string.subscription_use, close, "subscriptions.use", onUse)
            if (subscription.refreshable) TaggedMenuItem(R.string.subscription_update, close, "subscriptions.update", onUpdate)
            TaggedMenuItem(R.string.subscription_rename, close, "subscriptions.rename", onRename)
            if (subscription.refreshable) TaggedMenuItem(R.string.subscription_interval, close, "subscriptions.interval", onInterval)
            TaggedMenuItem(R.string.subscription_remove, close, "subscriptions.remove", onRemove)
        }
    }
}

@Composable
private fun NodeLine(
    node: NodeRow,
    editable: Boolean,
    enabled: Boolean,
    onSelect: () -> Unit,
    onTest: () -> Unit,
    menuTag: String?,
    onShare: () -> Unit,
    onCheckup: () -> Unit,
    onEdit: () -> Unit,
    onRemove: () -> Unit,
) {
    val palette = LocalBrandPalette.current
    Row(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .selectable(selected = node.selected, enabled = enabled, role = Role.RadioButton, onClick = onSelect)
            .heightIn(min = RowMinHeight)
            .padding(start = BrandSpacing.md, end = BrandSpacing.sm, top = BrandSpacing.xs, bottom = BrandSpacing.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
    ) {
        OpticalColumn(node.label, Modifier.weight(1f), spacing = BrandSpacing.xxs) {
            Text(node.label, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(node.protocol, style = MaterialTheme.typography.bodySmall, color = palette.text2)
        }
        node.delay?.let { delay ->
            Text(
                delay.ms?.let { stringResource(R.string.proxies_delay_ms, it) } ?: stringResource(R.string.proxies_timed_out),
                style = MaterialTheme.typography.labelMedium,
                color = when (delay.tone) {
                    "fast" -> palette.success
                    "slow" -> palette.warning
                    else -> palette.danger
                },
            )
        }
        if (node.selected) Icon(Icons.Filled.Check, contentDescription = stringResource(R.string.proxies_in_use), tint = palette.primary)
        OverflowMenu(stringResource(R.string.proxies_more, node.label), enabled, buttonTag = menuTag) { close ->
            TaggedMenuItem(R.string.proxies_test_one, close, "proxies.test_one", onTest)
            MenuItem(R.string.proxies_checkup, close, onCheckup)
            TaggedMenuItem(R.string.proxies_share, close, "node.copy", onShare)
            if (editable) {
                MenuItem(R.string.proxies_edit, close, onEdit)
                TaggedMenuItem(R.string.proxies_remove, close, "node.remove", onRemove)
            }
        }
    }
}

@Composable
private fun ProxiesDialogs(dialog: ProxiesDialog?, actions: ProxiesActions, onChange: (ProxiesDialog?) -> Unit) {
    val dismiss = { onChange(null) }
    when (dialog) {
        null -> Unit
        is ProxiesDialog.Import -> ImportDialog(
            initial = dialog.scanned,
            onScan = { onChange(ProxiesDialog.Scan) },
            onImport = {
                dismiss()
                actions.importSubscription(it)
            },
            onImportText = { name, content ->
                dismiss()
                actions.importText(name, content)
            },
            onDismiss = dismiss,
        )
        ProxiesDialog.Scan -> QrScanner(
            onResult = { onChange(ProxiesDialog.Import(scanned = it)) },
            onDismiss = { onChange(ProxiesDialog.Import()) },
        )
        is ProxiesDialog.Rename -> TextDialog(
            title = stringResource(R.string.subscription_rename),
            label = stringResource(R.string.node_name),
            initial = subscriptionName(dialog.subscription),
            onConfirm = {
                dismiss()
                actions.renameSubscription(dialog.subscription.id, it)
            },
            onDismiss = dismiss,
        )
        is ProxiesDialog.Interval -> IntervalDialog(dialog.subscription, onChoose = {
            dismiss()
            actions.setInterval(dialog.subscription.id, it)
        }, onDismiss = dismiss)
        is ProxiesDialog.RemoveSubscription -> ConfirmDialog(
            stringResource(R.string.subscription_confirm_remove, subscriptionName(dialog.subscription)),
            onConfirm = {
                dismiss()
                actions.removeSubscription(dialog.subscription.id)
            },
            onDismiss = dismiss,
        )
        is ProxiesDialog.Edit -> EditNodeDialog(dialog.form, onSave = { name, server, port ->
            dismiss()
            actions.edit(dialog.node.id, name, server, port)
        }, onDismiss = dismiss)
        is ProxiesDialog.RemoveNode -> ConfirmDialog(
            stringResource(R.string.proxies_confirm_remove, dialog.node.label),
            onConfirm = {
                dismiss()
                actions.remove(dialog.node.id)
            },
            onDismiss = dismiss,
        )
    }
}

@Composable
private fun ImportDialog(
    initial: String,
    onScan: () -> Unit,
    onImport: (String) -> Unit,
    onImportText: (name: String, content: String) -> Unit,
    onDismiss: () -> Unit,
) {
    var location by rememberSaveable(initial) { mutableStateOf(initial) }
    var content by rememberSaveable { mutableStateOf("") }
    var asText by rememberSaveable { mutableStateOf(false) }
    val name = stringResource(R.string.subscription_text_name)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.subscription_import)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm)) {
                SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                    listOf(false to R.string.subscription_import_link, true to R.string.subscription_import_text)
                        .forEachIndexed { index, (text, label) ->
                            SegmentedButton(
                                selected = asText == text,
                                onClick = { asText = text },
                                shape = SegmentedButtonDefaults.itemShape(index, 2),
                                modifier = if (text) Modifier.testTag("proxies.import.mode_text") else Modifier,
                            ) {
                                Text(stringResource(label), maxLines = 1)
                            }
                        }
                }
                if (asText) {
                    OutlinedTextField(
                        value = content,
                        onValueChange = { content = it },
                        label = { Text(stringResource(R.string.subscription_text)) },
                        minLines = IMPORT_TEXT_LINES,
                        maxLines = IMPORT_TEXT_LINES * 2,
                        modifier = Modifier.fillMaxWidth().testTag(IMPORT_TEXT_TAG),
                    )
                    Text(
                        stringResource(R.string.subscription_text_hint),
                        style = MaterialTheme.typography.bodySmall,
                        color = LocalBrandPalette.current.text2,
                    )
                } else {
                    OutlinedTextField(
                        value = location,
                        onValueChange = { location = it },
                        label = { Text(stringResource(R.string.subscription_link)) },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                        modifier = Modifier.fillMaxWidth().testTag("proxies.import.link"),
                    )
                    OutlinedButton(onClick = onScan) { Text(stringResource(R.string.subscription_scan)) }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { if (asText) onImportText(name, content) else onImport(location) },
                enabled = if (asText) content.isNotBlank() else location.isNotBlank(),
            ) {
                Text(stringResource(R.string.subscription_import_action))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/** Lines the pasted text's field shows at least. */
private const val IMPORT_TEXT_LINES = 4

@Composable
private fun IntervalDialog(subscription: SubscriptionRow, onChoose: (Int) -> Unit, onDismiss: () -> Unit) {
    val choices = (ProxiesViewModel.INTERVALS + subscription.intervalHours).distinct().sorted()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.subscription_interval)) },
        text = {
            Column {
                choices.forEach { hours ->
                    Row(
                        modifier = Modifier
                            .testTag(ROW_ITEM_TAG)
                            .fillMaxWidth()
                            .selectable(
                                selected = hours == subscription.intervalHours,
                                role = Role.RadioButton,
                                onClick = { onChoose(hours) },
                            )
                            .heightIn(min = RowMinHeight),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = hours == subscription.intervalHours, onClick = null)
                        Text(intervalLabel(hours), modifier = Modifier.padding(start = BrandSpacing.sm))
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun intervalLabel(hours: Int): String = when {
    hours == 0 -> stringResource(R.string.interval_manual)
    hours == WEEK_HOURS -> stringResource(R.string.interval_weekly)
    hours % DAY_HOURS == 0 -> pluralStringResource(R.plurals.interval_days, hours / DAY_HOURS, hours / DAY_HOURS)
    else -> pluralStringResource(R.plurals.interval_hours, hours, hours)
}

private const val DAY_HOURS = 24
private const val WEEK_HOURS = 168

@Composable
private fun EditNodeDialog(form: NodeForm, onSave: (String, String, String) -> Unit, onDismiss: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(form.name) }
    var server by rememberSaveable { mutableStateOf(form.server) }
    var port by rememberSaveable { mutableStateOf(form.port.toString()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.proxies_edit)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm)) {
                OutlinedTextField(
                    name,
                    { name = it },
                    singleLine = true,
                    label = { Text(stringResource(R.string.node_name)) },
                    modifier = Modifier.testTag("node.name"),
                )
                OutlinedTextField(
                    server,
                    { server = it },
                    singleLine = true,
                    label = { Text(stringResource(R.string.node_server)) },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    modifier = Modifier.testTag("node.server"),
                )
                OutlinedTextField(
                    port,
                    { port = it.filter(Char::isDigit) },
                    singleLine = true,
                    label = { Text(stringResource(R.string.node_port)) },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.testTag("node.port"),
                )
                Text(
                    stringResource(R.string.node_edit_note),
                    style = MaterialTheme.typography.bodySmall,
                    color = LocalBrandPalette.current.text2,
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onSave(name, server, port) },
                enabled = name.isNotBlank() && server.isNotBlank() && port.isNotBlank(),
                modifier = Modifier.testTag("action.save"),
            ) {
                Text(stringResource(R.string.action_save))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

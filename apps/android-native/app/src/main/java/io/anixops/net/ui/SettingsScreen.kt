package io.anixops.net.ui

import android.os.Build
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.OnDemandSettings
import io.anixops.net.core.RuntimeSnapshot
import io.anixops.net.core.StatusFact
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

/** What the settings page can ask for. Permissions are the app's job, so these come from [AnixApp]. */
data class SettingsActions(
    val setMode: (AppMode) -> Unit = {},
    /** Opens the system's per-app language page; null where Android has none (before 13). */
    val openLanguageSettings: (() -> Unit)? = null,
    val toggleNotification: (NotificationKind) -> Unit = {},
    /** Asks for the notification permission, or opens the app's notification settings once it cannot be asked. */
    val allowNotifications: () -> Unit = {},
    /** Asks for precise location, which the Wi-Fi name needs. */
    val allowPreciseLocation: () -> Unit = {},
    /** Opens the system's location settings, to turn location on. */
    val openLocationSettings: () -> Unit = {},
    /** Explains, then asks for location "all the time", for named rules in the background. */
    val allowBackgroundLocation: () -> Unit = {},
    val setOnDemandEnabled: (Boolean) -> Unit = {},
    val setTheme: (AppTheme) -> Unit = {},
    val setAutoFastest: (Boolean) -> Unit = {},
    val setAutoUpdateSubscriptions: (Boolean) -> Unit = {},
    val addWifiRule: (String) -> Unit = {},
    val setWifiRule: (ssid: String, action: String) -> Unit = { _, _ -> },
    val removeWifiRule: (String) -> Unit = {},
    val fillCurrentNetwork: () -> Unit = {},
    val setOtherWifi: (String) -> Unit = {},
    val setCellular: (String) -> Unit = {},
    val setOther: (String) -> Unit = {},
    val validateConfiguration: () -> Unit = {},
    val restartCore: () -> Unit = {},
    val setCrashReports: (Boolean) -> Unit = {},
    val createDiagnostics: () -> Unit = {},
    val openTerms: () -> Unit = {},
    val openPrivacy: () -> Unit = {},
    /** Opens the download page in the browser; offered only when the app did not come from Google Play. */
    val openDownloadPage: () -> Unit = {},
    val openLogs: () -> Unit = {},
    val openTraffic: () -> Unit = {},
    /** The sub-pages of the first screen; each is a [SettingsPage]. */
    val openNotifications: () -> Unit = {},
    val openWifiRules: () -> Unit = {},
    val openPrivacyPage: () -> Unit = {},
    val openAdvanced: () -> Unit = {},
    /** 外部工具访问, opened from 高级. */
    val openComputerAccess: () -> Unit = {},
)

/** The Wi-Fi rule actions, in the order every client offers them. */
private val OnDemandActions = listOf("connect", "disconnect", "ignore")

/**
 * 设置: only the everyday items (使用方式 and language, 连接, 通知, about); the rest sits one level down, in
 * [NotificationsScreen], [WifiRulesScreen], [PrivacyScreen] and [AdvancedScreen], so the page stays short for most
 * people (docs/ui-ux.md: rarely used settings go behind 更多). Android has no start-after-login or auto-connect
 * (the VPN consent is asked in the window), as on the other clients' Android column.
 */
@Composable
fun SettingsScreen(
    mode: AppMode,
    version: String,
    termsVersion: String,
    state: SettingsState,
    actions: SettingsActions,
    modifier: Modifier = Modifier,
) {
    val enabled = !state.busy
    Page(stringResource(R.string.nav_settings), modifier) {
        GeneralSection(mode, state.theme, actions)
        Section(stringResource(R.string.settings_connection)) {
            SwitchRow(
                stringResource(R.string.settings_auto_fastest),
                stringResource(R.string.settings_auto_fastest_hint),
                checked = state.autoFastest,
                enabled = true,
                onChange = actions.setAutoFastest,
                tag = "settings.auto_fastest",
            )
            RowDivider()
            SwitchRow(
                stringResource(R.string.settings_auto_update),
                stringResource(R.string.settings_auto_update_hint),
                checked = state.autoUpdateSubscriptions,
                enabled = true,
                onChange = actions.setAutoUpdateSubscriptions,
                tag = "settings.auto_update_subscriptions",
            )
            state.onDemand?.let { settings ->
                RowDivider()
                SwitchRow(
                    stringResource(R.string.wifi_rules_enabled),
                    hint = null,
                    checked = settings.enabled,
                    enabled = enabled,
                    onChange = actions.setOnDemandEnabled,
                    tag = "settings.wifi_rules_enabled",
                )
                // The rules are kept while the switch is off, so they can be edited before it is turned on.
                NavRow(
                    stringResource(R.string.wifi_rules),
                    pluralStringResource(R.plurals.wifi_rule_count, settings.wifi.size, settings.wifi.size),
                    actions.openWifiRules,
                    divider = true,
                    tag = "settings.nav.wifi_rules",
                )
            }
        }
        Section(null) {
            val hasNotifications = state.notifications != null
            if (hasNotifications) NavRow(stringResource(R.string.notifications), null, actions.openNotifications, tag = "settings.nav.notifications")
            NavRow(
                stringResource(R.string.settings_privacy_page),
                null,
                actions.openPrivacyPage,
                divider = hasNotifications,
                tag = "settings.nav.privacy",
            )
            NavRow(stringResource(R.string.settings_advanced), null, actions.openAdvanced, divider = true, tag = "settings.nav.advanced")
        }
        Section(stringResource(R.string.settings_about)) {
            InfoRow(stringResource(R.string.settings_version), version)
            // Static, no network: Google Play updates its own installs; any other install opens the download page.
            // One node that is named after its row (the accessibility services read its description).
            val updateLabel = stringResource(R.string.settings_update)
            val updateValue = stringResource(
                if (state.system.updateSource == UpdateSource.GooglePlay) R.string.settings_update_play else R.string.settings_update_download,
            )
            Box(
                Modifier
                    .testTag(UPDATE_TAG)
                    .semantics(mergeDescendants = true) { contentDescription = "$updateLabel $updateValue" },
            ) {
                when (state.system.updateSource) {
                    UpdateSource.GooglePlay -> InfoRow(
                        updateLabel,
                        updateValue,
                        divider = true,
                    )
                    UpdateSource.Other -> InfoRow(
                        updateLabel,
                        updateValue,
                        divider = true,
                        onClick = actions.openDownloadPage,
                    )
                }
            }
            InfoRow(
                stringResource(R.string.terms),
                stringResource(R.string.terms_version, termsVersion),
                divider = true,
                onClick = actions.openTerms,
                tag = "settings.terms",
            )
            InfoRow(
                stringResource(R.string.privacy_policy),
                stringResource(R.string.action_view),
                divider = true,
                onClick = actions.openPrivacy,
            )
        }
    }
}

/** The test tag of the update row of 设置 › 关于. */
const val UPDATE_TAG = "settings.update"

/** A row that opens a sub-page: [summary] (if any) and a chevron at the end. */
@Composable
private fun NavRow(label: String, summary: String?, onClick: () -> Unit, divider: Boolean = false, tag: String? = null) {
    InfoRow(label, if (summary == null) "›" else "$summary ›", divider = divider, onClick = onClick, tag = tag)
}

/** 通知: the switches, what they mean, and the system permission when it is off. */
@Composable
fun NotificationsScreen(state: SettingsState, actions: SettingsActions, onBack: () -> Unit, modifier: Modifier = Modifier) {
    val enabled = !state.busy
    Page(stringResource(R.string.notifications), modifier, onBack = onBack) {
        state.notifications?.let { notifications ->
            Column {
                Section(null) {
                    NotificationKind.entries.forEachIndexed { index, kind ->
                        if (index > 0) RowDivider()
                        SwitchRow(
                            stringResource(notificationLabel(kind)),
                            stringResource(notificationHint(kind)),
                            checked = when (kind) {
                                NotificationKind.Scripts -> notifications.scripts
                                NotificationKind.Connection -> notifications.connection
                                NotificationKind.Subscriptions -> notifications.subscriptions
                            },
                            enabled = enabled,
                            tag = if (index == 0) "settings.notifications" else null,
                            onChange = { actions.toggleNotification(kind) },
                        )
                    }
                }
                Note(stringResource(R.string.notifications_note))
                if (!state.system.notifications) {
                    SystemRow(
                        stringResource(R.string.notifications_blocked),
                        stringResource(R.string.action_allow),
                        actions.allowNotifications,
                    )
                }
            }
        }
    }
}

/** Wi-Fi 规则: the rule list, the editor and the location permissions the names need. The on/off switch stays on 设置. */
@Composable
fun WifiRulesScreen(state: SettingsState, actions: SettingsActions, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Page(stringResource(R.string.wifi_rules), modifier, onBack = onBack) {
        state.onDemand?.let { WifiRulesSection(it, state.currentSsid, state.system, !state.busy, actions) }
    }
}

/** 高级: the proxy core's status, its maintenance actions and 外部工具访问. */
@Composable
fun AdvancedScreen(
    snapshot: RuntimeSnapshot?,
    state: SettingsState,
    actions: SettingsActions,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Page(stringResource(R.string.settings_advanced), modifier, onBack = onBack) {
        CoreSection(snapshot?.core, !state.busy, actions)
        Section(null) {
            NavRow(stringResource(R.string.computer_access), null, actions.openComputerAccess, tag = "settings.nav.computers")
        }
    }
}

/** 隐私与诊断: crash reports, the diagnostics report, and the logs and traffic pages. */
@Composable
fun PrivacyScreen(state: SettingsState, actions: SettingsActions, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Page(stringResource(R.string.settings_privacy_page), modifier, onBack = onBack) {
        DiagnosticsSection(state, !state.busy, actions)
        Section(stringResource(R.string.activity)) {
            InfoRow(stringResource(R.string.logs), stringResource(R.string.action_view), onClick = actions.openLogs, tag = "activity.nav.logs")
            InfoRow(
                stringResource(R.string.traffic_stats),
                stringResource(R.string.action_view),
                divider = true,
                onClick = actions.openTraffic,
                tag = "activity.nav.traffic",
            )
        }
    }
}

@Composable
private fun GeneralSection(mode: AppMode, theme: AppTheme, actions: SettingsActions) {
    Section(stringResource(R.string.settings_general)) {
        Row(
            Modifier.testTag(ROW_TAG).fillMaxWidth().heightIn(min = RowMinHeight).padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xxs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(BrandSpacing.md),
        ) {
            Text(stringResource(R.string.settings_usage), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            SingleChoiceSegmentedButtonRow {
                AppMode.entries.forEachIndexed { index, option ->
                    SegmentedButton(
                        modifier = if (index == 0) Modifier.testTag("settings.mode") else Modifier,
                        selected = option == mode,
                        onClick = { actions.setMode(option) },
                        shape = SegmentedButtonDefaults.itemShape(index, AppMode.entries.size),
                    ) {
                        Text(stringResource(if (option == AppMode.Proxy) R.string.mode_proxy else R.string.mode_debug))
                    }
                }
            }
        }
        var choosing by remember { mutableStateOf(false) }
        Box {
            InfoRow(
                stringResource(R.string.settings_appearance),
                stringResource(themeLabel(theme)),
                divider = true,
                onClick = { choosing = true },
                tag = "settings.appearance",
            )
            DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                AppTheme.entries.forEach { option ->
                    DropdownMenuItem(
                        text = { Text(stringResource(themeLabel(option))) },
                        onClick = {
                            choosing = false
                            actions.setTheme(option)
                        },
                        trailingIcon = if (option == theme) {
                            { Icon(Icons.Filled.Check, contentDescription = stringResource(R.string.settings_appearance_current)) }
                        } else {
                            null
                        },
                    )
                }
            }
        }
        actions.openLanguageSettings?.let { open ->
            val locale = LocalConfiguration.current.locales[0]
            InfoRow(
                stringResource(R.string.settings_language),
                locale.getDisplayName(locale).replaceFirstChar { it.titlecase(locale) },
                divider = true,
                onClick = open,
            )
        }
    }
}

/** The install check's result in words; a state the app does not know reads as still checking. */
@StringRes
private fun integrityLabel(state: String): Int = when (state) {
    "verified" -> R.string.integrity_verified
    "unverified" -> R.string.integrity_unverified
    "damaged" -> R.string.integrity_damaged
    "invalid" -> R.string.integrity_invalid
    else -> R.string.integrity_checking
}

@StringRes
private fun themeLabel(theme: AppTheme): Int = when (theme) {
    AppTheme.System -> R.string.appearance_system
    AppTheme.Light -> R.string.appearance_light
    AppTheme.Dark -> R.string.appearance_dark
}

@StringRes
private fun notificationLabel(kind: NotificationKind): Int = when (kind) {
    NotificationKind.Scripts -> R.string.notifications_scripts
    NotificationKind.Connection -> R.string.notifications_connection
    NotificationKind.Subscriptions -> R.string.notifications_subscriptions
}

@StringRes
private fun notificationHint(kind: NotificationKind): Int = when (kind) {
    NotificationKind.Scripts -> R.string.notifications_scripts_hint
    NotificationKind.Connection -> R.string.notifications_connection_hint
    NotificationKind.Subscriptions -> R.string.notifications_subscriptions_hint
}

@Composable
private fun WifiRulesSection(
    settings: OnDemandSettings,
    currentSsid: String?,
    system: SystemAccess,
    enabled: Boolean,
    actions: SettingsActions,
) {
    var draft by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(currentSsid) { if (currentSsid != null) draft = currentSsid }
    val name = draft.trim()
    val canAdd = SettingsViewModel.ssidFits(name) && settings.wifi.none { it.ssid == name }
    val add = {
        if (canAdd) {
            actions.addWifiRule(name)
            draft = ""
        }
    }
    Column {
        // The form is not a row of the card (a card holds rows, alignment.md G7): it sits above the list it adds to.
        Column(
            modifier = Modifier.padding(bottom = BrandSpacing.lg),
            verticalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
        ) {
            OutlinedTextField(
                value = draft,
                onValueChange = { draft = it },
                singleLine = true,
                label = { Text(stringResource(R.string.wifi_name)) },
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { add() }),
                modifier = Modifier.fillMaxWidth(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs)) {
                OutlinedButton(onClick = actions.fillCurrentNetwork, enabled = enabled) {
                    Text(stringResource(R.string.wifi_current_network))
                }
                OutlinedButton(onClick = add, enabled = enabled && canAdd, modifier = Modifier.testTag("settings.on_demand_add")) {
                    Text(stringResource(R.string.wifi_add))
                }
            }
        }
        Section(stringResource(R.string.wifi_rules), modifier = Modifier.testTag("settings.on_demand")) {
            FoldedList(settings.wifi) { rule ->
                ActionRow(rule.ssid, rule.action, enabled, { actions.setWifiRule(rule.ssid, it) }) {
                    IconButton(onClick = { actions.removeWifiRule(rule.ssid) }, enabled = enabled) {
                        Icon(Icons.Filled.Delete, contentDescription = stringResource(R.string.wifi_rule_remove, rule.ssid))
                    }
                }
            }
            if (settings.wifi.isNotEmpty()) RowDivider()
            ActionRow(stringResource(R.string.wifi_other), settings.otherWifi, enabled, actions.setOtherWifi)
            RowDivider()
            ActionRow(stringResource(R.string.wifi_cellular), settings.cellular, enabled, actions.setCellular)
            RowDivider()
            ActionRow(stringResource(R.string.wifi_wired_other), settings.other, enabled, actions.setOther)
        }
        Note(stringResource(R.string.wifi_rules_note))
        if (settings.enabled) {
            // Why named rules may not apply, and the way to fix it: precise location, location on, then
            // location "all the time" for the background.
            when {
                !system.preciseLocation -> SystemRow(
                    stringResource(R.string.wifi_precise_location_off),
                    stringResource(R.string.action_allow),
                    actions.allowPreciseLocation,
                )
                !system.locationOn -> SystemRow(
                    stringResource(R.string.wifi_location_off),
                    stringResource(R.string.action_open_settings),
                    actions.openLocationSettings,
                )
                Permissions.offersBackgroundLocation(
                    Build.VERSION.SDK_INT,
                    namedRules = settings.wifi.isNotEmpty(),
                    precise = system.preciseLocation,
                    background = system.backgroundLocation,
                ) -> SystemRow(
                    stringResource(R.string.wifi_background_location_off),
                    stringResource(R.string.action_allow),
                    actions.allowBackgroundLocation,
                )
            }
        }
    }
}

/** What the system does not allow yet, under a section, with the button that fixes it. */
@Composable
private fun SystemRow(text: String, action: String, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = BrandSpacing.md),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = LocalBrandPalette.current.text2,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onClick) { Text(action) }
    }
}

/** A network and what the rules do on it, picked from a menu; [trailing] sits at the end (the delete button). */
@Composable
private fun ActionRow(
    label: String,
    action: String,
    enabled: Boolean,
    onChoose: (String) -> Unit,
    trailing: @Composable () -> Unit = {},
) {
    var open by remember { mutableStateOf(false) }
    Row(
        modifier = Modifier
            .testTag(ROW_TAG)
            .fillMaxWidth()
            .heightIn(min = RowMinHeight)
            .padding(start = BrandSpacing.md, end = BrandSpacing.md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Box {
            TextButton(onClick = { open = true }, enabled = enabled) {
                Text(stringResource(actionLabel(action)))
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                OnDemandActions.forEach { option ->
                    DropdownMenuItem(
                        text = { Text(stringResource(actionLabel(option))) },
                        trailingIcon = { if (option == action) Icon(Icons.Filled.Check, contentDescription = null) },
                        onClick = {
                            open = false
                            if (option != action) onChoose(option)
                        },
                    )
                }
            }
        }
        trailing()
    }
}

@StringRes
private fun actionLabel(action: String): Int = when (action) {
    "connect" -> R.string.wifi_action_connect
    "disconnect" -> R.string.wifi_action_disconnect
    else -> R.string.wifi_action_ignore
}

@Composable
private fun CoreSection(core: StatusFact?, enabled: Boolean, actions: SettingsActions) {
    Column {
        Section(stringResource(R.string.core)) {
            Row(
                modifier = Modifier
                    .testTag(ROW_TAG)
                    .fillMaxWidth()
                    .heightIn(min = RowMinHeight)
                    .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.sm),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
            ) {
                Text(stringResource(R.string.core), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                if (core != null) {
                    Box(
                        Modifier
                            .size(StatusDot)
                            .clip(CircleShape)
                            .background(toneColor(core.tone)),
                    )
                }
                Text(
                    coreLabel(core?.label),
                    style = MaterialTheme.typography.bodyLarge,
                    color = LocalBrandPalette.current.text2,
                    modifier = Modifier.testTag("settings.core_status"),
                )
            }
            InfoRow(
                stringResource(R.string.core_validate),
                stringResource(R.string.core_validate_action),
                divider = true,
                onClick = if (enabled) actions.validateConfiguration else null,
                tag = "settings.validate",
            )
            InfoRow(
                stringResource(R.string.core_restart),
                stringResource(R.string.core_restart_action),
                divider = true,
                onClick = if (enabled) actions.restartCore else null,
                tag = "settings.restart_core",
            )
        }
        Note(stringResource(R.string.core_note))
    }
}

private val StatusDot = 8.dp

/** The client's short status words, translated; anything unknown is shown as is (`labels.ts` `factLabel`). */
@Composable
internal fun coreLabel(label: String?): String = when {
    label == null -> stringResource(R.string.core_reading)
    label == "Running" || label.startsWith("Running (") || label.startsWith("Embedded engine running") ->
        stringResource(R.string.core_running)
    label == "Stopped" || label.startsWith("Stopped: ") -> stringResource(R.string.core_stopped)
    label == "Not used" -> stringResource(R.string.core_not_used)
    label.startsWith("Exited") -> stringResource(R.string.core_exited)
    else -> label
}

@Composable
private fun DiagnosticsSection(state: SettingsState, enabled: Boolean, actions: SettingsActions) {
    val health = state.health
    Section(stringResource(R.string.diagnostics)) {
        if (health != null) {
            SwitchRow(
                stringResource(R.string.crash_reports),
                stringResource(if (health.crashUploadConfigured) R.string.crash_reports_hint_upload else R.string.crash_reports_hint_local),
                checked = health.crashReports,
                enabled = enabled,
                onChange = actions.setCrashReports,
                tag = "settings.crash_reports",
            )
            RowDivider()
        }
        InfoRow(
            stringResource(R.string.diagnostics_report),
            stringResource(R.string.diagnostics_report_action),
            onClick = if (enabled) actions.createDiagnostics else null,
            tag = "activity.diagnostics",
        )
        health?.let {
            InfoRow(
                stringResource(R.string.integrity),
                stringResource(integrityLabel(it.integrity)),
                divider = true,
                valueTag = "settings.integrity",
            )
        }
        health?.coldStartMs?.let { ms ->
            InfoRow(stringResource(R.string.cold_start), stringResource(R.string.duration_ms, ms), divider = true)
        }
    }
}

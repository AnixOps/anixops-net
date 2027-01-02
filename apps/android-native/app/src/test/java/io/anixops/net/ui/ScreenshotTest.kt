package io.anixops.net.ui

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import com.github.takahirom.roborazzi.captureRoboImage
import io.anixops.net.R
import io.anixops.net.core.CaptureBody
import io.anixops.net.core.CaptureChunk
import io.anixops.net.core.CaptureConnection
import io.anixops.net.core.CaptureDirection
import io.anixops.net.core.CaptureExchange
import io.anixops.net.core.CaptureMessage
import io.anixops.net.core.CaptureSession
import io.anixops.net.core.CaptureStatus
import io.anixops.net.core.DataSource
import io.anixops.net.core.DecryptHost
import io.anixops.net.core.Delay
import io.anixops.net.core.DnsText
import io.anixops.net.core.Envelope
import io.anixops.net.core.FilterError
import io.anixops.net.core.FrameLog
import io.anixops.net.core.H2Frame
import io.anixops.net.core.MessageLog
import io.anixops.net.core.MeshAddressPlan
import io.anixops.net.core.MeshNetworkDraft
import io.anixops.net.core.MeshNetworkReview
import io.anixops.net.core.MeshRefusal
import io.anixops.net.core.StreamMessage
import io.anixops.net.core.StreamMessages
import io.anixops.net.core.TimelineEntry
import io.anixops.net.core.LogEntry
import io.anixops.net.core.LogsView
import io.anixops.net.core.MappingText
import io.anixops.net.core.MitmPlugin
import io.anixops.net.core.MyRules
import io.anixops.net.core.NativeGroup
import io.anixops.net.core.NodeRow
import io.anixops.net.core.NodeSection
import io.anixops.net.core.Overview
import io.anixops.net.core.ProxiesPage
import io.anixops.net.core.ProxiesView
import io.anixops.net.core.ReplayResponse
import io.anixops.net.core.RequestRow
import io.anixops.net.core.RuleHit
import io.anixops.net.core.RuleHitsView
import io.anixops.net.core.RuleSetStatus
import io.anixops.net.core.SubscriptionRow
import io.anixops.net.core.Traffic
import io.anixops.net.core.TrafficBar
import io.anixops.net.core.TrafficPage
import io.anixops.net.core.TrafficShare
import io.anixops.net.core.TrafficStatsView
import io.anixops.net.ui.theme.AnixTheme
import java.io.File
import java.util.TimeZone
import kotlinx.serialization.json.jsonArray
import io.anixops.net.ui.UiFixtures.connectedState
import io.anixops.net.ui.UiFixtures.decryptingState
import io.anixops.net.ui.UiFixtures.extensionsState
import io.anixops.net.ui.UiFixtures.overview
import io.anixops.net.ui.UiFixtures.settingsState
import io.anixops.net.ui.UiFixtures.snapshot
import io.anixops.net.ui.UiFixtures.tokyo
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The screenshot baselines (src/test/screenshots): each page in light and dark, Simplified Chinese and English,
 * phone and tablet. CI records them again and fails when they differ from the committed ones; a deliberate UI
 * change commits the new images with it (apps/android-native/README.md).
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35])
class ScreenshotTest {
    @Test
    fun homeConnectedPhoneLightZh() = capture("home-connected-phone-light-zh", PHONE, "zh-rCN", dark = false)

    @Test
    fun homeConnectedPhoneDarkZh() = capture("home-connected-phone-dark-zh", PHONE, "zh-rCN", dark = true)

    @Test
    fun homeSearchPhoneLightZh() = capture(
        "home-search-phone-light-zh",
        TALL_PHONE,
        "zh-rCN",
        dark = false,
        state = connectedState.copy(connectionQuery = "example", matchedConnections = listOf(3L, 1L)),
    )

    @Test
    fun connectionRoutePhoneLightZh() = capture(
        "connection-route-phone-light-zh",
        TALL_PHONE,
        "zh-rCN",
        dark = false,
        openConnection = 3L,
    )

    @Test
    fun homeConnectedPhoneLightEn() = capture("home-connected-phone-light-en", PHONE, "en", dark = false)

    @Test
    fun homeFailedPhoneLightZh() = capture(
        "home-failed-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        state = UiState(
            snapshot = snapshot.copy(connection = "Connection failed"),
            overview = overview.copy(state = "failed", traffic = null, error = "节点 tokyo-01 握手超时（10 秒）"),
        ),
    )

    @Test
    fun homeEmptyPhoneDarkEn() = capture(
        "home-empty-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        state = UiState(
            snapshot = snapshot.copy(connection = "Not connected", selectedNode = null, subscription = null),
            overview = Overview(state = "disconnected", egress = "node", canConnect = false),
        ),
    )

    @Test
    fun homeConnectedTabletLightZh() = capture("home-connected-tablet-light-zh", TABLET, "zh-rCN", dark = false)

    @Test
    fun homeConnectedTabletDarkEn() = capture("home-connected-tablet-dark-en", TABLET, "en", dark = true)

    @Test
    fun settingsPhoneLightZh() =
        capture("settings-phone-light-zh", PHONE, "zh-rCN", dark = false, destination = Destination.Settings)

    @Test
    fun settingsPhoneDarkEn() =
        capture("settings-phone-dark-en", PHONE, "en", dark = true, destination = Destination.Settings)

    @Test
    fun settingsTabletLightZh() =
        capture("settings-tablet-light-zh", TABLET, "zh-rCN", dark = false, destination = Destination.Settings)

    /** The whole page on one tall screen, with the Wi-Fi rules on so their rows show. */
    @Test
    fun settingsWholePagePhoneLightZh() =
        capture("settings-whole-page-phone-light-zh", TALL_PHONE, "zh-rCN", dark = false, destination = Destination.Settings)

    @Test
    fun settingsWholePagePhoneDarkEn() =
        capture("settings-whole-page-phone-dark-en", TALL_PHONE, "en", dark = true, destination = Destination.Settings)

    @Test
    fun logsPhoneLightZh() = capture(
        "logs-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Logs,
    )

    @Test
    fun logsPhoneDarkEn() = capture(
        "logs-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Logs,
    )

    @Test
    fun trafficPhoneLightZh() = capture(
        "traffic-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Traffic,
    )

    @Test
    fun trafficHostsPhoneDarkEn() = capture(
        "traffic-hosts-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Traffic,
        traffic = trafficState.copy(view = StatsView.Hosts),
    )

    @Test
    fun trafficTabletLightZh() = capture(
        "traffic-tablet-light-zh",
        TABLET,
        "zh-rCN",
        dark = false,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Traffic,
    )

    @Test
    fun settingsAdvancedPhoneLightZh() = capture(
        "settings-advanced-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Advanced,
    )

    @Test
    fun settingsPrivacyPhoneDarkEn() = capture(
        "settings-privacy-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Privacy,
    )

    @Test
    fun settingsWifiRulesPhoneLightZh() = capture(
        "settings-wifi-rules-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        destination = Destination.Settings,
        settingsPage = SettingsPage.WifiRules,
    )

    @Test
    fun settingsNotificationsPhoneDarkEn() = capture(
        "settings-notifications-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        destination = Destination.Settings,
        settingsPage = SettingsPage.Notifications,
    )

    /** More than five plugins fold behind the "show all" row. */
    @Test
    fun extensionsManyPluginsPhoneLightZh() = capture(
        "extensions-many-plugins-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        destination = Destination.Extensions,
        extensions = extensionsState.copy(
            plugins = extensionsState.plugins + (4..7).map { MitmPlugin(id = "p$it", name = "Plugin $it", level = "unsupported") },
        ),
    )

    @Test
    fun termsConsentPhoneLightZh() = captureTerms("terms-consent-phone-light-zh", PHONE, "zh-rCN", dark = false, consent = true)

    @Test
    fun termsConsentPhoneDarkEn() = captureTerms("terms-consent-phone-dark-en", PHONE, "en", dark = true, consent = true)

    @Test
    fun modeChoicePhoneLightZh() = captureModeChoice("mode-choice-phone-light-zh", PHONE, "zh-rCN", dark = false)

    @Test
    fun modeChoicePhoneDarkEn() = captureModeChoice("mode-choice-phone-dark-en", PHONE, "en", dark = true)

    @Test
    fun modeChoiceTabletLightZh() = captureModeChoice("mode-choice-tablet-light-zh", TABLET, "zh-rCN", dark = false)

    @Test
    fun termsViewerTabletLightZh() = captureTerms("terms-viewer-tablet-light-zh", TABLET, "zh-rCN", dark = false, consent = false)

    @Test
    fun proxiesPhoneLightZh() =
        capture("proxies-phone-light-zh", PHONE, "zh-rCN", dark = false, destination = Destination.Proxies)

    @Test
    fun proxiesPhoneDarkEn() =
        capture("proxies-phone-dark-en", PHONE, "en", dark = true, destination = Destination.Proxies)

    @Test
    fun proxiesTabletLightZh() =
        capture("proxies-tablet-light-zh", TABLET, "zh-rCN", dark = false, destination = Destination.Proxies)

    @Test
    fun proxiesEmptyPhoneLightZh() = capture(
        "proxies-empty-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        destination = Destination.Proxies,
        proxies = ProxiesState(loaded = true),
    )

    @Test
    fun rulesPhoneLightZh() = capture("rules-phone-light-zh", PHONE, "zh-rCN", dark = false, destination = Destination.Rules)

    @Test
    fun rulesPhoneDarkEn() = capture("rules-phone-dark-en", PHONE, "en", dark = true, destination = Destination.Rules)

    @Test
    fun rulesTabletLightZh() =
        capture("rules-tablet-light-zh", TABLET, "zh-rCN", dark = false, destination = Destination.Rules)

    /** The whole page on one tall screen, with 自定义 DNS chosen so its editor shows too. */
    @Test
    fun rulesWholePagePhoneLightZh() = capture(
        "rules-whole-page-phone-light-zh",
        TALL_PHONE,
        "zh-rCN",
        dark = false,
        state = connectedState.copy(snapshot = snapshot.copy(dnsPreset = "custom", blockQuic = true)),
        destination = Destination.Rules,
    )

    @Test
    fun rulesWholePagePhoneDarkEn() = capture(
        "rules-whole-page-phone-dark-en",
        TALL_PHONE,
        "en",
        dark = true,
        state = connectedState.copy(snapshot = snapshot.copy(dnsPreset = "custom", blockQuic = true)),
        destination = Destination.Rules,
    )

    @Test
    fun requestsPhoneLightZh() = captureRequests("requests-phone-light-zh", PHONE, "zh-rCN", dark = false)

    @Test
    fun requestsPhoneDarkEn() = captureRequests("requests-phone-dark-en", PHONE, "en", dark = true)

    @Test
    fun requestsTabletLightZh() = captureRequests("requests-tablet-light-zh", TABLET, "zh-rCN", dark = false)

    @Test
    fun requestsFilterErrorPhoneLightEn() = captureRequests(
        "requests-filter-error-phone-light-en",
        PHONE,
        "en",
        dark = false,
        requests = requestsState.copy(typed = "status:>=4x", quick = setOf("json"), rows = emptyList(), error = FilterError("invalid_filter", at = 10)),
    )

    @Test
    fun requestsNotConnectedPhoneLightZh() = captureRequests(
        "requests-not-connected-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        state = UiState(
            snapshot = snapshot.copy(connection = "Not connected", directEgress = true),
            overview = Overview(state = "disconnected", egress = "direct", canConnect = true),
        ),
        requests = RequestsState(loaded = true, setup = listOf("connect", "decryption", "domains", "capture")),
    )

    @Test
    fun requestsCaptureOffPhoneDarkZh() = captureRequests(
        "requests-capture-off-phone-dark-zh",
        PHONE,
        "zh-rCN",
        dark = true,
        requests = RequestsState(capture = CaptureStatus(maxTotalBytes = 268_435_456), loaded = true, setup = listOf("domains", "capture")),
    )

    @Test
    fun requestsSetupPhoneLightEn() = captureRequests(
        "requests-setup-phone-light-en",
        PHONE,
        "en",
        dark = false,
        requests = requestsState.copy(setup = listOf("certificate", "domains")),
    )

    @Test
    fun requestDetailPhoneLightZh() = captureRequests(
        "request-detail-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        requests = requestsState.copy(opened = openedRequest),
    )

    @Test
    fun requestDetailWholePagePhoneDarkEn() = captureRequests(
        "request-detail-whole-page-phone-dark-en",
        TALL_PHONE,
        "en",
        dark = true,
        requests = requestsState.copy(opened = openedRequest),
    )

    @Test
    fun requestStreamPhoneLightZh() = captureRequests(
        "request-stream-phone-light-zh",
        TALL_PHONE,
        "zh-rCN",
        dark = false,
        requests = requestsState.copy(opened = streamRequest),
    )

    @Test
    fun requestStreamPhoneDarkEn() = captureRequests(
        "request-stream-phone-dark-en",
        TALL_PHONE,
        "en",
        dark = true,
        requests = requestsState.copy(opened = streamRequest.copy(frameNotable = true)),
    )

    @Test
    fun replayPhoneLightZh() = captureRequests(
        "replay-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        requests = requestsState.copy(opened = openedRequest, replay = replayDraft),
    )

    @Test
    fun replayAnswerWholePagePhoneDarkEn() = captureRequests(
        "replay-answer-whole-page-phone-dark-en",
        TALL_PHONE,
        "en",
        dark = true,
        requests = requestsState.copy(opened = openedRequest, replay = replayAnswered),
    )

    @Test
    fun sessionsPhoneLightZh() = captureRequests(
        "sessions-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        requests = requestsState.copy(sessions = sessionsPage),
    )

    @Test
    fun sessionsEmptyPhoneDarkEn() = captureRequests(
        "sessions-empty-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        requests = requestsState.copy(sessions = SessionsPage(loaded = true, protection = "keystore")),
    )

    @Test
    fun requestsConnectionsPhoneLightZh() = captureRequests(
        "requests-connections-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        state = connectedState,
        requests = requestsState.copy(showConnections = true),
    )

    @Test
    fun connectionWholePagePhoneDarkEn() = captureRequests(
        "connection-whole-page-phone-dark-en",
        TALL_PHONE,
        "en",
        dark = true,
        requests = requestsState.copy(connection = connectionView),
    )

    @Test
    fun connectionTlsPhoneLightZh() = captureRequests(
        "connection-tls-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        requests = requestsState.copy(connection = tlsConnectionView),
    )

    @Test
    fun extensionsPhoneLightZh() =
        capture("extensions-phone-light-zh", PHONE, "zh-rCN", dark = false, state = decryptingState, destination = Destination.Extensions)

    @Test
    fun extensionsPhoneDarkEn() =
        capture("extensions-phone-dark-en", PHONE, "en", dark = true, state = decryptingState, destination = Destination.Extensions)

    @Test
    fun extensionsTabletLightZh() =
        capture("extensions-tablet-light-zh", TABLET, "zh-rCN", dark = false, state = decryptingState, destination = Destination.Extensions)

    @Test
    fun extensionsWholePagePhoneDarkZh() = capture(
        "extensions-whole-page-phone-dark-zh",
        TALL_PHONE,
        "zh-rCN",
        dark = true,
        state = decryptingState,
        destination = Destination.Extensions,
    )

    @Test
    fun mappingEditorPhoneLightZh() = capture(
        "mapping-editor-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        mode = AppMode.Debug,
        destination = Destination.Rewrite,
        extensions = extensionsState.copy(editingMapping = extensionsState.mappings.first()),
    )

    @Test
    fun mappingEditorRemotePhoneDarkEn() = capture(
        "mapping-editor-remote-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        mode = AppMode.Debug,
        destination = Destination.Rewrite,
        extensions = extensionsState.copy(editingMapping = extensionsState.mappings.last()),
    )

    @Test
    fun rewriteEmptyPhoneLightEn() = capture(
        "rewrite-empty-phone-light-en",
        PHONE,
        "en",
        dark = false,
        mode = AppMode.Debug,
        destination = Destination.Rewrite,
        extensions = ExtensionsState(loaded = true),
    )

    @Test
    fun egressPhoneLightZh() = capture(
        "egress-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        state = connectedState.copy(nodeCount = 4),
        mode = AppMode.Debug,
        destination = Destination.Egress,
        debugExit = DebugExit.Node,
    )

    @Test
    fun egressDirectPhoneDarkEn() = capture(
        "egress-direct-phone-dark-en",
        PHONE,
        "en",
        dark = true,
        state = connectedState.copy(nodeCount = 4),
        mode = AppMode.Debug,
        destination = Destination.Egress,
    )

    @Test
    fun egressNoNodesPhoneLightZh() = capture(
        "egress-no-nodes-phone-light-zh",
        PHONE,
        "zh-rCN",
        dark = false,
        mode = AppMode.Debug,
        destination = Destination.Egress,
        proxies = ProxiesState(loaded = true),
        debugExit = DebugExit.Node,
    )

    @Test
    fun egressTabletLightZh() = capture(
        "egress-tablet-light-zh",
        TABLET,
        "zh-rCN",
        dark = false,
        state = connectedState.copy(nodeCount = 4),
        mode = AppMode.Debug,
        destination = Destination.Egress,
        debugExit = DebugExit.Node,
    )

    @Test
    fun egressRulesPhoneDarkZh() = capture(
        "egress-rules-phone-dark-zh",
        PHONE,
        "zh-rCN",
        dark = true,
        mode = AppMode.Debug,
        destination = Destination.Egress,
        egressRules = true,
    )

    @Test
    fun homeMeshPhoneLightZh() = capture("home-mesh-phone-light-zh", PHONE, "zh-rCN", dark = false, mesh = MeshFixtures.state)

    @Test
    fun meshMembersPhoneLightZh() = captureMesh("mesh-members-phone-light-zh", PHONE, "zh-rCN", dark = false, MeshTab.Members)

    /** The tall screen keeps the 监测节点 group, below the member rows, in view. */
    @Test
    fun meshMonitorsFoldedPhoneLightZh() = capture(
        "mesh-monitors-folded-phone-light-zh", TALL_PHONE, "zh-rCN", dark = false,
        mesh = MeshFixtures.monitorState(open = false), meshTab = MeshTab.Members,
    )

    @Test
    fun meshMonitorsOpenPhoneLightZh() = capture(
        "mesh-monitors-open-phone-light-zh", TALL_PHONE, "zh-rCN", dark = false,
        mesh = MeshFixtures.monitorState(open = true), meshTab = MeshTab.Members,
    )

    @Test
    fun meshMembersPhoneDarkZh() = captureMesh("mesh-members-phone-dark-zh", PHONE, "zh-rCN", dark = true, MeshTab.Members)

    @Test
    fun meshMembersPhoneLightEn() = captureMesh("mesh-members-phone-light-en", PHONE, "en", dark = false, MeshTab.Members)

    @Test
    fun meshSubnetsPhoneLightZh() = captureMesh("mesh-subnets-phone-light-zh", PHONE, "zh-rCN", dark = false, MeshTab.Subnets)

    @Test
    fun meshPathsPhoneDarkZh() = captureMesh("mesh-paths-phone-dark-zh", PHONE, "zh-rCN", dark = true, MeshTab.Paths)

    @Test
    fun meshMembersTabletLightZh() = captureMesh("mesh-members-tablet-light-zh", TABLET, "zh-rCN", dark = false, MeshTab.Members)

    @Test
    fun meshManagedJoinPhoneLightZh() = captureMeshManaged("mesh-managed-join-phone-light-zh", dark = false, "join")

    @Test
    fun meshManagedJoinPhoneDarkZh() = captureMeshManaged("mesh-managed-join-phone-dark-zh", dark = true, "join")

    @Test
    fun meshManagedOffPhoneLightZh() = captureMeshManaged("mesh-managed-off-phone-light-zh", dark = false, "off")

    @Test
    fun meshManagedPendingPhoneLightZh() = captureMeshManaged("mesh-managed-pending-phone-light-zh", dark = false, "pending")

    @Test
    fun meshManagedActivePhoneLightZh() = captureMeshManaged("mesh-managed-active-phone-light-zh", dark = false, "active")

    @Test
    fun meshManagedActivePhoneDarkZh() = captureMeshManaged("mesh-managed-active-phone-dark-zh", dark = true, "active")

    @Test
    fun meshManagedFailedPhoneLightZh() = captureMeshManaged("mesh-managed-failed-phone-light-zh", dark = false, "failed")

    @Test
    fun meshRegionPhoneLightZh() = captureMeshRegion("mesh-region-phone-light-zh", "zh-rCN", dark = false, MeshFixtures.state)

    @Test
    fun meshRegionPhoneDarkZh() = captureMeshRegion("mesh-region-phone-dark-zh", "zh-rCN", dark = true, MeshFixtures.state)

    @Test
    fun meshRegionPhoneLightEn() = captureMeshRegion("mesh-region-phone-light-en", "en", dark = false, MeshFixtures.state)

    @Test
    fun meshRegionRejectedPhoneLightZh() =
        captureMeshRegion("mesh-region-rejected-phone-light-zh", "zh-rCN", dark = false, MeshFixtures.rejectedState)

    @Test
    fun meshMembersRejectedPhoneLightZh() =
        capture("mesh-members-rejected-phone-light-zh", PHONE, "zh-rCN", dark = false, mesh = MeshFixtures.rejectedState, meshTab = MeshTab.Members)

    @Test
    fun meshSubnetsPhoneDarkZh() = captureMesh("mesh-subnets-phone-dark-zh", PHONE, "zh-rCN", dark = true, MeshTab.Subnets)

    @Test
    fun meshSubnetsPhoneLightEn() = captureMesh("mesh-subnets-phone-light-en", PHONE, "en", dark = false, MeshTab.Subnets)

    @Test
    fun meshEditPhoneLightZh() = captureMeshEdit("mesh-edit-phone-light-zh", PHONE, "zh-rCN", dark = false)

    @Test
    fun meshEditPhoneDarkZh() = captureMeshEdit("mesh-edit-phone-dark-zh", PHONE, "zh-rCN", dark = true)

    @Test
    fun meshEditPhoneLightEn() = captureMeshEdit("mesh-edit-phone-light-en", PHONE, "en", dark = false)

    @Test
    fun meshEditNarrowDarkZh() = captureMeshEdit("mesh-edit-narrow-dark-zh", NARROW_PHONE, "zh-rCN", dark = true)

    @Test
    fun meshEditRefusedNarrowDarkZh() = captureMeshEdit(
        "mesh-edit-refused-narrow-dark-zh", NARROW_PHONE, "zh-rCN", dark = true, refused = true,
    )

    @Test
    fun meshAddPhoneLightZh() = captureMeshAdd("mesh-add-phone-light-zh", PHONE, "zh-rCN", dark = false, auto = false)

    @Test
    fun meshAddPhoneDarkEn() = captureMeshAdd("mesh-add-phone-dark-en", PHONE, "en", dark = true, auto = false)

    @Test
    fun meshAddAutoPhoneLightZh() = captureMeshAdd("mesh-add-auto-phone-light-zh", PHONE, "zh-rCN", dark = false, auto = true)

    @Test
    fun meshAddAutoNarrowDarkZh() = captureMeshAdd("mesh-add-auto-narrow-dark-zh", NARROW_PHONE, "zh-rCN", dark = true, auto = true)

    @Test
    fun meshAcquiringPhoneLightZh() =
        capture("mesh-acquiring-phone-light-zh", PHONE, "zh-rCN", dark = false, mesh = MeshFixtures.acquiringState, meshTab = MeshTab.Members)

    /**
     * 添加网络 with the kernel pinned by this build, which takes no blank address ([auto] false: the address is
     * required and there is no range field), and with one that assigns addresses ([auto]: blank allowed, the range
     * field shows). 「内网域名」 is a native switch, on.
     */
    private fun captureMeshAdd(name: String, device: String, locale: String, dark: Boolean, auto: Boolean) {
        RuntimeEnvironment.setQualifiers("$locale-$device-${if (dark) "night" else "notnight"}-xhdpi")
        val plan = MeshAddPlan(
            address = "",
            range = "",
            standard = null,
            plan = MeshAddressPlan(
                mode = "auto",
                problem = if (auto) null else "address_missing",
                hintId = if (auto) "mesh.add.address_hint" else "mesh.add.address_hint_required",
                autoAddress = auto,
            ),
        )
        shoot(name, locale, dark, form = true, verify = {
            val hint = if (auto) R.string.mesh_add_address_hint else R.string.mesh_add_address_hint_required
            compose.onNodeWithText(RuntimeEnvironment.getApplication().getString(hint)).assertIsDisplayed()
            if (auto) compose.onNodeWithTag(MESH_ADD_RANGE_TAG).assertIsDisplayed() else compose.onNodeWithTag(MESH_ADD_RANGE_TAG).assertDoesNotExist()
            compose.onNodeWithTag(MESH_ADD_DNS_TAG).assertIsDisplayed().assertIsOn()
            compose.onNodeWithTag(MESH_ADD_JOIN_TAG).assertIsNotEnabled()
        }) {
            AnixTheme {
                Surface { MeshNetworkScreen(taken = emptySet(), plan = plan, askPlan = {}, join = {}, onBack = {}) }
            }
        }
    }

    private fun captureMeshEdit(name: String, device: String, locale: String, dark: Boolean, refused: Boolean = false) {
        RuntimeEnvironment.setQualifiers("$locale-$device-${if (dark) "night" else "notnight"}-xhdpi")
        val initial = MeshNetworkDraft(
            name = "orchard",
            peers = "udp://192.0.2.10:11010\nudp://[2001:db8::2%0003]:443",
            address = "192.0.2.5/24",
            forwardSecrecy = device != NARROW_PHONE,
        )
        val draftAddress = if (refused) "192.0.2.6/24" else initial.address
        val editor = MeshNetworkEdit(
            network = initial.name,
            initial = initial,
            draft = if (refused) initial.copy(address = "192.0.2.6/24") else initial,
            review = MeshNetworkReview(
                changed = refused,
                fields = if (refused) listOf("address") else emptyList(),
                // The shared view's reading of the address: 保存 stays off until it has answered.
                plan = MeshAddressPlan(mode = "fixed", address = draftAddress),
                peers = Envelope.json.parseToJsonElement(
                    """[{"server":"192.0.2.10","port":11010,"transport":"udp"},""" +
                        """{"server":"2001:db8::2%0003","port":443,"transport":"udp"}]""",
                ).jsonArray,
            ),
            loading = false,
            refusal = if (refused) MeshRefusal("not_allowed") else null,
        )
        shoot(name, locale, dark, form = true, verify = {
            val save = compose.onNodeWithTag(MESH_EDIT_SAVE_TAG)
            if (refused) {
                save.assertIsDisplayed().assertIsEnabled()
                val reason = RuntimeEnvironment.getApplication().getString(R.string.mesh_edit_not_allowed)
                compose.onNodeWithText(reason).assertIsDisplayed()
            } else {
                save.assertIsNotEnabled()
            }
        }) {
            AnixTheme {
                Surface { MeshEditNetworkScreen(editor, MeshActions()) }
            }
        }
    }

    // 受管接入 in one state of the shared samples (MeshFixtures.managed); the enrolment form is sent with a button.
    private fun captureMeshManaged(name: String, dark: Boolean, state: String) {
        RuntimeEnvironment.setQualifiers("zh-rCN-$PHONE-${if (dark) "night" else "notnight"}-xhdpi")
        val view = MeshFixtures.managed(state)
        shoot(name, "zh-rCN", dark, form = view.canJoin) {
            AnixTheme {
                Surface { MeshManagedScreen(view, refusal = null, busy = false, actions = MeshActions(), onBack = {}) }
            }
        }
    }

    private fun captureMesh(name: String, device: String, locale: String, dark: Boolean, tab: MeshTab) =
        capture(name, device, locale, dark, mesh = MeshFixtures.state, meshTab = tab)

    private fun captureMeshRegion(name: String, locale: String, dark: Boolean, mesh: MeshState) =
        capture(name, PHONE, locale, dark, mesh = mesh, meshTab = MeshTab.Members, meshRegion = true)

    private fun capture(
        name: String,
        device: String,
        locale: String,
        dark: Boolean,
        state: UiState = connectedState,
        mode: AppMode = AppMode.Proxy,
        destination: Destination? = null,
        proxies: ProxiesState = proxiesState,
        rules: RulesState = rulesState,
        settingsPage: SettingsPage? = null,
        traffic: TrafficState = trafficState,
        extensions: ExtensionsState = extensionsState,
        debugExit: DebugExit = DebugExit.Direct,
        egressRules: Boolean = false,
        requests: RequestsState = requestsState,
        mesh: MeshState = MeshState(),
        meshTab: MeshTab? = null,
        meshRegion: Boolean = false,
        openConnection: Long? = null,
    ) {
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        RuntimeEnvironment.setQualifiers("$locale-$device-${if (dark) "night" else "notnight"}-xhdpi")
        shoot(name, locale, dark) {
            AnixTheme {
                AnixScaffold(
                    state = state,
                    mode = mode,
                    version = "0.3.0",
                    onModeChange = {},
                    proxiesState = proxies,
                    rulesState = rules,
                    settingsState = settingsState,
                    settings = SettingsActions(openLanguageSettings = {}),
                    termsVersion = "2.1.0",
                    logsState = logsState,
                    trafficState = traffic,
                    extensionsState = extensions,
                    debugExit = debugExit,
                    requestsState = requests,
                    initialSettingsPage = settingsPage,
                    initialEgressRules = egressRules,
                    initial = destination,
                    meshState = mesh,
                    initialMesh = meshTab,
                    initialMeshRegion = meshRegion,
                    initialOpenConnection = openConnection,
                )
            }
        }
    }

    private fun captureRequests(
        name: String,
        device: String,
        locale: String,
        dark: Boolean,
        state: UiState = connectedState.copy(overview = overview.copy(egress = "direct", node = null)),
        requests: RequestsState = requestsState,
    ) = capture(name, device, locale, dark, state = state, mode = AppMode.Debug, destination = Destination.Requests, requests = requests)

    private fun captureTerms(name: String, device: String, locale: String, dark: Boolean, consent: Boolean) {
        RuntimeEnvironment.setQualifiers("$locale-$device-${if (dark) "night" else "notnight"}-xhdpi")
        val markdown = File(TermsTest.TERMS_PATH).readText()
        shoot(name, locale, dark) {
            AnixTheme {
                TermsScreen(markdown, onAccept = if (consent) ({}) else null)
            }
        }
    }

    private fun captureModeChoice(name: String, device: String, locale: String, dark: Boolean) {
        RuntimeEnvironment.setQualifiers("$locale-$device-${if (dark) "night" else "notnight"}-xhdpi")
        shoot(name, locale, dark) {
            AnixTheme {
                ModeChoiceScreen(onChoose = {})
            }
        }
    }

    @get:Rule
    val compose = createEmptyComposeRule()

    /**
     * One screenshot: the page is composed once in an activity of its own to write `build/layout-dumps/<name>.layout.json`
     * (LayoutDump, read by .github/scripts/ui_geometry.py), that activity is closed, then Roborazzi composes it again and
     * records the picture, so the committed pictures do not depend on the dump. The two share the device qualifiers set
     * before; the checker looks the dump up in the picture's pixels (its calibration) and the sizes are compared here.
     * [form] is true for a page that is a form sent with a button, where a checkbox is allowed. [verify] can
     * assert that controls and messages appear in the first composition before writing the layout.
     */
    private fun shoot(
        name: String, language: String, dark: Boolean, form: Boolean = false, verify: () -> Unit = {},
        content: @Composable () -> Unit,
    ) {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val size = try {
            controller.get().setContent { content() }
            compose.waitForIdle()
            verify()
            LayoutDump.write(compose, name, language, dark, form)
        } finally {
            controller.pause().stop().destroy()
        }
        val picture = File("src/test/screenshots/$name.png")
        captureRoboImage(picture.path) { content() }
        val recorded = LayoutDump.pictureSize(picture)
        if (recorded != null) {
            assertEquals("$name: the picture is not the size of the page's root", size, recorded)
        }
    }

    private companion object {
        const val PHONE = "w411dp-h891dp"
        const val NARROW_PHONE = "w320dp-h1100dp"
        const val TABLET = "w1280dp-h800dp"
        const val TALL_PHONE = "w411dp-h3000dp"

        val rulesState = RulesState(
            myRules = MyRules(
                text = "# 公司内网直连\nDOMAIN-SUFFIX,corp.example.com,DIRECT\nDOMAIN-KEYWORD,ads,REJECT\nIP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
                count = 3,
            ),
            groups = listOf(
                NativeGroup(
                    tag = "Proxy",
                    groupType = "selector",
                    selected = "tokyo-01",
                    outbounds = listOf("tokyo-01", "osaka-02", "Auto"),
                    outboundLabels = listOf("东京 01", "大阪 02", "Auto"),
                ),
                NativeGroup(
                    tag = "Auto",
                    groupType = "urltest",
                    selected = "osaka-02",
                    outbounds = listOf("tokyo-01", "osaka-02"),
                    outboundLabels = listOf("东京 01", "大阪 02"),
                ),
            ),
            ruleSets = listOf(
                RuleSetStatus("china", "remote", entries = 8_412, updatedAtMs = 1_763_198_400_000),
                RuleSetStatus("ads", "remote", entries = 0, lastError = "HTTP 404"),
                RuleSetStatus("lan", "inline", entries = 12),
            ),
            missingData = listOf("asn-13335"),
            dataSources = listOf(DataSource("geoip-us", "https://lists.example.org/geoip/us.txt")),
            hits = RuleHitsView(
                generation = 1,
                rules = listOf(
                    RuleHit("DOMAIN-SUFFIX,corp.example.com", "DIRECT", hits = 412),
                    RuleHit("DOMAIN-KEYWORD,ads", "REJECT", hits = 37),
                    RuleHit("IP-CIDR,10.0.0.0/8", "DIRECT"),
                ),
                finalRule = RuleHit("FINAL", "Proxy", hits = 96),
            ),
            dns = DnsText(
                servers = "cloudflare = https://1.1.1.1/dns-query, server-name=cloudflare-dns.com",
                rules = "DOMAIN-SUFFIX,cn,alidns",
                fakeIp = true,
            ),
        )

        /** 2026-11-15 09:20 UTC, and the lines a few seconds apart. */
        private const val LOG_TIME = 1_794_734_400_000

        val logsState = LogsState(
            logs = LogsView(
                modules = listOf("app", "mitm"),
                shown = listOf(
                    LogEntry(LOG_TIME + 9_000, "app", "error", "订阅更新失败：HTTP 503（https://panel.example.com）"),
                    LogEntry(LOG_TIME + 6_000, "mitm", "warn", "api.example.com 的证书不受信任，已直连"),
                    LogEntry(LOG_TIME + 3_000, "app", "info", "Connected through 东京 01"),
                    LogEntry(LOG_TIME, "app", "info", "Engine started (rule mode)"),
                ),
                text = "",
            ),
        )

        val trafficState = TrafficState(
            page = TrafficPage(
                TrafficStatsView(
                    start = 1_794_700_800,
                    upload = 52_428_800,
                    download = 1_181_116_416,
                    bars = List(24) { hour ->
                        TrafficBar(1_794_700_800L + hour * 3_600, listOf(0L, 0L, 0L, 0L, 0L, 0L, 0L, 12, 48, 96, 160, 40).getOrElse(hour) { 0L } * 4_194_304)
                    },
                    hosts = listOf(
                        TrafficShare("video.example.com", 734_003_200),
                        TrafficShare("api.example.org", 209_715_200),
                        TrafficShare("cdn.example.net", 104_857_600),
                        TrafficShare("*", 31_457_280),
                    ),
                    policies = listOf(TrafficShare("Proxy", 943_718_400), TrafficShare("DIRECT", 136_314_880)),
                ),
                recorded = true,
            ),
        )

        val proxiesState = ProxiesState(
            loaded = true,
            subscriptions = listOf(
                SubscriptionRow(
                    id = "s1",
                    selected = true,
                    name = "Panel",
                    updated = "2026-11-15 09:30",
                    nodes = 3,
                    used = 46_170_898_432,
                    total = 214_748_364_800,
                    expire = 1_798_675_200,
                    intervalHours = 24,
                    refreshable = true,
                ),
                SubscriptionRow(
                    id = "s2",
                    name = "Backup",
                    nodes = 2,
                    refreshable = true,
                    updated = "2026-11-01 08:00",
                    error = "HTTP 403",
                    expire = 1_762_000_000,
                    expired = true,
                ),
                SubscriptionRow(id = "pasted", name = "粘贴的节点", pasted = true, nodes = 1),
            ),
            page = ProxiesPage(
                view = ProxiesView(
                    total = 4,
                    shown = 4,
                    sections = listOf(
                        NodeSection(
                            "Panel",
                            source = "s1",
                            nodes = listOf(
                                NodeRow("tokyo-01", "东京 01", "VLESS", "Panel", selected = true, delay = Delay(86, "fast")),
                                NodeRow("osaka-02", "大阪 02", "Trojan", "Panel", delay = Delay(642, "slow")),
                                NodeRow("hk-03", "香港 03", "Shadowsocks", "Panel", delay = Delay(null, "failed")),
                            ),
                        ),
                        NodeSection(
                            "粘贴的节点",
                            source = "pasted",
                            pasted = true,
                            nodes = listOf(NodeRow("pasted-sg", "Singapore", "Hysteria2", "粘贴的节点")),
                        ),
                    ),
                ),
                editable = setOf("tokyo-01", "osaka-02", "hk-03"),
            ),
        )

        /** 2026-11-15 09:41 UTC, the samples' clock. */
        private const val NOW = 1_794_735_660_000L

        val requestRows = listOf(
            RequestRow(
                connectionId = 9, index = 0, method = "POST", url = "https://upload.example.com/v1/files",
                host = "upload.example.com", httpVersion = "h2", startedAtMs = NOW - 400, requestSize = 2_097_152,
                state = "in_progress", path = "/v1/files", tone = "pending",
            ),
            RequestRow(
                seq = 41, connectionId = 7, index = 2, method = "GET", url = "https://api.example.com/v1/profile?fields=name",
                host = "api.example.com", status = 200, httpVersion = "h2", startedAtMs = NOW - 2_400, endedAtMs = NOW - 2_262,
                responseSize = 612, responseContentType = "application/json", state = "done",
                path = "/v1/profile?fields=name", tone = "success",
            ),
            RequestRow(
                seq = 40, connectionId = 7, index = 1, method = "GET", url = "https://api.example.com/v1/orders/8812",
                host = "api.example.com", status = 404, httpVersion = "h2", startedAtMs = NOW - 3_100, endedAtMs = NOW - 3_020,
                responseSize = 96, state = "done", path = "/v1/orders/8812", tone = "danger",
            ),
            RequestRow(
                seq = 39, connectionId = 6, index = 0, method = "GET", url = "https://cdn.example.net/img/banner.webp",
                host = "cdn.example.net", status = 304, httpVersion = "HTTP/1.1", startedAtMs = NOW - 5_000, endedAtMs = NOW - 3_650,
                state = "done", path = "/img/banner.webp", tone = "warning",
            ),
            RequestRow(
                seq = 38, connectionId = 5, index = 0, method = "GET", url = "https://api.example.com/v1/feature-flags",
                host = "api.example.com", httpVersion = "HTTP/1.1", startedAtMs = NOW - 7_000, endedAtMs = NOW - 6_998,
                responseSize = 48, note = "answered_locally", state = "done", path = "/v1/feature-flags", tone = "neutral",
            ),
        )

        val requestsState = RequestsState(
            capture = CaptureStatus(enabled = true, maxTotalBytes = 268_435_456, usedBytes = 3_407_872, connections = 5),
            rows = requestRows,
            loaded = true,
        )

        private const val PROFILE_JSON = """{"id":42,"name":"Ada","plan":"pro","tags":["beta","ios"]}"""

        val openedRequest = OpenedRequest(
            row = requestRows[1],
            exchange = CaptureExchange(
                startedAtMs = NOW - 2_400,
                endedAtMs = NOW - 2_262,
                method = "GET",
                url = "https://api.example.com/v1/profile?fields=name",
                status = 200,
                request = CaptureMessage(
                    headers = listOf(
                        listOf(":authority", "api.example.com"),
                        listOf("accept", "application/json"),
                        listOf("authorization", "Bearer •••"),
                        listOf("user-agent", "Example/3.2 (Android 15)"),
                    ),
                ),
                response = CaptureMessage(
                    headers = listOf(
                        listOf("content-type", "application/json; charset=utf-8"),
                        listOf("content-encoding", "br"),
                        listOf("cache-control", "no-store"),
                    ),
                    body = CaptureBody(size = 412),
                ),
                state = "done",
            ),
            requestBody = BodyText("", 0),
            responseBody = BodyText(BodyText.text(PROFILE_JSON.toByteArray(), "application/json"), PROFILE_JSON.length.toLong()),
        )

        /** An HTTP/2 event stream that is still under way: its messages, the frames of its connection, its neighbours. */
        val streamRequest = OpenedRequest(
            row = requestRows[1].copy(
                method = "GET", url = "https://api.example.com/v1/events", path = "/v1/events", httpVersion = "HTTP/2",
                endedAtMs = null, state = "in_progress", messageCount = 3, responseContentType = "text/event-stream", status = 200,
            ),
            exchange = CaptureExchange(
                startedAtMs = NOW - 2_400,
                method = "GET",
                url = "https://api.example.com/v1/events",
                status = 200,
                request = CaptureMessage(headers = listOf(listOf("accept", "text/event-stream"))),
                response = CaptureMessage(headers = listOf(listOf("content-type", "text/event-stream"))),
                messages = StreamMessages(seen = 3),
            ),
            requestBody = BodyText("", 0),
            responseBody = BodyText("", 0),
            messages = MessageLog(
                messages = listOf(
                    StreamMessage(index = 0, atMs = NOW - 2_300, kind = "sse", label = "ready", size = 17, text = "{\"session\":\"a1\"}"),
                    StreamMessage(index = 1, atMs = NOW - 1_300, kind = "sse", label = "price", size = 24, text = "{\"sym\":\"EX\",\"px\":12.5}"),
                    StreamMessage(index = 2, atMs = NOW - 300, kind = "sse", size = 4, text = "ping"),
                ),
                seen = 3,
            ),
            frames = FrameLog(
                frames = listOf(
                    H2Frame(index = 0, atMs = NOW - 2_400, link = "app", dir = "up", type = "HEADERS", flags = listOf("END_HEADERS"), stream = 5, length = 41),
                    H2Frame(index = 1, atMs = NOW - 2_350, link = "origin", dir = "down", type = "WINDOW_UPDATE", stream = 5, length = 4, value = 65_535),
                    H2Frame(index = 2, atMs = NOW - 300, link = "origin", dir = "down", type = "RST_STREAM", stream = 3, length = 4, error = "CANCEL"),
                ),
                seen = 3,
            ),
            timeline = listOf(
                TimelineEntry(0, "GET", 200, "https://api.example.com/v1/config", NOW - 2_900, NOW - 2_850, -500, false),
                TimelineEntry(1, "GET", 200, "https://api.example.com/v1/events", NOW - 2_400, null, 0, true),
            ),
        )

        val replayDraft = ReplayDraft(
            method = "POST",
            url = "https://api.example.com/v1/profile",
            headers = "accept: application/json\ncontent-type: application/json\nuser-agent: Example/3.2 (Android 15)",
            body = "{\"name\": \"Mika\"}",
        )

        val sessionsPage = SessionsPage(
            loaded = true,
            protection = "keystore",
            name = "登录流程",
            sessions = listOf(
                CaptureSession(
                    session = "1794730000000-a1b2c3d4",
                    name = "登录流程",
                    savedAtMs = LOG_TIME - 3_600_000,
                    expiresAtMs = LOG_TIME + 6 * 86_400_000L,
                    size = 1_843_200,
                    connections = 12,
                    requests = 86,
                ),
                CaptureSession(
                    session = "1794640000000-e5f6a7b8",
                    savedAtMs = LOG_TIME - 90_000_000,
                    expiresAtMs = LOG_TIME + 5 * 86_400_000L,
                    size = 204_800,
                    connections = 3,
                    requests = 1,
                ),
                CaptureSession(session = "1794000000000-c9d0e1f2", name = "重装前", savedAtMs = LOG_TIME - 600_000_000, unreadable = true),
            ),
        )

        val connectionView = ConnectionView(
            id = 7,
            name = "api.example.com",
            loaded = true,
            capture = CaptureConnection(
                id = 7,
                network = "tcp",
                host = "api.example.com",
                destination = "203.0.113.20:443",
                startedAtMs = LOG_TIME,
                decrypted = true,
                upload = CaptureDirection(seen = 1_812, captured = 1_812),
                download = CaptureDirection(seen = 2_400_000, captured = 65_536, truncated = true),
                chunks = listOf(
                    CaptureChunk("up", LOG_TIME + 12, MappingText.base64("GET /v1/profile HTTP/1.1\r\nHost: api.example.com\r\n\r\n")),
                    CaptureChunk("down", LOG_TIME + 150, MappingText.base64("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{}")),
                ),
                http = listOf(
                    CaptureExchange(
                        startedAtMs = LOG_TIME + 12,
                        endedAtMs = LOG_TIME + 150,
                        method = "GET",
                        url = "https://api.example.com/v1/profile?fields=name",
                        status = 200,
                        response = CaptureMessage(
                            headers = listOf(listOf("content-type", "application/json")),
                            body = CaptureBody(size = 412),
                        ),
                    ),
                    CaptureExchange(startedAtMs = LOG_TIME + 900, method = "POST", url = "https://api.example.com/v1/events"),
                ),
            ),
        )

        val tlsConnectionView = ConnectionView(
            id = 9,
            name = "img.example.net",
            loaded = true,
            decrypt = DecryptHost(decryptable = true, host = "img.example.net"),
            capture = CaptureConnection(
                id = 9,
                network = "tcp",
                host = "img.example.net",
                destination = "198.51.100.7:443",
                upload = CaptureDirection(seen = 517, captured = 517),
                download = CaptureDirection(seen = 4_096, captured = 4_096),
                chunks = listOf(
                    CaptureChunk("up", LOG_TIME, MappingText.base64(byteArrayOf(0x16, 0x03, 0x01, 0x02, 0x00, 0x01, 0x00, 0x01, 0xfc.toByte()))),
                    CaptureChunk("down", LOG_TIME + 80, MappingText.base64(byteArrayOf(0x16, 0x03, 0x03, 0x00, 0x7a, 0x02))),
                ),
            ),
        )

        val replayAnswered = replayDraft.copy(
            answer = ReplayResponse(
                status = 200,
                headers = listOf(listOf("content-type", "application/json"), listOf("cache-control", "no-store")),
                elapsedMs = 184,
            ),
            answerBody = BodyText(BodyText.text(PROFILE_JSON.toByteArray(), "application/json"), PROFILE_JSON.length.toLong()),
        )
    }
}

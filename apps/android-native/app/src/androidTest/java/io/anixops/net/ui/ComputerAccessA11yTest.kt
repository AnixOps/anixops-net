package io.anixops.net.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.accessibility.enableAccessibilityChecks
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.tryPerformAccessibilityChecks
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import com.google.android.apps.common.testing.accessibility.framework.integrations.espresso.AccessibilityViewCheckException
import io.anixops.net.R
import io.anixops.net.core.AgentAccess
import io.anixops.net.core.AgentAccessEntry
import io.anixops.net.core.PairedComputer
import io.anixops.net.core.PhoneMcpStatus
import io.anixops.net.platform.ComputerAction
import io.anixops.net.platform.ComputerRequest
import io.anixops.net.ui.theme.AnixTheme
import org.junit.Assert.assertThrows
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The accessibility audit of 外部工具访问 and its confirm dialog (accessibility#testing): the Accessibility Test
 * Framework (labels, touch targets, contrast from a screenshot and the rest of its latest checks) over what is on the
 * screen. Any result of its ERROR level fails; nothing is suppressed. The checks read Compose's nodes only from
 * API 34, the emulator of CI's `android-native-smoke` job; Robolectric cannot run them.
 */
@RunWith(AndroidJUnit4::class)
@SdkSuppress(minSdkVersion = 34)
class ComputerAccessA11yTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val computer = PairedComputer("0123456789abcdef0123456789abcdef", "laptop")

    @Before
    fun setUp() = compose.enableAccessibilityChecks()

    /** The app's theme and background, so that contrast is measured on the colours the app shows. */
    private fun show(content: @Composable () -> Unit) {
        compose.setContent {
            AnixTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { content() }
            }
        }
    }

    private fun showPage(state: ComputerAccessState) = show { ComputerAccessScreen(state, ComputerAccessActions(), {}) }

    /** Audits every window as it is now; actions audit too, but a page that is only read has none. */
    private fun audit() {
        compose.waitForIdle()
        compose.onRoot().tryPerformAccessibilityChecks()
    }

    private fun auditAt(node: SemanticsNodeInteraction) {
        node.performScrollTo()
        audit()
    }

    private fun text(id: Int, vararg values: Any) = compose.activity.getString(id, *values)

    /** Fails if the checks stop seeing Compose's nodes, when every other test here would pass having checked nothing. */
    @Test
    fun theAuditFindsAControlWithoutALabel() {
        show { Box(Modifier.size(64.dp).clickable {}) }
        assertThrows(AccessibilityViewCheckException::class.java) { audit() }
    }

    @Test
    fun thePageWithEverythingOff() {
        showPage(ComputerAccessState(PhoneMcpStatus(), emptyList()))
        audit()
        auditAt(compose.onNodeWithTag("settings.mcp.content"))
        auditAt(compose.onNodeWithTag("settings.mcp.pair"))
        auditAt(compose.onNodeWithText(text(R.string.computer_log_note)))
    }

    @Test
    fun thePageWithAPairedComputerAndALog() {
        val status = PhoneMcpStatus(
            enabled = true,
            listening = true,
            port = 47000,
            computers = listOf(computer),
            access = AgentAccess(read = true, act = true),
        )
        val log = listOf(
            AgentAccessEntry(1_700_000_000_000, "status", "allowed", computer.name, computer.id),
            AgentAccessEntry(1_700_000_060_000, "disconnect", "denied", computer.name, computer.id),
        )
        showPage(ComputerAccessState(status, log))
        audit()
        auditAt(compose.onNodeWithTag("settings.mcp.content"))
        auditAt(compose.onNodeWithContentDescription(text(R.string.computer_remove, computer.name)))
        auditAt(compose.onNodeWithTag("settings.mcp.log"))
        auditAt(compose.onNodeWithText(text(R.string.computer_log_note)))
    }

    @Test
    fun theQuestionBeforeAComputerIsPaired() {
        showPage(ComputerAccessState(PhoneMcpStatus(enabled = true, pending = computer), emptyList()))
        compose.onNodeWithText(text(R.string.computer_pair_confirm)).assertIsEnabled()
        audit()
    }

    @Test
    fun theConfirmDialog() {
        val request = ComputerRequest(1, computer.id, computer.name, ComputerAction("disconnect"))
        compose.mainClock.autoAdvance = false
        show { ComputerConfirmDialog(request) { _, _ -> } }
        compose.mainClock.advanceTimeByFrame()
        compose.onNodeWithTag(CONFIRM_ALLOW_TAG).assertIsNotEnabled()
        audit()
        compose.mainClock.advanceTimeBy(CONFIRM_ARM_MILLIS + 100)
        compose.mainClock.autoAdvance = true
        compose.onNodeWithTag(CONFIRM_ALLOW_TAG).assertIsEnabled()
        audit()
        compose.onNodeWithTag(CONFIRM_GRANT_TAG).performClick()
        audit()
    }
}

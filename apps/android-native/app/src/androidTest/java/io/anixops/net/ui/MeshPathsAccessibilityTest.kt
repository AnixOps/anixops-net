package io.anixops.net.ui

import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.accessibility.enableAccessibilityChecks
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.tryPerformAccessibilityChecks
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.anixops.net.R
import io.anixops.net.core.MeshCustomPath
import io.anixops.net.core.MeshEntry
import io.anixops.net.core.MeshLink
import io.anixops.net.core.MeshMembers
import io.anixops.net.core.MeshNetwork
import io.anixops.net.core.MeshPage
import io.anixops.net.core.MeshPaths
import io.anixops.net.core.MeshStatusHead
import io.anixops.net.core.MeshSubnets
import io.anixops.net.ui.theme.AnixTheme
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Verify what an accessibility service can read, not just Compose's internal semantics tree. */
@RunWith(AndroidJUnit4::class)
class MeshPathsAccessibilityTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun phonePathValuesAreReadableWithoutEditActions() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val automation = instrumentation.uiAutomation
        val context = instrumentation.targetContext
        showReadOnlyPaths()

        fun assertPlatformLabel(label: String, actionable: Boolean) {
            // Navigation only. All visibility/action assertions below read the platform window.
            compose.onNodeWithText(label, useUnmergedTree = true).performScrollTo()
            compose.waitForIdle()
            var matches: List<Boolean> = emptyList()
            compose.waitUntil(timeoutMillis = 10_000L) {
                matches = buildList {
                    fun visit(node: AccessibilityNodeInfo, ancestorAction: Boolean) {
                        val allowsAction = ancestorAction || node.isClickable || node.isLongClickable || node.isEditable ||
                            node.actionList.any { it.id in editActions }
                        val exposesLabel = node.text?.contains(label) == true ||
                            node.contentDescription?.contains(label) == true
                        if (node.isVisibleToUser && exposesLabel) {
                            add(allowsAction)
                        }
                        for (index in 0 until node.childCount) {
                            node.getChild(index)?.let { visit(it, allowsAction) }
                        }
                    }
                    automation.rootInActiveWindow?.let { visit(it, false) }
                }
                matches.isNotEmpty()
            }
            assertTrue(
                "Platform actions for '$label': $matches; expected actionable=$actionable",
                matches.all { it == actionable },
            )
        }

        assertPlatformLabel(context.getString(R.string.mesh_policy_hops), false)
        assertPlatformLabel("lab-west – lab-east", false)
        assertPlatformLabel(context.getString(R.string.mesh_connection_direct), false)
        assertPlatformLabel("sample-peer", false)
        assertPlatformLabel(context.getString(R.string.mesh_fallen_back), false)
        // Positive control: the neighboring network action must still be exposed as actionable.
        assertPlatformLabel(context.getString(R.string.mesh_add_network), true)
    }

    // Separate named cases: a finding in one viewport must not prevent the other viewports from being audited.
    @Test
    fun androidAccessibilityFrameworkAuditsPolicyViewport() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        auditVisibleViewport(context.getString(R.string.mesh_policy_hops))
    }

    @Test
    fun androidAccessibilityFrameworkAuditsLinkViewport() {
        auditVisibleViewport("lab-west – lab-east")
    }

    @Test
    fun androidAccessibilityFrameworkAuditsCustomPathViewport() {
        auditVisibleViewport("sample-peer")
    }

    @OptIn(ExperimentalTestApi::class)
    private fun auditVisibleViewport(label: String) {
        if (Build.VERSION.SDK_INT < 34) {
            error("The native Compose accessibility audit requires an API 34+ instrumentation device")
        }
        showReadOnlyPaths()
        val target = compose.onNodeWithText(label, useUnmergedTree = true)
        target.performScrollTo()
        compose.waitForIdle()
        target.assertIsDisplayed()
        // Enable the default root-view validator after positioning; don't filter or ignore any findings.
        compose.enableAccessibilityChecks()
        compose.onRoot().tryPerformAccessibilityChecks()
    }

    private fun showReadOnlyPaths() {
        val page = MeshPage(
            status = JsonObject(emptyMap()),
            head = MeshStatusHead(network = MeshNetwork(id = "lab", name = "lab", state = "joined")),
            entry = MeshEntry(available = true, network = "lab", state = "joined"),
            members = MeshMembers(),
            subnets = MeshSubnets(),
            paths = MeshPaths(
                policy = "hops",
                links = listOf(MeshLink(from = "a", fromName = "lab-west", to = "b", toName = "lab-east")),
                custom = listOf(MeshCustomPath("p1", "member", "sample-peer", "sample-peer", state = "fallback")),
            ),
            notices = emptyList(),
        )
        compose.setContent {
            AnixTheme {
                MeshScreen(state = MeshState(page = page), actions = MeshActions(), onBack = {}, initialTab = MeshTab.Paths)
            }
        }
    }

    private companion object {
        val editActions = setOf(
            AccessibilityNodeInfo.ACTION_CLICK,
            AccessibilityNodeInfo.ACTION_LONG_CLICK,
            AccessibilityNodeInfo.ACTION_SET_TEXT,
        )
    }
}

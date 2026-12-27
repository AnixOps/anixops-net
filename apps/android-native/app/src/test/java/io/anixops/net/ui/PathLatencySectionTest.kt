package io.anixops.net.ui

import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import io.anixops.net.R
import io.anixops.net.ui.UiFixtures.connectedState
import io.anixops.net.ui.theme.AnixTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The path starts at this device: a row with its name and no delay. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en")
class PathLatencySectionTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun thePathStartsAtThisDevice() {
        compose.setContent {
            AnixTheme { PathLatencySection(connectedState.pathLatency) {} }
        }
        compose.onNodeWithTag("$PATH_LATENCY_TAG.hop.device")
            .assertTextEquals(RuntimeEnvironment.getApplication().getString(R.string.path_hop_device))
    }
}

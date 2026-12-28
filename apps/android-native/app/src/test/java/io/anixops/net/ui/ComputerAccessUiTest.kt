package io.anixops.net.ui

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import io.anixops.net.core.PhoneMcpStatus
import io.anixops.net.platform.ComputerAction
import io.anixops.net.platform.ComputerRequest
import io.anixops.net.ui.theme.AnixTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "zh-rCN")
class ComputerAccessUiTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun everythingStartsOff() {
        compose.setContent {
            AnixTheme { ComputerAccessScreen(ComputerAccessState(PhoneMcpStatus(), emptyList()), ComputerAccessActions(), {}) }
        }
        compose.onNodeWithTag("settings.mcp.enabled").assertIsOff()
        compose.onNodeWithTag("settings.mcp.read").assertIsOff()
        // Actions only together with reading.
        compose.onNodeWithTag("settings.mcp.act").assertIsOff().assertIsNotEnabled()
    }

    @Test
    fun theDialogNamesTheComputerAndTheActionAndAllowsOnlyOnceArmed() {
        val answers = mutableListOf<Pair<Boolean, Boolean>>()
        compose.mainClock.autoAdvance = false
        compose.setContent {
            AnixTheme {
                ComputerConfirmDialog(ComputerRequest(1, "abc", "laptop", ComputerAction("disconnect"))) { allow, forKind ->
                    answers += allow to forKind
                }
            }
        }
        compose.mainClock.advanceTimeByFrame()
        compose.onNodeWithText("允许电脑“laptop”执行此操作？").assertExists()
        compose.onNodeWithText("断开连接").assertExists()
        compose.onNodeWithTag(CONFIRM_ALLOW_TAG).assertIsNotEnabled()
        compose.mainClock.advanceTimeBy(CONFIRM_ARM_MILLIS + 100)
        compose.onNodeWithTag(CONFIRM_ALLOW_TAG).assertIsEnabled().performClick()
        compose.mainClock.advanceTimeByFrame()
        assertEquals(listOf(true to false), answers)
    }
}

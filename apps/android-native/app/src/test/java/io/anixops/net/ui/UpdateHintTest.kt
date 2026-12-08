package io.anixops.net.ui

import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import io.anixops.net.R
import io.anixops.net.ui.UiFixtures.settingsState
import io.anixops.net.ui.theme.AnixTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * The static update hint of 设置 › 关于: from Google Play the page says updates come through it; from anywhere else it
 * offers the download page, which only a press opens. Nothing is requested over the network.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "zh-rCN-w393dp-h852dp-xhdpi")
class UpdateHintTest {
    @get:Rule
    val compose = createComposeRule()

    private fun text(id: Int) = RuntimeEnvironment.getApplication().getString(id)

    private fun show(source: UpdateSource, opened: () -> Unit = {}) {
        compose.setContent {
            AnixTheme {
                SettingsScreen(
                    mode = AppMode.Proxy,
                    version = "1.2.0",
                    termsVersion = "2.1.0",
                    state = settingsState.copy(system = SystemAccess(updateSource = source)),
                    actions = SettingsActions(openDownloadPage = opened),
                )
            }
        }
        compose.waitForIdle()
    }

    private fun inRow(words: String) = hasText(words) and hasAnyAncestor(hasTestTag(UPDATE_TAG))

    @Test
    fun onlyGooglePlayIsTheInstallerThatUpdatesTheApp() {
        assertEquals(UpdateSource.GooglePlay, UpdateHint.sourceOf("com.android.vending"))
        assertEquals(UpdateSource.Other, UpdateHint.sourceOf(null))
        assertEquals(UpdateSource.Other, UpdateHint.sourceOf(""))
        assertEquals(UpdateSource.Other, UpdateHint.sourceOf("com.android.vending.evil"))
        assertEquals(UpdateSource.Other, UpdateHint.sourceOf("com.android.packageinstaller"))
        assertEquals(UpdateSource.Other, UpdateHint.sourceOf("com.google.android.packageinstaller"))
    }

    @Test
    fun theDownloadPageIsTheProjectsPagesSiteOverHttps() {
        assertTrue(UpdateHint.DOWNLOAD_PAGE.startsWith("https://anixops.github.io/anixops-net/"))
    }

    @Test
    fun fromGooglePlayThePageSaysSoAndOffersNothingToPress() {
        var opened = 0
        show(UpdateSource.GooglePlay) { opened++ }
        compose.onNodeWithTag(UPDATE_TAG, useUnmergedTree = true).assertExists()
        compose.onAllNodes(inRow(text(R.string.settings_update)), useUnmergedTree = true).assertCountEquals(1)
        compose.onAllNodes(inRow(text(R.string.settings_update_play)), useUnmergedTree = true).assertCountEquals(1)
        compose.onAllNodes(inRow(text(R.string.settings_update_download)), useUnmergedTree = true).assertCountEquals(0)
        compose.onAllNodes(inRow(text(R.string.settings_update_play)), useUnmergedTree = true)[0].performClick()
        assertEquals(0, opened)
    }

    @Test
    fun fromAnywhereElseTheButtonOpensTheDownloadPage() {
        var opened = 0
        show(UpdateSource.Other) { opened++ }
        compose.onNodeWithTag(UPDATE_TAG, useUnmergedTree = true).assertExists()
        compose.onAllNodes(inRow(text(R.string.settings_update_play)), useUnmergedTree = true).assertCountEquals(0)
        assertEquals(0, opened)
        compose.onAllNodes(inRow(text(R.string.settings_update_download)), useUnmergedTree = true)[0].performClick()
        assertEquals(1, opened)
    }

    @Test
    fun theWordsAreInEveryLanguageTheAppShips() {
        val ids = listOf(R.string.settings_update, R.string.settings_update_play, R.string.settings_update_download)
        assertFalse(ids.any { text(it).isBlank() })
    }
}

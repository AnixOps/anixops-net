package io.anixops.net

import android.util.Log
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * CI's emulator smoke test (x86_64): the app starts, asks for the user agreement and the way it is used, loads
 * libanixops_net.so, opens the Rust client and shows what it answers on the overview, proxies, rules and settings
 * pages and the settings' 通知 sub-page. A fresh install has no subscription, so each page shows its empty state,
 * which only appears once the client has answered.
 */
@RunWith(AndroidJUnit4::class)
class SmokeTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private fun text(id: Int) = compose.activity.getString(id)

    private fun waitFor(id: Int) = waitForText(text(id))

    private fun waitForText(value: String) {
        Log.i(TAG, "Waiting for $value")
        compose.waitUntil(TIMEOUT_MILLIS) {
            compose.onAllNodes(hasText(value)).fetchSemanticsNodes().isNotEmpty()
        }
    }

    @Test
    fun theClientAnswersEveryPage() {
        Log.i(TAG, "Smoke test body started")
        try {
            checkPages()
        } catch (failure: Throwable) {
            // ActivityScenario closes the activity after the test body. Keep this failure even if closing also throws.
            Log.e(TAG, "Smoke test body failed before activity teardown", failure)
            throw failure
        }
        Log.i(TAG, "All smoke assertions passed before activity teardown")
    }

    private fun checkPages() {
        // A fresh install starts with the user agreement.
        waitFor(R.string.terms_accept)
        compose.onNodeWithText(text(R.string.terms_accept)).performClick()

        // Then how the app is going to be used; a fresh install has no subscription, so it asks.
        waitFor(R.string.mode_choice_title)
        compose.onNodeWithText(text(R.string.mode_proxy)).performClick()

        // The overview read through the bridge: with no node the hero card offers an import instead of the switch.
        waitFor(R.string.home_import_first)
        waitFor(R.string.status_not_connected)
        waitFor(R.string.subscription_import)

        compose.onNodeWithText(text(R.string.nav_proxies)).performClick()
        waitFor(R.string.proxies_empty)

        // 我的规则 shows once `my_rules` has answered; a fresh install has none.
        compose.onNodeWithText(text(R.string.nav_rules)).performClick()
        waitForText(compose.activity.resources.getQuantityString(R.plurals.rules_count, 0, 0))

        // Extensions: the plugin library and the decrypted domains answer (both empty on a new install).
        compose.onNodeWithText(text(R.string.nav_extensions)).performClick()
        waitFor(R.string.plugins_empty)

        compose.onNodeWithText(text(R.string.nav_settings)).performClick()
        waitFor(R.string.settings_version)
        compose.onNodeWithText(BuildConfig.VERSION_NAME).assertExists()

        // The 通知 row appears once `notification_settings` has answered; its switches live on the sub-page.
        waitFor(R.string.notifications)
        // The appearance and auto-fastest rows push it below the fold; a click on an off-screen node does nothing.
        compose.onNodeWithText(text(R.string.notifications)).performScrollTo().performClick()
        waitFor(R.string.notifications_scripts)
    }

    private companion object {
        const val TAG = "AnixOpsSmoke"
        const val TIMEOUT_MILLIS = 30_000L
    }
}

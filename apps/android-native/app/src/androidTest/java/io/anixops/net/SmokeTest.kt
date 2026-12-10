package io.anixops.net

import android.util.Log
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.anixops.net.core.NativeCore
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

    /**
     * Waits for [value]. When it never shows up this fails with facts instead of a bare timeout: what was on screen,
     * whether the extensions list exists, and how each core command answers right now. This is failure evidence for
     * CI job 148897284738 (the extensions page never showed its empty text), not a retry and not a longer wait.
     */
    private fun waitForText(value: String) {
        Log.i(TAG, "Waiting for $value")
        val started = System.currentTimeMillis()
        try {
            compose.waitUntil(TIMEOUT_MILLIS) {
                compose.onAllNodes(hasText(value)).fetchSemanticsNodes().isNotEmpty()
            }
        } catch (timeout: Throwable) {
            val elapsed = System.currentTimeMillis() - started
            val message = "Timed out waiting for text \"$value\" after $elapsed ms; " +
                "on screen: [${runCatching { visibleTexts(60) }.getOrElse { "unavailable: $it" }}]; " +
                "extensions.plugins exists: ${runCatching { hasPluginsNode() }.getOrElse { "unavailable: $it" }}; " +
                "client: ${runCatching { clientFacts() }.getOrElse { "unavailable: $it" }}"
            Log.e(TAG, message)
            throw IllegalStateException(message, timeout)
        }
    }

    private fun hasPluginsNode(): Boolean =
        compose.onAllNodes(hasTestTag("extensions.plugins"), useUnmergedTree = true)
            .fetchSemanticsNodes().isNotEmpty()

    private fun visibleTexts(limit: Int = 30): String =
        compose.onAllNodes(
            SemanticsMatcher("has a text") { it.config.contains(SemanticsProperties.Text) },
            useUnmergedTree = true,
        ).fetchSemanticsNodes()
            .flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }
            .distinct().let { if (limit > 0) it.take(limit) else it.takeLast(-limit) }.joinToString(" | ")

    /**
     * Asks the client the commands the extensions page waits for, one after another on a daemon thread, and reports
     * how long each took and what it answered. The whole probe is bounded, so a blocked command is named, not awaited.
     */
    private fun clientFacts(): String {
        val commands = listOf(
            "list_mitm_plugins", "list_decrypt_domains", "list_debug_mappings",
            "traffic_redirects", "mitm_hosts", "runtime_snapshot",
        )
        val answers = java.util.concurrent.ConcurrentHashMap<String, String>()
        val begun = java.util.concurrent.ConcurrentHashMap<String, Long>()
        val probe = Thread {
            for (command in commands) {
                val t0 = System.currentTimeMillis()
                begun[command] = t0
                val answer = runCatching { NativeCore.invoke(command, "{}") }.getOrElse { "threw $it" }
                answers[command] = "${System.currentTimeMillis() - t0} ms: " +
                    answer.replace('\n', ' ').replace('\r', ' ').take(120)
            }
        }
        probe.isDaemon = true
        val probeStart = System.currentTimeMillis()
        probe.start()
        probe.join(10_000)
        val now = System.currentTimeMillis()
        return commands.joinToString("; ") { command ->
            val answer = answers[command]
            val begunAt = begun[command]
            when {
                answer != null -> "$command $answer"
                begunAt != null -> "$command no answer after ${now - begunAt} ms (still running)"
                else -> "$command not started after ${now - probeStart} ms (earlier command still running)"
            }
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

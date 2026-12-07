package io.anixops.net

import android.util.Base64
import android.util.Log
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The feature-parity gate on Android (docs/release-gate-parity.md). Walks every runtime entry of the "android"
 * platform in docs/parity/features.json: the control with that test tag (or, for a locator written `desc:<text>`,
 * that content description) is on the page, it is enabled and can be operated, and for a switch or the connection
 * button the client really answered (the state comes back from the app, not from the test).
 *
 * The plan comes from `parity_gate.py plan --platform android` (the file parity-plan.json in the assets of this test
 * APK, written by CI before the build). The result is a JSON report of the same shape as the desktops' that
 * `parity_gate.py evaluate` judges. It is printed to logcat (tag AnixOpsParity, base64 in numbered chunks:
 * `PARITY-REPORT <i>/<n> <data>`), which CI extracts; this test never fails on a missing entry, because a missing
 * entry is what the report is for. It fails only when the harness cannot run (a harness_error is in the report too).
 */
@RunWith(AndroidJUnit4::class)
class ParityGateTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val results = JSONArray()
    private var mode = "proxy"

    private fun text(id: Int) = compose.activity.getString(id)

    private fun string(name: String): String {
        val id = compose.activity.resources.getIdentifier(name, "string", compose.activity.packageName)
        require(id != 0) { "no string resource named $name" }
        return text(id)
    }

    private fun waitForText(value: String) {
        compose.waitUntil(TIMEOUT_MILLIS) { compose.onAllNodes(hasText(value)).fetchSemanticsNodes().isNotEmpty() }
    }

    private fun matcher(locator: String): SemanticsMatcher =
        if (locator.startsWith("desc:")) hasContentDescription(locator.removePrefix("desc:")) else hasTestTag(locator)

    private fun nodes(locator: String): List<SemanticsNode> = compose.onAllNodes(matcher(locator)).fetchSemanticsNodes()

    private fun label(node: SemanticsNode): String {
        val config = node.config
        val parts = config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } +
            config.getOrNull(SemanticsProperties.ContentDescription).orEmpty() +
            listOfNotNull(config.getOrNull(SemanticsProperties.EditableText)?.text)
        return parts.joinToString(" ").trim()
    }

    @Test
    fun walkTheManifest() {
        var harness: String? = null
        try {
            val plan = JSONObject(
                InstrumentationRegistry.getInstrumentation().context.assets.open("parity-plan.json")
                    .bufferedReader().use { it.readText() },
            ).getJSONArray("entries")
            onboard()
            walk(plan)
        } catch (failure: Throwable) {
            Log.e(TAG, "the parity runner stopped", failure)
            harness = "${failure::class.java.simpleName}: ${failure.message}"
        }
        report(harness)
        check(harness == null) { "the parity runner could not run: $harness" }
    }

    private fun onboard() {
        // A fresh install: the user agreement, then the way the app is used (proxy first; debug is switched to later).
        waitForText(text(R.string.terms_accept))
        compose.onNode(hasText(text(R.string.terms_accept))).performClick()
        waitForText(text(R.string.mode_choice_title))
        compose.onNode(hasText(text(R.string.mode_proxy))).performClick()
        waitForText(text(R.string.status_not_connected))
    }

    private fun switchMode(wanted: String) {
        if (mode == wanted) return
        compose.onAllNodes(hasText(text(R.string.nav_settings))).onFirstClick()
        waitForText(text(R.string.settings_usage))
        compose.onNode(hasText(text(if (wanted == "debug") R.string.mode_debug else R.string.mode_proxy))).performClick()
        compose.waitForIdle()
        mode = wanted
    }

    private fun androidx.compose.ui.test.SemanticsNodeInteractionCollection.onFirstClick() {
        this[0].performClick()
        compose.waitForIdle()
    }

    private fun walk(plan: JSONArray) {
        // Entries are grouped by where they are: mode, page and the steps that open them.
        val groups = LinkedHashMap<String, MutableList<JSONObject>>()
        for (index in 0 until plan.length()) {
            val entry = plan.getJSONObject(index)
            val key = listOf(entry.optString("mode", "proxy"), entry.optString("route"), entry.optJSONArray("open")?.toString().orEmpty())
                .joinToString("|")
            groups.getOrPut(key) { mutableListOf() }.add(entry)
        }
        for ((_, entries) in groups) {
            val first = entries[0]
            var stopped: String? = null
            try {
                switchMode(first.optString("mode", "proxy"))
                val route = first.optString("route")
                if (route.isNotEmpty()) {
                    compose.onAllNodes(hasText(string(route))).onFirstClick()
                }
                val open = first.optJSONArray("open")
                for (step in 0 until (open?.length() ?: 0)) {
                    val target = open!!.getString(step)
                    compose.waitUntil(TIMEOUT_MILLIS) { nodes(target).isNotEmpty() }
                    compose.onAllNodes(matcher(target))[0].performClick()
                    compose.waitForIdle()
                }
            } catch (failure: Throwable) {
                stopped = "the page could not be reached: ${failure.message}"
            }
            for (entry in entries) {
                val problems = if (stopped != null) listOf(stopped) else probe(entry)
                results.put(
                    JSONObject()
                        .put("feature", entry.getString("feature"))
                        .put("locator", entry.getString("locator"))
                        .put("result", if (problems.isEmpty()) "pass" else "fail")
                        .put("problems", JSONArray(problems)),
                )
            }
        }
    }

    private fun probe(entry: JSONObject): List<String> {
        val locator = entry.getString("locator")
        val kind = entry.getString("kind")
        val problems = mutableListOf<String>()
        if (kind == "protocol") return protocolProblems(entry.optString("scheme_marker", locator))
        try {
            compose.waitUntil(SETTLE_MILLIS) { nodes(locator).isNotEmpty() }
        } catch (_: Throwable) {
            // reported below
        }
        val found = nodes(locator)
        if (found.isEmpty()) {
            val needs = entry.optJSONArray("needs")?.toString()
            return listOf(
                "no control with the test tag or content description '$locator' on the '${entry.optString("route")}' page" +
                    (if (needs != null) " (needs $needs, which the runner does not prepare yet)" else ""),
            )
        }
        try {
            compose.onAllNodes(matcher(locator))[0].performScrollTo()
        } catch (_: Throwable) {
            // not in a scrolling container, or already in view
        }
        val node = nodes(locator).firstOrNull() ?: return listOf("the control went away while it was checked")
        val config = node.config
        val operable = kind in setOf("button", "switch", "field", "choice", "link")
        val enabled = !config.contains(SemanticsProperties.Disabled)
        if (!enabled && entry.optString("enabled") != "conditional") problems += "it is disabled"
        if (operable && enabled) {
            val canAct = config.contains(SemanticsActions.OnClick) || config.contains(SemanticsActions.SetText) ||
                config.contains(SemanticsProperties.Selected) || config.contains(SemanticsProperties.ToggleableState)
            if (!canAct) problems += "it offers no action to the accessibility services"
        }
        if (kind != "list" && kind != "view" && label(node).isEmpty() && kind != "field") problems += "it has no name"
        if (node.size.width <= 0 || node.size.height <= 0) problems += "it is not on the screen"
        if (kind == "switch" && !config.contains(SemanticsProperties.ToggleableState)) problems += "a switch must expose its state"
        if (problems.isEmpty() && enabled) {
            val ack = entry.optJSONObject("ack")
            when (ack?.optString("type")) {
                "toggle" -> ackToggle(locator)?.let { problems += it }
                "watch" -> ackWatch(locator, ack)?.let { problems += it }
            }
        }
        return problems
    }

    /** An `anixops://` link opens this app: the package manager resolves the scheme to one of its activities. */
    private fun protocolProblems(scheme: String): List<String> {
        val activity = compose.activity
        val link = android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse("$scheme://toggle"))
            .addCategory(android.content.Intent.CATEGORY_BROWSABLE)
        val handlers = activity.packageManager.queryIntentActivities(link, 0)
        return if (handlers.any { it.activityInfo.packageName == activity.packageName }) {
            emptyList()
        } else {
            listOf("the scheme '$scheme' is not handled by this app")
        }
    }

    private fun state(locator: String): ToggleableState? =
        nodes(locator).firstOrNull()?.config?.getOrNull(SemanticsProperties.ToggleableState)

    /** The switch flips to what the app reports, and flips back. (Persistence over a restart is not checked here.) */
    private fun ackToggle(locator: String): String? {
        val before = state(locator) ?: return "a switch must expose its state"
        compose.onAllNodes(matcher(locator))[0].performClick()
        compose.waitForIdle()
        return try {
            compose.waitUntil(TIMEOUT_MILLIS) { state(locator) != before }
            compose.onAllNodes(matcher(locator))[0].performClick()
            compose.waitForIdle()
            null
        } catch (_: Throwable) {
            "the app did not answer the toggle: the state stayed ${before}"
        }
    }

    /** After pressing it, the target element's text says what the client answered. */
    private fun ackWatch(locator: String, ack: JSONObject): String? {
        val target = ack.getString("target")
        val expected = ack.getString("expect_after")
        compose.onAllNodes(matcher(locator))[0].performClick()
        return try {
            compose.waitUntil(CORE_MILLIS) { nodes(target).any { label(it).contains(expected, ignoreCase = true) } }
            // Leave it as it was found: press again (a connection button becomes the disconnect button).
            nodes(locator).firstOrNull()?.let { compose.onAllNodes(matcher(locator))[0].performClick() }
            null
        } catch (_: Throwable) {
            "the client did not answer the command: '$target' never said '$expected'"
        }
    }

    private fun report(harness: String?) {
        val json = JSONObject()
            .put("platform", "android")
            .put("results", results)
            .put("placeholder_hits", JSONArray())
            .put("harness_error", harness ?: JSONObject.NULL)
            .toString()
        val data = Base64.encodeToString(json.toByteArray(Charsets.UTF_8), Base64.NO_WRAP)
        val chunks = data.chunked(CHUNK)
        chunks.forEachIndexed { index, chunk -> Log.i(TAG, "PARITY-REPORT ${index + 1}/${chunks.size} $chunk") }
        Log.i(TAG, "parity: ${results.length()} entries walked")
    }

    private companion object {
        const val TAG = "AnixOpsParity"
        const val TIMEOUT_MILLIS = 30_000L
        const val SETTLE_MILLIS = 1_500L
        const val CORE_MILLIS = 60_000L
        const val CHUNK = 2_800
    }
}

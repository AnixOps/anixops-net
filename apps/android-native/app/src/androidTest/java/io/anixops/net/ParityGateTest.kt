package io.anixops.net

import android.util.Base64
import android.util.Log
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import kotlinx.coroutines.runBlocking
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
 *
 * The manifest's `needs` are prepared here the way the desktop runners prepare them (parity-gate-linux.py,
 * ParityGateTests.cs): through the app's own client, with fixtures served from this device (the same nodes and policy
 * groups as the desktops', on 127.0.0.1; nothing leaves the device). A need this runner cannot prepare is a failure of
 * the group's entries with the reason, never a skip.
 */
@RunWith(AndroidJUnit4::class)
class ParityGateTest {
    // The rule owns no activity: every group of entries gets a fresh one (see [launch]). A rule that launched the
    // activity itself held one scenario for the whole walk, and any later end of that activity (the system's, the
    // connection's) made every following entry fail with "Cannot run onActivity since Activity has been destroyed".
    @get:Rule
    val compose = createEmptyComposeRule()

    private val results = JSONArray()
    private var mode = "proxy"
    private var scenario: ActivityScenario<MainActivity>? = null

    private val target get() = InstrumentationRegistry.getInstrumentation().targetContext

    private val core get() = (target.applicationContext as AnixApplication).core

    private fun text(id: Int) = target.getString(id)

    private fun string(name: String): String {
        val id = target.resources.getIdentifier(name, "string", target.packageName)
        require(id != 0) { "no string resource named $name" }
        return text(id)
    }

    /** Starts a fresh activity for the next group (the previous one is closed first). Its life is logged. */
    private fun launch() {
        close()
        val started = ActivityScenario.launch(MainActivity::class.java)
        started.onActivity { activity ->
            activity.lifecycle.addObserver(
                androidx.lifecycle.LifecycleEventObserver { _, event -> Log.i(TAG, "activity ${activity.hashCode()}: $event") },
            )
        }
        scenario = started
        compose.waitForIdle()
    }

    private fun close() {
        val old = scenario ?: return
        scenario = null
        runCatching { old.close() }
    }

    /** Runs [block] on the open activity; a clear failure when it has been destroyed meanwhile. */
    private fun <T> onActivity(block: (MainActivity) -> T): T {
        val open = checkNotNull(scenario) { "no activity is open" }
        check(open.state != Lifecycle.State.DESTROYED) { "the activity was destroyed during the group" }
        var answer: Result<T>? = null
        open.onActivity { answer = runCatching { block(it) } }
        return checkNotNull(answer).getOrThrow()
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


    // ---- navigation that waits for the page and does not trust one click

    // The bar's item only: a page can hold a control of the same name (首页 offers the routing mode "Rules"), which a
    // plain text match pressed instead of the bar's 规则, leaving the walk on 首页.
    private fun navMatcher(label: String): SemanticsMatcher =
        hasText(label) and hasClickAction() and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)

    private fun visibleTexts(): String =
        compose.onAllNodes(SemanticsMatcher("has a text") { it.config.contains(SemanticsProperties.Text) }, useUnmergedTree = true)
            .fetchSemanticsNodes().flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }
            .distinct().take(30).joinToString(" | ")

    private fun back() {
        onActivity { it.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
    }

    /** Presses [node] once it is on the screen: scrolled into view when it is in a scrolling container. */
    private fun press(matcher: SemanticsMatcher) {
        val interaction = compose.onAllNodes(matcher)[0]
        try {
            interaction.performScrollTo()
        } catch (_: Throwable) {
            // not in a scrolling container, or already in view
        }
        interaction.performClick()
        compose.waitForIdle()
    }

    /** Opens a page of the bottom bar: waits for the bar, and when it is not there (a dialog or a sub-page is in the way) goes back. */
    private fun navigate(label: String) {
        var last: Throwable? = null
        repeat(NAV_ATTEMPTS) {
            compose.waitForIdle()
            try {
                compose.waitUntil(NAV_MILLIS) { compose.onAllNodes(navMatcher(label)).fetchSemanticsNodes().isNotEmpty() }
                press(navMatcher(label))
                return
            } catch (failure: Throwable) {
                last = failure
                back()
            }
        }
        throw IllegalStateException("'$label' is not in the navigation (${last?.message?.lineSequence()?.firstOrNull()}); on the screen: ${visibleTexts()}")
    }

    // ---- the manifest's `needs`

    private class Fixture(private val body: String, private val type: String, private val headers: List<String>) : AutoCloseable {
        private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        val link = "http://127.0.0.1:${socket.localPort}/nodes"

        init {
            Thread {
                while (!socket.isClosed) {
                    try {
                        socket.accept().use { client ->
                            val reader = client.getInputStream().bufferedReader()
                            while (true) if (reader.readLine().isNullOrEmpty()) break
                            val bytes = body.toByteArray(Charsets.UTF_8)
                            val head = (listOf("HTTP/1.1 200 OK", "content-type: $type; charset=utf-8", "content-length: ${bytes.size}", "connection: close") +
                                headers + listOf("", "")).joinToString("\r\n")
                            client.getOutputStream().apply { write(head.toByteArray()); write(bytes); flush() }
                        }
                    } catch (_: IOException) {
                        // closed, or a client that went away
                    }
                }
            }.apply { isDaemon = true }.start()
        }

        override fun close() = socket.close()
    }

    private val fixtures = mutableListOf<Fixture>()

    private fun <T> ask(block: suspend () -> T): T = runBlocking { block() }

    private fun importNodes() {
        ask { core.importSubscription("$FIRST_NODE\n$SECOND_NODE") }
    }

    /**
     * Prepares what a group's entries need, like the desktop runners do: `direct_egress`, `nodes`, `subscription`,
     * `groups`, `connected` (`node_dialog` is taken after the page is open; `tun` has no Android entry and is refused).
     * The Android app keeps the direct exit to debug mode (in proxy mode, where every entry that needs a connection
     * lives, it sends the direct exit off again within a poll), and its connection switch is on only with a node in the
     * client, so `direct_egress` and `connected` import the two nodes the desktops' `nodes` step imports and connect
     * through the first of them; the direct exit is not asked for. This works on the client only, before the page is
     * open, so it needs no activity.
     */
    private fun prepare(needs: List<String>) {
        val unknown = needs.filter { it !in PREPARED }
        require(unknown.isEmpty()) { "the runner does not prepare the need ${unknown.joinToString(", ") { "'$it'" }}" }
        val wantsNodes = "nodes" in needs || "direct_egress" in needs || "connected" in needs
        if (wantsNodes) importNodes()
        if ("subscription" in needs) {
            val fixture = Fixture("$FIRST_NODE\n$SECOND_NODE", "text/plain", listOf("subscription-userinfo: $USERINFO"))
            fixtures += fixture
            ask { core.importSubscription(fixture.link) }
            // A second subscription, taken as the one in use: the first one's menu then offers 使用 (it is not in use).
            val other = Fixture(THIRD_NODE, "text/plain", emptyList())
            fixtures += other
            ask {
                core.importSubscription(other.link)
                core.subscriptions().lastOrNull()?.let { core.selectSubscription(it.id) }
            }
        }
        if ("groups" in needs) {
            val fixture = Fixture(ROUTED, "text/yaml", emptyList())
            fixtures += fixture
            ask { core.importSubscription(fixture.link) }
        }
        if ("custom_dns" in needs) ask { core.setDnsPreset("custom") }
        if ("connected" in needs) {
            ask { core.connect() }
            if (!pollUntil(CORE_MILLIS) { ask { core.overview().overview.state } == "connected" }) {
                throw IllegalStateException("the client did not connect: ${connectionFacts()}")
            }
        }
        // Capture is the debug pages' own switch; the fixtures hold no decrypted request, so it is on and empty.
        if ("capture" in needs) ask { core.setCapture(true) }
    }

    private fun pollUntil(millis: Long, done: () -> Boolean): Boolean {
        val end = System.currentTimeMillis() + millis
        while (System.currentTimeMillis() < end) {
            if (runCatching(done).getOrDefault(false)) return true
            Thread.sleep(POLL_MILLIS)
        }
        return false
    }

    /** What the client says about its connection, for a failure's message. */
    private fun connectionFacts(): String = runCatching {
        ask {
            val data = core.overview()
            "state ${data.overview.state}, egress ${data.overview.egress}, can connect ${data.overview.canConnect}, " +
                "nodes ${data.nodeCount}, error ${data.overview.error}"
        }
    }.getOrElse { "unreadable (${it.message})" }

    /** What the client answers to the rule pages' reads and to the QUIC switch, for a failure's message. */
    private fun clientFacts(): String = runCatching {
        ask {
            val hits = runCatching { core.ruleHits()?.let { "hits answered" } ?: "hits null" }.getOrElse { "hits ${it.message}" }
            val groups = runCatching { "groups ${core.nativeGroups().size}" }.getOrElse { "groups ${it.message}" }
            val sets = runCatching { "rule sets ${core.ruleSetsView().ruleSets.size}" }.getOrElse { "rule sets ${it.message}" }
            val quic = runCatching { core.setBlockQuic(true).message }.getOrElse { "set_block_quic ${it.message}" }
            runCatching { core.setBlockQuic(false) }
            "$hits; $groups; $sets; set_block_quic: $quic"
        }
    }.getOrElse { "unreadable (${it.message})" }

    /** Leaves the client as a fresh install, so the next group starts from the same state. */
    private fun cleanUp() {
        runCatching { ask { core.disconnect() } }
        runCatching { ask { core.setDirectEgress(false) } }
        runCatching { ask { core.setCapture(false) } }
        runCatching { ask { core.setDnsPreset("system") } }
        runCatching { ask { core.subscriptions().forEach { core.removeSubscription(it.id) } } }
        fixtures.forEach { runCatching { it.close() } }
        fixtures.clear()
    }

    /** The details dialog of the node 'Test', from the menu of its row. */
    private fun openNodeDialog() {
        val more = hasContentDescription(target.getString(R.string.proxies_more, FIRST_NAME))
        compose.waitUntil(TIMEOUT_MILLIS) { compose.onAllNodes(more).fetchSemanticsNodes().isNotEmpty() }
        press(more)
        waitForText(text(R.string.proxies_edit))
        press(hasText(text(R.string.proxies_edit)))
        waitForText(text(R.string.node_name))
    }

    /** The system asks once whether the app may be a VPN; the emulator's answer is given up front, as a user would tap "OK". */
    private fun allowVpn() {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        automation.executeShellCommand("appops set ${target.packageName} ACTIVATE_VPN allow")
            .let { android.os.ParcelFileDescriptor.AutoCloseInputStream(it) }.use { it.readBytes() }
    }

    @Test
    fun walkTheManifest() {
        var harness: String? = null
        try {
            val plan = JSONObject(
                InstrumentationRegistry.getInstrumentation().context.assets.open("parity-plan.json")
                    .bufferedReader().use { it.readText() },
            ).getJSONArray("entries")
            allowVpn()
            launch()
            onboard()
            close()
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
        navigate(text(R.string.nav_settings))
        waitForText(text(R.string.settings_usage))
        press(hasText(text(if (wanted == "debug") R.string.mode_debug else R.string.mode_proxy)))
        mode = wanted
    }

    private fun walk(plan: JSONArray) {
        // Entries are grouped by where they are: mode, page and the steps that open them.
        val groups = LinkedHashMap<String, MutableList<JSONObject>>()
        for (index in 0 until plan.length()) {
            val entry = plan.getJSONObject(index)
            val key = listOf(entry.optString("mode", "proxy"), entry.optString("route"), entry.optJSONArray("open")?.toString().orEmpty(), entry.optJSONArray("needs")?.toString().orEmpty())
                .joinToString("|")
            groups.getOrPut(key) { mutableListOf() }.add(entry)
        }
        for ((_, entries) in groups) {
            val first = entries[0]
            var stopped: String? = null
            val needs = first.optJSONArray("needs")?.let { list -> (0 until list.length()).map { list.getString(it) } }.orEmpty()
            try {
                try {
                    prepare(needs)
                } catch (failure: Throwable) {
                    throw IllegalStateException("the needs $needs could not be prepared: ${failure.message}")
                }
                launch()
                switchMode(first.optString("mode", "proxy"))
                val route = first.optString("route")
                if (route.isNotEmpty()) navigate(string(route))
                val open = first.optJSONArray("open")
                for (step in 0 until (open?.length() ?: 0)) {
                    val target = open!!.getString(step)
                    compose.waitUntil(TIMEOUT_MILLIS) { nodes(target).isNotEmpty() }
                    press(matcher(target))
                }
                if ("node_dialog" in needs) openNodeDialog()
            } catch (failure: Throwable) {
                stopped = "the page could not be reached: ${failure.message?.lineSequence()?.firstOrNull()}"
            }
            for (entry in entries) {
                val problems = when {
                    stopped != null -> listOf(stopped)
                    else -> try {
                        probe(entry)
                    } catch (failure: Throwable) {
                        listOf("the control could not be checked: ${failure.message?.lineSequence()?.firstOrNull()}")
                    }
                }
                results.put(
                    JSONObject()
                        .put("feature", entry.getString("feature"))
                        .put("locator", entry.getString("locator"))
                        .put("result", if (problems.isEmpty()) "pass" else "fail")
                        .put("problems", JSONArray(problems)),
                )
            }
            // The next group opens a fresh activity (a dialog left open cannot hide its bar); the client goes back to a
            // fresh install.
            close()
            cleanUp()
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
                    (if (needs != null) " (needs $needs, prepared)" else "") +
                    (if (entry.optString("route") == "nav_rules") "; the client says: ${clientFacts()}" else "") +
                    "; on the screen: ${runCatching { visibleTexts() }.getOrDefault("unreadable")}",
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
        val activity = target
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
            "the app did not answer the toggle: the state stayed ${before}; the client says: ${clientFacts()}; on the screen: ${runCatching { visibleTexts() }.getOrDefault("unreadable")}"
        }
    }

    /** After pressing it, the target element's text says what the client answered. */
    private fun ackWatch(locator: String, ack: JSONObject): String? {
        val target = ack.getString("target")
        val expected = ack.getString("expect_after")
        compose.onAllNodes(matcher(locator))[0].performClick()
        return try {
            // The window may be without a compose root for a moment while the connection comes up (a root-less
            // read throws); the text is read again until it says what is expected.
            val seen = pollUntil(CORE_MILLIS) {
                runCatching { nodes(target).any { label(it).contains(expected, ignoreCase = true) } }.getOrDefault(false)
            }
            check(seen) { "the text never said it" }
            // Leave it as it was found: press again (a connection button becomes the disconnect button).
            nodes(locator).firstOrNull()?.let { compose.onAllNodes(matcher(locator))[0].performClick() }
            null
        } catch (failure: Throwable) {
            val said = runCatching { nodes(target).joinToString(" / ") { label(it) } }.getOrDefault("unreadable")
            "the client did not answer the command: '$target' never said '$expected' (it said '$said'; " +
                "${connectionFacts()}; ${failure::class.java.simpleName}: ${failure.message?.lineSequence()?.firstOrNull()})"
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
        const val NAV_MILLIS = 8_000L
        const val POLL_MILLIS = 500L
        const val NAV_ATTEMPTS = 3

        // The fixtures of the desktop runners (parity-gate-linux.py).
        const val FIRST_NAME = "Test"
        const val FIRST_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.9:11111#Test"
        const val SECOND_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.10:11111#Second"
        const val THIRD_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.11:11111#Third"
        const val USERINFO = "upload=100; download=900; total=5000; expire=1999999999"
        val PREPARED = setOf("direct_egress", "nodes", "node_dialog", "subscription", "groups", "connected", "custom_dns", "capture")
        val ROUTED = """
            proxies:
              - name: HK
                type: ss
                server: 203.0.113.30
                port: 11111
                cipher: aes-256-gcm
                password: f43c0eee-13b9-4f07-bec9-d4b744141503
              - name: JP
                type: ss
                server: 203.0.113.31
                port: 11112
                cipher: aes-256-gcm
                password: f43c0eee-13b9-4f07-bec9-d4b744141504
            proxy-groups:
              - name: Proxy
                type: select
                proxies:
                  - Auto
                  - HK
                  - DIRECT
              - name: Auto
                type: url-test
                proxies:
                  - JP
                  - HK
                url: http://www.gstatic.com/generate_204
                interval: 300
            rules:
              - DOMAIN-SUFFIX,example.org,DIRECT
              - MATCH,Proxy
        """.trimIndent() + "\n"
    }
}

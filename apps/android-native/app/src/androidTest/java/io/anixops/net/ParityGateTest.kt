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
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDisplayed
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.hasScrollAction
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import io.anixops.net.ui.SNACKBAR_TAG
import io.anixops.net.ui.ROW_ITEM_TAG
import io.anixops.net.core.RedirectDraft
import io.anixops.net.core.ReplayRequest
import io.anixops.net.core.ReplayResponse
import io.anixops.net.core.RequestFeed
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

    /**
     * Whether a node of [matcher] is in the tree. A lazy list composes only what is on the screen, so a row below the
     * fold (the requests page puts its filters and the setup steps above the list) is scrolled to first, in whichever
     * scrolling container holds it.
     */
    private fun present(matcher: SemanticsMatcher): Boolean {
        if (compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty()) return true
        val containers = compose.onAllNodes(hasScrollAction()).fetchSemanticsNodes().size
        for (index in 0 until containers) {
            runCatching { compose.onAllNodes(hasScrollAction())[index].performScrollToNode(matcher) }
            if (compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty()) return true
        }
        return false
    }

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

    private fun visibleTexts(limit: Int = 30): String =
        compose.onAllNodes(SemanticsMatcher("has a text") { it.config.contains(SemanticsProperties.Text) }, useUnmergedTree = true)
            .fetchSemanticsNodes().flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }
            .distinct().let { if (limit > 0) it.take(limit) else it.takeLast(-limit) }.joinToString(" | ")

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
        try {
            interaction.performClick()
        } catch (touch: Throwable) {
            // The touch could not be injected (the card is not under a point of the window); the control's own tap handler runs.
            try {
                interaction.performSemanticsAction(SemanticsActions.OnClick)
            } catch (action: Throwable) {
                throw IllegalStateException("neither a touch (${touch.message}) nor the tap action (${action.message}) reached the control".replace("\n", " ").take(900))
            }
        }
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

    /**
     * A web server on this device's loopback that answers every request with a small JSON body (what a request
     * through the engine gets back from an origin), and a "TLS port" that takes a connection and holds it open without
     * answering. The requests are sent through the engine's replay proxy (what the app's own 重放 uses), so the engine
     * itself opens the connections, captures them and answers the capture questions; nothing here writes into the capture.
     */
    private class Origin : AutoCloseable {
        private val web = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        private val held = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        private val open = java.util.Collections.synchronizedList(mutableListOf<Socket>())
        val webPort get() = web.localPort
        val heldPort get() = held.localPort

        init {
            Thread {
                while (!web.isClosed) {
                    try {
                        // One daemon thread per connection with a read timeout: a connection that never sends a full
                        // request head (a pre-opened or pooled one) must not hold the later requests behind it.
                        val client = web.accept()
                        client.soTimeout = 10_000
                        Thread { runCatching { client.use { answer(it) } } }.apply { isDaemon = true }.start()
                    } catch (_: IOException) {
                        // closed, or a client that went away
                    }
                }
            }.apply { isDaemon = true }.start()
            Thread {
                while (!held.isClosed) {
                    try {
                        val client = held.accept()
                        open += client
                        // Read what the client sends (a TLS hello) and never answer; the connection stays open.
                        Thread { runCatching { client.getInputStream().use { it.readBytes() } } }.apply { isDaemon = true }.start()
                    } catch (_: IOException) {
                        // closed
                    }
                }
            }.apply { isDaemon = true }.start()
        }

        private fun answer(client: Socket) {
            val input = client.getInputStream()
            val head = StringBuilder()
            while (!head.endsWith("\r\n\r\n")) {
                val next = input.read()
                if (next < 0) return
                head.append(next.toChar())
            }
            val length = Regex("(?i)content-length:\\s*(\\d+)").find(head)?.groupValues?.get(1)?.toInt() ?: 0
            val buffer = ByteArray(length)
            var read = 0
            while (read < length) {
                val count = input.read(buffer, read, length - read)
                if (count < 0) break
                read += count
            }
            val received = String(buffer, 0, read, Charsets.UTF_8)
            val line = head.lineSequence().first()
            val body = """{"ok":true,"request":"${line.replace("\"", "")}","received":${received.length},"items":[{"id":1,"name":"first"},{"id":2,"name":"second"}]}"""
            val bytes = body.toByteArray(Charsets.UTF_8)
            val reply = listOf(
                "HTTP/1.1 200 OK",
                "content-type: application/json; charset=utf-8",
                "content-length: ${bytes.size}",
                "connection: close",
                "",
                "",
            ).joinToString("\r\n")
            client.getOutputStream().apply { write(reply.toByteArray()); write(bytes); flush() }
        }

        override fun close() {
            runCatching { web.close() }
            runCatching { held.close() }
            synchronized(open) { open.forEach { runCatching { it.close() } } }
        }
    }

    private var origin: Origin? = null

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
        // The engine takes over plain HTTP once decryption is on, and only when the request's Host is a name (its sniffing
        // refuses an address), so the origin is reached as 'localhost'; no decryption list entry is involved. Decryption is
        // on before the connection, so that the engine does not restart under it.
        if ("capture" in needs) {
            ask {
                if (!core.snapshot().httpsDecryptionEnabled) core.enableHttpsMitm()
                // The decryption list takes domains with a dot only, so the held HTTPS connection asks for a dotted name that the
                // engine's own destination rewrite (a feature of the app, the extensions page's 重定向) sends to this device's origin.
                if (core.trafficRedirects().none { it.draft?.source == HELD_HOST }) {
                    core.addTrafficRedirect(RedirectDraft(source = HELD_HOST, network = "tcp", target = "127.0.0.1"), null)
                }
            }
        }
        if ("connected" in needs) {
            ask { core.connect() }
            if (!pollUntil(CORE_MILLIS) { ask { core.overview().overview.state } == "connected" }) {
                throw IllegalStateException("the client did not connect: ${connectionFacts()}")
            }
        }
        // Capture is the debug pages' own switch; the traffic it holds comes from [captureTraffic], once the page is in debug mode.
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
            val before = runCatching { "snapshot blockQuic ${core.snapshot().blockQuic}" }.getOrElse { "snapshot ${it.message}" }
            val quic = runCatching { core.setBlockQuic(true).message }.getOrElse { "set_block_quic ${it.message}" }
            runCatching { core.setBlockQuic(false) }
            "$hits; $groups; $sets; $before; set_block_quic: $quic"
        }
    }.getOrElse { "unreadable (${it.message})" }

    /**
     * What the capture entries need once the page is in its mode: the engine runs with the debug mode's direct exit
     * (the app asks for it when it is in debug mode with the direct choice), and two requests and one held HTTPS
     * connection have gone through it. They are sent through the engine's replay proxy to the loopback origin above,
     * so the capture holds what it holds for any traffic: a GET and a POST with JSON bodies (plain HTTP requests are
     * listed like decrypted ones), and a connection to a named host whose first bytes are a TLS hello that no rule
     * decrypts (the connection's raw bytes and the offer to decrypt its host). The wait ends when the capture's own
     * request list holds both requests, never on a timer alone; a group whose capture stays empty is a failure with
     * the facts, not a skip.
     */
    private fun captureTraffic() {
        if (!pollUntil(CORE_MILLIS) { ask { core.snapshot().directEgress } }) {
            throw IllegalStateException("the engine did not take the direct exit in debug mode: ${connectionFacts()}")
        }
        if (ask { core.captureStatus() }?.enabled != true) ask { core.setCapture(true) }
        val server = Origin()
        origin?.close()
        origin = server
        val json = listOf(listOf("accept", "application/json"), listOf("x-fixture", "parity"))
        replies = try {
            ask {
                listOf(core.replay(ReplayRequest("GET", "http://localhost:${server.webPort}/api/items?page=1", json))) + listOf(
                core.replay(
                    ReplayRequest(
                        "POST",
                        "http://localhost:${server.webPort}/api/items",
                        json + listOf(listOf("content-type", "application/json")),
                        Base64.encodeToString("""{"name":"third","tags":["a","b"]}""".toByteArray(), Base64.NO_WRAP),
                    ),
                ))
            }
        } catch (error: Exception) {
            throw IllegalStateException(
                "a replay through the engine failed: ${error.message}: ${connectionFacts()}; ${captureFacts()}",
                error,
            )
        }
        // The HTTPS connection never completes (the origin does not answer the hello); its request ends with the
        // client's timeout, which is why it runs on a thread of its own and its error is of no interest.
        // The client gives up on it after 30 s, and the connections page lists open connections only, so the request is
        // sent again for as long as this origin is the group's: one such connection is open whenever the page is read.
        Thread {
            while (origin === server) {
                runCatching { ask { core.replay(ReplayRequest("GET", "https://$HELD_HOST:${server.heldPort}/", json)) } }
            }
        }.apply { isDaemon = true }.start()
        val listed = pollUntil(CORE_MILLIS) {
            ask { core.requests(RequestFeed(), "", "seq", true).shown.size } >= 2
        }
        if (!listed) {
            throw IllegalStateException("the capture holds no request after two went through the engine: ${captureFacts()}")
        }
    }

    /** What the replayed requests got back (status and the start of the body), for a failure's message. */
    private var replies: List<ReplayResponse> = emptyList()

    private fun captureFacts(): String = runCatching {
        ask {
            val status = core.captureStatus()
            val rows = core.requests(RequestFeed(), "", "seq", true).shown.size
            val answers = replies.joinToString(" | ") {
                "${it.status} " + String(Base64.decode(it.bodyBase64, Base64.DEFAULT), Charsets.UTF_8).take(120)
            }
            val held = (1L..40L).mapNotNull { id ->
                runCatching { core.captureConnection(id) }.getOrNull()?.let { kept ->
                    "#$id ${kept.destination} host ${kept.host} decrypted ${kept.decrypted} http ${kept.http.size} " +
                        "up ${kept.upload.seen} down ${kept.download.seen}"
                }
            }.take(10).joinToString(" | ")
            "capture ${status?.enabled}, ${status?.connections} connections, $rows requests; replies [$answers]; " +
                "connections [$held]; ${connectionFacts()}"
        }
    }.getOrElse { "unreadable (${it.message})" }

    /** Leaves the client as a fresh install, so the next group starts from the same state. */
    private fun cleanUp() {
        runCatching { ask { core.disconnect() } }
        runCatching { ask { core.saveTrafficRedirects(core.trafficRedirects().filter { it.draft?.source != HELD_HOST }) } }
        runCatching { ask { core.setDirectEgress(false) } }
        runCatching { ask { core.setCapture(false) } }
        runCatching { ask { if (core.snapshot().httpsDecryptionEnabled) core.disableHttpsMitm() } }
        runCatching { ask { core.setDnsPreset("system") } }
        runCatching { ask { core.subscriptions().forEach { core.removeSubscription(it.id) } } }
        fixtures.forEach { runCatching { it.close() } }
        fixtures.clear()
        origin?.let { runCatching { it.close() } }
        origin = null
    }

    /**
     * The details dialog of the node 'Test', from the menu of its row. The page is a lazy list: the row can be below
     * the fold (the subscriptions and other sections come first), so it is scrolled to, not just waited for. Each wait
     * names its step and what was on the screen when it gave up.
     */
    private fun openNodeDialog() {
        val more = hasContentDescription(target.getString(R.string.proxies_more, FIRST_NAME))
        val edit = text(R.string.proxies_edit)
        val editMenuItem = hasText(edit) and hasClickAction() and hasAnyAncestor(isPopup())
        val editItem = compose.onNode(editMenuItem)
        val field = text(R.string.node_name)
        fun step(name: String, facts: () -> String = { "" }, wanted: () -> Boolean) {
            try {
                compose.waitUntil(TIMEOUT_MILLIS) { wanted() }
            } catch (failure: Throwable) {
                throw IllegalStateException(
                    "the node dialog step '$name' found nothing; on the screen: ${visibleTexts(60)}; ${connectionFacts()}" +
                        facts().let { if (it.isEmpty()) "" else "; $it" },
                )
            }
        }
        step("the more button of '$FIRST_NAME'") { present(more) }
        press(more)
        step("the menu item '$edit'") { editItem.isDisplayed() }
        val before = visibleTextList().toSet()
        // A touch can dismiss the popup if its window moves between locating the item and injecting the touch.
        editItem.assertIsEnabled().performSemanticsAction(SemanticsActions.OnClick) { activate ->
            check(activate()) { "the menu item '$edit' did not handle activation" }
        }
        compose.waitForIdle()
        val menuStillShown = editItem.isDisplayed()
        val appeared = LinkedHashSet<String>()
        step(
            "the field '$field'",
            {
                "menu item '$edit' still shown after press: $menuStillShown; " +
                    "texts that appeared while waiting: $appeared; nodeForm: ${nodeFormFacts()}"
            },
        ) {
            visibleTextList().filter { it !in before }.forEach { if (appeared.size < 20) appeared.add(it) }
            compose.onAllNodes(hasText(field)).fetchSemanticsNodes().isNotEmpty()
        }
    }

    /** Every text on the screen now, one by one. */
    private fun visibleTextList(): List<String> {
        val hasText = SemanticsMatcher("has a text") { it.config.contains(SemanticsProperties.Text) }
        return compose.onAllNodes(hasText, useUnmergedTree = true).fetchSemanticsNodes()
            .flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }
            .distinct()
    }

    /** What the core answers to the form read of the node [FIRST_NAME] (the read the Edit item makes), within 10 s. */
    private fun nodeFormFacts(): String {
        var answer = "no answer"
        val started = System.currentTimeMillis()
        val reader = Thread {
            answer = try {
                ask {
                    val node = core.nodes().firstOrNull { it.label == FIRST_NAME }
                        ?: return@ask "no node labelled '$FIRST_NAME' among ${core.nodes().map { it.label }.take(10)}"
                    val form = core.nodeForm(node.id)
                    "answered: name ${form.name}, port ${form.port}, keepReason ${form.keepReason}"
                }
            } catch (error: Throwable) {
                "refused: ${error::class.java.simpleName}: ${error.message}"
            }
        }.apply { isDaemon = true; start() }
        reader.join(10_000)
        return "$answer (${System.currentTimeMillis() - started} ms${if (reader.isAlive) ", still running" else ""})"
    }

    /**
     * The system asks, once each, whether the app may be a VPN and whether it may post notifications (the app asks for
     * them after the first connect the user makes); the answers are given up front, as a user would tap "Allow".
     * A question left open puts a system dialog in front of the window, and the window then has no compose root while
     * the connection comes up (the first run of the connection button read "unreadable" for that reason).
     */
    private fun allowSystemAsks() {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        fun shell(command: String) {
            automation.executeShellCommand(command)
                .let { android.os.ParcelFileDescriptor.AutoCloseInputStream(it) }.use { it.readBytes() }
        }
        shell("appops set ${target.packageName} ACTIVATE_VPN allow")
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
            shell("pm grant ${target.packageName} android.permission.POST_NOTIFICATIONS")
        }
    }

    @Test
    fun walkTheManifest() {
        var harness: String? = null
        try {
            val plan = JSONObject(
                InstrumentationRegistry.getInstrumentation().context.assets.open("parity-plan.json")
                    .bufferedReader().use { it.readText() },
            ).getJSONArray("entries")
            allowSystemAsks()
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
                if ("capture" in needs) captureTraffic()
                val route = first.optString("route")
                if (route.isNotEmpty()) navigate(string(route))
                val open = first.optJSONArray("open")
                for (step in 0 until (open?.length() ?: 0)) {
                    val target = open!!.getString(step)
                    // The capture's connection line that opens is the held TLS connection to 'localhost' (newer system
                    // connections of the device are listed above it).
                    val wanted = if (target == "requests.connection_line") {
                        hasTestTag(ROW_ITEM_TAG) and hasText(HELD_HOST, substring = true)
                    } else if (target == "requests.table") {
                        // The tag is also the empty list's hint: the row itself is what is waited for.
                        hasTestTag(ROW_ITEM_TAG) and hasText("localhost", substring = true)
                    } else {
                        matcher(target)
                    }
                    try {
                        compose.waitUntil(TIMEOUT_MILLIS) { present(wanted) }
                    } catch (failure: Throwable) {
                        throw IllegalStateException("the step '$target' found nothing; on the screen: ${visibleTexts(60)}")
                    }
                    // The list's first card carries the tag; it is the row inside it that takes the tap.
                    press(wanted)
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
            compose.waitUntil(SETTLE_MILLIS) { present(matcher(locator)) }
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

    /** A message on the snackbar covers the bottom of the page (the last row of a long page): a person waits for it to go too. */
    private fun clearSnackbar() {
        runCatching {
            compose.waitUntil(SNACKBAR_WAIT_MILLIS) {
                compose.onAllNodes(hasTestTag(SNACKBAR_TAG)).fetchSemanticsNodes().all { it.children.isEmpty() }
            }
        }
    }

    /** The switch flips to what the app reports, and flips back. (Persistence over a restart is not checked here.) */
    private fun ackToggle(locator: String): String? {
        val before = state(locator) ?: return "a switch must expose its state"
        clearSnackbar()
        compose.onAllNodes(matcher(locator))[0].performClick()
        compose.waitForIdle()
        return try {
            compose.waitUntil(TIMEOUT_MILLIS) { state(locator) != before }
            clearSnackbar()
            compose.onAllNodes(matcher(locator))[0].performClick()
            compose.waitForIdle()
            null
        } catch (_: Throwable) {
            val node = runCatching { nodes(locator).firstOrNull() }.getOrNull()
            // A click of the accessibility action, which skips hit testing: tells a click that never reached the row
            // from a row whose action the app does not answer.
            val viaAction = runCatching {
                compose.onAllNodes(matcher(locator))[0].performSemanticsAction(SemanticsActions.OnClick)
                compose.waitForIdle()
                runCatching { compose.waitUntil(5_000) { state(locator) != before } }
                "the state is ${state(locator)} after the accessibility click"
            }.getOrElse { "the accessibility click failed: ${it.message}" }
            val where = node?.let { "disabled ${it.config.contains(SemanticsProperties.Disabled)}, bounds ${it.boundsInRoot}" }
            "the app did not answer the toggle: the state stayed ${before} ($where; $viaAction); the client says: ${clientFacts()}; on the screen (end): ${runCatching { visibleTexts(-12) }.getOrDefault("unreadable")}"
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
        const val HELD_HOST = "held.parity.test"
        const val TAG = "AnixOpsParity"
        const val TIMEOUT_MILLIS = 30_000L
        const val SNACKBAR_WAIT_MILLIS = 30_000L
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

package io.anixops.net.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

/** The protocol filter and the node order of the proxies page (P3, P4), and the traffic ranking of the overview (H10). */
class ProxyArrangeTest {
    private fun node(id: String, label: String, protocol: String, ms: Long? = null, tested: Boolean = ms != null) =
        NodeRow(id, label, protocol, delay = if (tested) Delay(ms, if (ms == null) "failed" else "fast") else null)

    private val view = ProxiesView(
        total = 6,
        shown = 6,
        sections = listOf(
            NodeSection(
                group = "Panel",
                source = "s1",
                nodes = listOf(
                    node("a", "Tokyo 02", "VLESS", 90),
                    node("b", "tokyo 01", "Trojan", 40),
                    node("c", "Osaka", "VLESS"),
                    node("d", "Seoul", "VLESS", tested = true),
                ),
            ),
            NodeSection(group = null, nodes = listOf(node("e", "Lima", "Trojan", 200), node("f", "Oslo", "hysteria2"))),
        ),
    )

    @Test
    fun theProtocolsAreEachListedOnceByName() {
        assertEquals(listOf("hysteria2", "Trojan", "VLESS"), view.protocols())
    }

    @Test
    fun noFilterAndTheDefaultOrderLeaveTheViewAsItIs() {
        assertSame(view, view.arranged(null, NodeSort.Default))
    }

    @Test
    fun aProtocolLeavesItsNodesAndDropsEmptySubscriptions() {
        val vless = view.arranged("vless", NodeSort.Default)
        assertEquals(listOf("a", "c", "d"), vless.sections.flatMap { s -> s.nodes.map { it.id } })
        assertEquals(1, vless.sections.size)
        assertEquals(3, vless.shown)
        // The total is how many nodes there are, not how many show.
        assertEquals(6, vless.total)
        assertEquals(1, view.arranged("hysteria2", NodeSort.Default).sections.single().nodes.size)
    }

    @Test
    fun byNameIgnoresCaseWithinEachSubscription() {
        val named = view.arranged(null, NodeSort.Name)
        assertEquals(listOf("Osaka", "Seoul", "tokyo 01", "Tokyo 02"), named.sections[0].nodes.map { it.label })
        assertEquals(listOf("Lima", "Oslo"), named.sections[1].nodes.map { it.label })
    }

    @Test
    fun byDelayPutsAnswersFirstThenTimeoutsThenUntested() {
        val fast = view.arranged(null, NodeSort.Latency)
        // 40 ms, 90 ms, then Seoul (timed out), then Osaka (never tested).
        assertEquals(listOf("b", "a", "d", "c"), fast.sections[0].nodes.map { it.id })
        assertEquals(listOf("e", "f"), fast.sections[1].nodes.map { it.id })
    }

    @Test
    fun theSortKeyIsStoredByName() {
        assertEquals(NodeSort.Latency, NodeSort.of("latency"))
        assertEquals(NodeSort.Default, NodeSort.of(null))
        assertEquals(NodeSort.Default, NodeSort.of("other"))
    }

    private fun entry(id: Long, target: String, route: List<String>, up: Long = 0, down: Long = 0) =
        ConnectionEntry(id = id, target = target, route = route, upload = up, download = down)

    @Test
    fun aTargetsHostLosesItsPort() {
        assertEquals("example.com", entry(1, "example.com:443", emptyList()).host)
        assertEquals("example.org", entry(1, "example.org", emptyList()).host)
        assertEquals("::1", entry(1, "[::1]:443", emptyList()).host)
        assertEquals("2001:db8::1", entry(1, "2001:db8::1", emptyList()).host)
    }

    @Test
    fun theRankingGroupsByHostAndLeavesOutIdleOnes() {
        val ranking = topTraffic(
            listOf(
                entry(1, "a.example:443", listOf("Tokyo"), up = 10, down = 90),
                entry(2, "a.example:80", listOf("Tokyo"), down = 50),
                entry(3, "b.example:443", listOf("DIRECT"), down = 120),
                entry(4, "idle.example:443", listOf("DIRECT")),
            ),
            limit = 2,
        )
        assertEquals(listOf("a.example" to 150L, "b.example" to 120L), ranking.map { it.name to it.bytes })
        assertEquals(2, ranking[0].connections)
    }

    @Test
    fun theExitSplitSharesBytesAndFallsBackToCounts() {
        val busy = exitDistribution(
            listOf(
                entry(1, "a:1", listOf("Proxy", "Tokyo"), down = 300),
                entry(2, "b:1", listOf("Tokyo"), down = 100),
                entry(3, "c:1", listOf("DIRECT"), down = 100),
                entry(4, "d:1", emptyList(), down = 0),
            ),
            unknown = "?",
        )
        assertEquals(listOf("Tokyo", "DIRECT", "?"), busy.map { it.exit })
        assertEquals(0.8f, busy[0].share, 0.001f)
        assertEquals(0.2f, busy[1].share, 0.001f)
        assertEquals(1, busy[2].connections)

        val idle = exitDistribution(listOf(entry(1, "a:1", listOf("Tokyo")), entry(2, "b:1", listOf("Tokyo")), entry(3, "c:1", listOf("DIRECT"))))
        assertEquals(listOf("Tokyo", "DIRECT"), idle.map { it.exit })
        assertEquals(2f / 3f, idle[0].share, 0.001f)
        assertEquals(emptyList<ExitShare>(), exitDistribution(emptyList()))
    }
}

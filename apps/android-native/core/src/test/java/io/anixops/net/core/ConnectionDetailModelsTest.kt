package io.anixops.net.core

import java.io.File
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The shared samples of `view.path_latency` and of the route decision in `view.connections`. */
class ConnectionDetailModelsTest {
    private val cases: List<JsonObject> by lazy {
        val path = System.getProperty("viewCases") ?: error("the viewCases system property is not set")
        Envelope.json.parseToJsonElement(File(path).readText()).jsonArray.map { it.jsonObject }
    }

    private fun answers(command: String): List<JsonElement> =
        cases.filter { it["command"]?.jsonPrimitive?.content == command && "answer" in it }.map { it.getValue("answer") }

    @Test
    fun pathLatencyAnswersDecode() {
        val paths = answers("view.path_latency").map { Envelope.json.decodeFromJsonElement(PathLatency.serializer(), it) }
        assertTrue("no view.path_latency samples", paths.isNotEmpty())
        assertTrue(paths.any { !it.running && it.hops.isEmpty() })
        val hops = paths.flatMap { it.hops }
        assertTrue(hops.all { it.kind in setOf("gateway", "dns", "node", "target") })
        assertTrue(hops.all { it.state in setOf("measured", "pending", "unavailable") })
        assertTrue(hops.all { (it.state == "measured") == (it.ms != null) })
        assertTrue(hops.any { it.probes.size > 1 })
        assertTrue(paths.any { it.slowest != null && it.totalMs != null })
    }

    private val rows: List<ConnectionEntry> by lazy {
        answers("view.connections").flatMap {
            Envelope.json.decodeFromJsonElement(ConnectionSearch.serializer(), it).connections
        }
    }

    @Test
    fun aDecisionReadsInOrder() {
        val trace = rows.mapNotNull { it.trace }.first { it.ruleSet == "media" }
        assertEquals(
            listOf(
                DecisionLine.Omitted(18),
                DecisionLine.Unmatched("DOMAIN,ads.example", skipped = false),
                DecisionLine.Unmatched("IP-CIDR,10.0.0.0/8,no-resolve", skipped = true),
                DecisionLine.SkippedByIndex(3480),
                DecisionLine.Matched("RULE-SET,media"),
                DecisionLine.Place(3501, "media", isFinal = false),
                DecisionLine.Group(GroupChoice("Proxy", "Auto", "selected")),
                DecisionLine.Group(GroupChoice("Auto", "Tokyo", "fastest")),
            ),
            trace.lines(),
        )
    }

    @Test
    fun theFinalRuleHasNoPlaceAndARowWithoutATraceSaysNothing() {
        val last = rows.mapNotNull { it.trace }.first { it.isFinal }
        assertTrue(DecisionLine.Place(null, null, isFinal = true) in last.lines())
        assertTrue(rows.any { it.trace == null && it.detail == null })
        assertNull(RouteTrace().lines().firstOrNull())
    }

    @Test
    fun onlyThePresentDetailsAreListed() {
        val details = rows.mapNotNull { it.detail }.map { it.fields().map { field -> field.first } }
        assertTrue(listOf(DetailField.Device) in details)
        assertTrue(listOf(DetailField.Process, DetailField.Pid, DetailField.Remote, DetailField.Region) in details)
    }
}

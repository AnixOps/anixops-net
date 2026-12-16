package io.anixops.net.platform

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The addresses the engine chose reach the VPN as `address/length` (`TunnelInterface.addresses` of the Rust client).
 * The cases are the shared ones of `view.interface_addresses` (crates/client-view/fixtures/interface_addresses.json).
 */
class TunnelCidrTest {
    private val cases: List<JsonObject> by lazy {
        val path = System.getProperty("interfaceAddressCases") ?: error("interfaceAddressCases is not set")
        Json.parseToJsonElement(File(path).readText()).jsonArray.map { it.jsonObject }
    }

    private fun wanted(case: JsonObject): List<String> =
        case.getValue("answer").jsonObject.getValue("wanted").jsonArray.map { it.jsonPrimitive.content }

    /** Cases whose answer is what the VPN takes as it is given: `as_given`, ready, without fixed addresses. */
    private fun asGiven(): List<JsonObject> = cases.filter { case ->
        val args = case.getValue("args").jsonObject
        val mode = (args["mode"] as? JsonPrimitive)?.contentOrNull
        val ready = case.getValue("answer").jsonObject["ready"]?.jsonPrimitive?.booleanOrNull == true
        ready && (mode == null || mode == "as_given") && "fixed" !in args
    }

    @Test
    fun everyAddressTheSharedLayerWantsIsOneTheServiceCanHandOn() {
        val all = asGiven().flatMap { wanted(it) }
        assertTrue("the shared cases were read", all.size >= 10)
        for (text in all) {
            val (address, prefix) = TunnelCidr.parse(text)
            assertEquals(text, "$address/$prefix".lowercase(), text.lowercase())
        }
    }

    @Test
    fun theHostBitsOfAnInterfaceAddressAreKept() {
        // 10.144.x is a mesh range; the address is the interface's own, not the network's.
        assertEquals(Pair("10.144.0.9", 24), TunnelCidr.parse("10.144.0.9/24"))
        assertEquals(Pair("fd00:4e43:1::7", 64), TunnelCidr.parse("fd00:4e43:1::7/64"))
        assertEquals(Pair("2001:db8::1", 128), TunnelCidr.parse("2001:db8::1/128"))
        assertEquals(Pair("192.0.2.5", 32), TunnelCidr.parse("192.0.2.5/32"))
    }

    @Test
    fun whatIsNotAnAddressWithALengthIsRefusedBeforeTheBuilder() {
        val bad = listOf(
            "", "/24", "192.0.2.5", "192.0.2.5/", "192.0.2.5/33", "192.0.2.5/-1", "192.0.2.5/x",
            "192.0.2/24", "192.0.2.256/24", "192.0.2.5.1/24", "example.org/24", "2001:db8::1/129",
            "2001:db8::g/64", "::/", "1:2:3:4:5:6:7:8:9/64",
        )
        for (text in bad) {
            try {
                TunnelCidr.parse(text)
                fail("'$text' is not a tunnel address")
            } catch (expected: IllegalArgumentException) {
                // refused
            }
        }
    }

    @Test
    fun theStateDirectoryIsOwnToTheAppAndKeptOutOfBackups() {
        val noBackup = File("/data/user/0/io.anixops.net/no_backup")
        assertEquals("/data/user/0/io.anixops.net/no_backup/mesh-state", MeshStateDir.path(noBackup))
        assertTrue(File(MeshStateDir.path(noBackup)).isAbsolute)
    }

    @Test
    fun theFixtureIsAnArrayOfCases() {
        assertTrue(cases.isNotEmpty())
        assertTrue(cases.all { it["answer"] is JsonObject && it["args"] is JsonObject })
        assertTrue(cases.all { it.getValue("answer").jsonObject["wanted"] is JsonArray })
    }
}

package io.anixops.net.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The 添加网络 form: the same rules as the Apple form (`MeshNetworksTests`). */
class MeshNetworksTest {
    private fun draft(
        name: String = "office",
        secret: String = "s3cret",
        peers: String = "203.0.113.10:11010",
        address: String = "10.144.144.5/24",
        forwardSecrecy: Boolean? = true,
    ) = MeshNetworkDraft(name, secret, peers, address, forwardSecrecy)

    private val fixed = MeshAddressPlan(mode = "fixed", address = "10.144.144.5/24")
    private val missing = MeshAddressPlan(mode = "auto", problem = "address_missing")

    @Test
    fun problemsComeInFormOrder() {
        assertEquals(MeshNetworkDraft.Problem.Name, draft(name = " ").problem)
        assertEquals(MeshNetworkDraft.Problem.Name, draft(name = "a".repeat(65)).problem)
        assertEquals(MeshNetworkDraft.Problem.Name, draft(name = "a/b").problem)
        assertEquals(MeshNetworkDraft.Problem.Secret, draft(secret = "").problem)
        assertEquals(MeshNetworkDraft.Problem.Peers, draft(peers = " \n ").problem)
        assertEquals(MeshNetworkDraft.Problem.Peer("203.0.113.10:0"), draft(peers = "203.0.113.10:0").problem)
        assertEquals(MeshNetworkDraft.Problem.Peer("host:70000"), draft(peers = "host:70000").problem)
        assertEquals(MeshNetworkDraft.Problem.Peer("[2001:db8::1"), draft(peers = "[2001:db8::1").problem)
        assertEquals(MeshNetworkDraft.Problem.Peer("a:b:c"), draft(peers = "a:b:c").problem)
        assertEquals(MeshNetworkDraft.Problem.Peer("bad host"), draft(peers = "bad host").problem)
        // The address and range are read by the shared view, not by the form.
        assertNull(draft(address = "").problem)
        assertNull(draft(address = "not an address").problem)
        assertNull(draft(name = "办公室").problem)
    }

    @Test
    fun peerLines() {
        assertEquals(MeshNetworkDraft.Peer("mesh.example.net", 11010, "tcp"), MeshNetworkDraft.peer("mesh.example.net"))
        assertEquals(MeshNetworkDraft.Peer("203.0.113.10", 11011, "udp"), MeshNetworkDraft.peer("UDP://203.0.113.10:11011"))
        assertEquals(MeshNetworkDraft.Peer("2001:db8::1", 443, "tcp"), MeshNetworkDraft.peer("tcp://[2001:db8::1]:443"))
        assertEquals(MeshNetworkDraft.Peer("2001:db8::1", 11010, "tcp"), MeshNetworkDraft.peer("[2001:db8::1]"))
        assertEquals("::ffff:192.0.2.1", MeshNetworkDraft.peer("[::ffff:192.0.2.1]")?.server)
        assertNull(MeshNetworkDraft.peer("[not-v6]:1"))
        assertNull(MeshNetworkDraft.peer("[1:2:3:4:5:6:7:8:9]"))
        assertNull(MeshNetworkDraft.peer("[1::2::3]"))
    }

    @Test
    fun aDraftWithoutAnEncryptionModeIsInvalid() {
        // The form starts without a mode and never picks one.
        assertNull(MeshNetworkDraft().forwardSecrecy)
        assertNull(draft(forwardSecrecy = null).problem)
        assertEquals(MeshNetworkDraft.Problem.EncryptionMissing, draft(forwardSecrecy = null).problem(fixed))
        assertNull(draft(forwardSecrecy = null).config(fixed))
        assertNull(draft(forwardSecrecy = true).problem(fixed))
        assertNull(draft(forwardSecrecy = false).problem(fixed))
        // Every earlier problem is still said first.
        assertEquals(MeshNetworkDraft.Problem.Name, draft(name = "", forwardSecrecy = null).problem(fixed))
        assertEquals(MeshNetworkDraft.Problem.Name, draft(name = "", forwardSecrecy = null).problem(missing))
    }

    @Test
    fun theConfigIsAnAccessNodeWithItsSecret() {
        val config = MeshNetworkDraft(
            name = " office ",
            secret = "s3cret",
            peers = "203.0.113.10\n\nudp://[2001:db8::1]:11011",
            address = "10.144.144.5/24",
            forwardSecrecy = false,
        ).config(fixed)!!
        assertEquals(1, config["config_version"]!!.jsonPrimitive.int)
        val network = config["network"]!!.jsonObject
        assertEquals("office", network["name"]!!.jsonPrimitive.content)
        assertEquals("s3cret", network["secret"]!!.jsonPrimitive.content)
        assertEquals("legacy", network["kind"]!!.jsonPrimitive.content)
        assertEquals(false, network["secure_mode"]!!.jsonPrimitive.boolean)
        val node = config["node"]!!.jsonObject
        assertEquals("access", node["role"]!!.jsonPrimitive.content)
        assertEquals("10.144.144.5/24", node["address"]!!.jsonPrimitive.content)
        val peers = config["peers"]!!.jsonArray
        assertEquals(2, peers.size)
        assertEquals(
            JsonObject(
                mapOf(
                    "server" to JsonPrimitive("2001:db8::1"),
                    "port" to JsonPrimitive(11011),
                    "transport" to JsonPrimitive("udp"),
                ),
            ),
            peers[1],
        )

        val managed = draft().config(fixed)!!
        assertEquals("managed", managed["network"]!!.jsonObject["kind"]!!.jsonPrimitive.content)
        assertEquals(true, managed["network"]!!.jsonObject["secure_mode"]!!.jsonPrimitive.boolean)
        assertEquals("10.144.144.5/24", managed["node"]!!.jsonObject["address"]!!.jsonPrimitive.content)
        assertNull(draft(secret = "").config(fixed))
        // Nothing is saved before the shared view has read the fields, or when it found a problem in them.
        assertNull(draft().config(null))
        assertNull(draft(address = "").config(missing))
        assertEquals(MeshNetworkDraft.Problem.AddressPending, draft().problem(null))
    }

    @Test
    fun theSharedPlanDecidesTheAddressAndRangeProblems() {
        for ((code, problem) in listOf(
            "address_missing" to MeshNetworkDraft.Problem.AddressMissing,
            "address" to MeshNetworkDraft.Problem.Address,
            "range" to MeshNetworkDraft.Problem.Range,
            "range_with_address" to MeshNetworkDraft.Problem.RangeWithAddress,
            "auto_needs_standard" to MeshNetworkDraft.Problem.AutoNeedsStandard,
        )) {
            assertEquals(code, problem, draft(address = "").problem(MeshAddressPlan(problem = code)))
        }
    }

    @Test
    fun anAutomaticAddressWritesNoAddressAndTheRangeBesideIt() {
        val auto = MeshAddressPlan(mode = "auto", range = "10.88.0.0/24", autoAddress = true)
        val node = draft(address = "", forwardSecrecy = false).copy(range = "10.88.0.0/24").config(auto)!!["node"]!!.jsonObject
        assertEquals(null, node["address"])
        assertEquals("10.88.0.0/24", node["auto_network"]!!.jsonPrimitive.content)
        val bare = draft(address = "", forwardSecrecy = false).config(MeshAddressPlan(mode = "auto", autoAddress = true))!!
        assertEquals(setOf("role"), bare["node"]!!.jsonObject.keys)
    }

    @Test
    fun theInternalDomainNameSwitchIsSavedAndStartsOn() {
        assertEquals(true, MeshNetworkDraft().dns)
        val on = draft().config(fixed)!!["dns"]!!.jsonObject
        assertEquals(true, on["enabled"]!!.jsonPrimitive.boolean)
        val off = draft().copy(dns = false).config(fixed)!!["dns"]!!.jsonObject
        assertEquals(false, off["enabled"]!!.jsonPrimitive.boolean)
    }
}

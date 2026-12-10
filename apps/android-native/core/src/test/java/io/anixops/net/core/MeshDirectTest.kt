package io.anixops.net.core

import kotlinx.serialization.json.JsonElement
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** `members[].direct` and `self.nat.type` of the status snapshot: the same cases as the Windows and Apple tests. */
class MeshDirectTest {
    private fun json(text: String): JsonElement = Envelope.json.parseToJsonElement(text)

    private fun direct(body: String?): MeshDirect? =
        MeshDirect.read(json(if (body == null) """{"id":"m"}""" else """{"id":"m","direct":$body}"""))

    @Test
    fun readsTheFields() {
        assertEquals(
            MeshDirect("backoff", "punch_failed", 3, "punch"),
            direct("""{"state":"backoff","reason":"punch_failed","failures":3,"method":"punch"}"""),
        )
    }

    @Test
    fun missingOrMalformedDirectReadsAsNull() {
        assertNull(direct(null))
        assertNull(direct("\"connected\""))
        assertNull(direct("{}"))
        assertNull(direct("""{"state":1}"""))
        assertNull(direct("""{"state":""}"""))
        assertNull(MeshDirect.read(null))
    }

    @Test
    fun negativeOrMissingFailuresAreZero() {
        assertEquals(0L, direct("""{"state":"backoff","failures":-2}""")?.failures)
        assertEquals(0L, direct("""{"state":"backoff"}""")?.failures)
    }

    private fun word(body: String): MeshDirect.Word? = direct(body)?.word

    @Test
    fun stateWords() {
        assertEquals(MeshDirect.Word.Connected, word("""{"state":"connected"}"""))
        assertEquals(MeshDirect.Word.ConnectedListener, word("""{"state":"connected","method":"listener"}"""))
        assertEquals(MeshDirect.Word.ConnectedPunch, word("""{"state":"connected","method":"punch"}"""))
        assertEquals(MeshDirect.Word.Connected, word("""{"state":"connected","method":"other"}"""))
        assertEquals(MeshDirect.Word.Trying, word("""{"state":"trying"}"""))
        assertEquals(MeshDirect.Word.Backoff(2), word("""{"state":"backoff","failures":2}"""))
        assertEquals(MeshDirect.Word.BackoffWait, word("""{"state":"backoff","failures":0}"""))
        assertEquals(MeshDirect.Word.BackoffWait, word("""{"state":"backoff"}"""))
        assertEquals(MeshDirect.Word.Disabled, word("""{"state":"disabled"}"""))
        assertEquals(MeshDirect.Word.NotAttempted, word("""{"state":"not_attempted"}"""))
        assertNull(word("""{"state":"something_new"}"""))
    }

    private fun reason(state: String, code: String?): MeshDirect.Reason? {
        val why = if (code != null) ",\"reason\":\"$code\"" else ""
        return direct("{\"state\":\"$state\"$why}")?.shownReason
    }

    @Test
    fun reasonOnlyWhereItIsShown() {
        val expected = mapOf(
            "peer_disable_p2p" to MeshDirect.Reason.PeerDisableP2p,
            "symmetric_nat" to MeshDirect.Reason.SymmetricNat,
            "punch_failed" to MeshDirect.Reason.PunchFailed,
            "no_candidates" to MeshDirect.Reason.NoCandidates,
            "nat_unknown" to MeshDirect.Reason.NatUnknown,
            "on_demand_idle" to MeshDirect.Reason.OnDemandIdle,
        )
        for ((code, reason) in expected) {
            for (state in listOf("backoff", "disabled", "not_attempted")) assertEquals("$state $code", reason, reason(state, code))
            assertNull(reason("connected", code))
            assertNull(reason("trying", code))
        }
        assertEquals(6, MeshDirect.Reason.entries.size)
    }

    @Test
    fun reasonsWithoutASentenceAreLeftOut() {
        for (code in listOf("all_candidates_failed", "rpc_failed", "connection_ended", "unheard_of")) {
            assertNull(code, reason("backoff", code))
        }
        assertNull(reason("backoff", null))
    }

    @Test
    fun findsTheMemberById() {
        val status = json("""{"members":[{"id":"a"},{"id":"b","direct":{"state":"trying"}}]}""")
        assertEquals(MeshDirect.Word.Trying, MeshDirect.read(MeshDirect.member(status, "b"))?.word)
        assertNull(MeshDirect.read(MeshDirect.member(status, "a")))
        assertNull(MeshDirect.member(status, "c"))
        assertNull(MeshDirect.member(json("{}"), "a"))
    }

    @Test
    fun natTypes() {
        for ((type, nat) in mapOf(
            "open" to MeshDirect.Nat.Open,
            "cone" to MeshDirect.Nat.Cone,
            "symmetric" to MeshDirect.Nat.Symmetric,
            "unknown" to MeshDirect.Nat.Unknown,
        )) {
            assertEquals(nat, MeshDirect.nat(json("""{"self":{"nat":{"type":"$type"}}}""")))
        }
        assertNull(MeshDirect.nat(json("""{"self":{"nat":{"type":"full_cone"}}}""")))
        assertNull(MeshDirect.nat(json("""{"self":{"nat":"cone"}}""")))
        assertNull(MeshDirect.nat(json("""{"self":{"id":"me"}}""")))
        assertNull(MeshDirect.nat(json("{}")))
    }
}

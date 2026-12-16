package io.anixops.net.core

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** `view.mesh_bidirectional` as the app reads it (crates/client-view/fixtures/mesh_bidirectional.json), and the grant edits. */
class MeshBidirectionalTest {
    private fun decode(text: String) = Envelope.json.decodeFromString(MeshBidirectional.serializer(), text)

    @Test
    fun decodesAMixedPathByGateway() {
        val view = decode(
            """{"canEdit":true,"canSetWaypoint":true,"bridge":true,
                "rows":[{"id":"p-1","state":"mixed","stateKey":"mesh.path.mixed","tone":"neutral","problem":null,
                  "consequence":null,"untracked":null,"locked":null,
                  "notes":["mesh.path.bidirectional_source","mesh.path.bidirectional_reply","mesh.path.bidirectional_mtu"],
                  "destinations":[{"gateway":"fra-gw","active":3,"fallback":2,"problems":[{"key":"mesh.path.bidirectional_capacity",
                    "member":"fra-gw","count":2,"state":"mesh.path.bidirectional_fallback","consequence":"mesh.path.bidirectional_rejected"}]},
                    {"gateway":null,"active":1,"fallback":0,"problems":[]}]}]}""",
        )
        assertTrue(view.canEdit)
        val row = checkNotNull(view.row("p-1"))
        assertEquals("mesh.path.mixed", row.stateKey)
        assertEquals(3, row.notes.size)
        assertEquals(listOf("fra-gw", null), row.destinations.map { it.gateway })
        val problem = row.destinations.first().problems.single()
        assertEquals(2L, problem.count)
        assertEquals("mesh.path.bidirectional_rejected", problem.consequence)
        assertNull(view.row("p-2"))
    }

    @Test
    fun aRowWithoutAStateIsUnknownNotInEffect() {
        val row = decode("""{"rows":[{"id":"p-1"}]}""").rows.single()
        assertEquals("mesh.path.state_unknown", row.stateKey)
        assertNull(row.consequence)
    }

    @Test
    fun aReasonWithoutASentenceStillHasItsConsequence() {
        val row = decode(
            """{"rows":[{"id":"p-1","destinations":[{"gateway":"fra-gw","active":0,"fallback":1,"problems":
                [{"key":null,"member":null,"count":1,"state":"mesh.path.bidirectional_fallback",
                  "consequence":"mesh.path.bidirectional_default"}]}]}]}""",
        ).rows.single()
        val problem = row.destinations.single().problems.single()
        assertNull(problem.key)
        assertEquals("mesh.path.bidirectional_default", problem.consequence)
    }

    @Test
    fun theSettingIsDrawnOnlyWhereItIsOfferedAndEitherTakenOrExplained() {
        val taken = decode("""{"canSetWaypoint":true,"waypoint":{"offered":true,"canEdit":true,"enabled":false}}""")
        assertTrue(taken.waypointShown)
        val explained = decode("""{"canSetWaypoint":false,"waypoint":{"offered":true,"note":"managed"}}""")
        assertTrue(explained.waypointShown)
        assertEquals("mesh.waypoint.managed", explained.waypoint.sentenceKey)
        assertFalse(decode("""{"canSetWaypoint":false,"waypoint":{"offered":true}}""").waypointShown)
        assertFalse(decode("""{"canSetWaypoint":true,"waypoint":{"offered":false}}""").waypointShown)
        assertFalse(decode("{}").waypointShown)
    }

    @Test
    fun theSwitchNeedsEditingAndNoBlockerUnlessItIsOn() {
        assertTrue(MeshWaypoint(offered = true, canEdit = true).canSwitch)
        assertFalse(MeshWaypoint(offered = true, canEdit = true, blocker = "relay_off").canSwitch)
        assertTrue(MeshWaypoint(offered = true, canEdit = true, enabled = true, blocker = "relay_off").canSwitch)
        assertFalse(MeshWaypoint(offered = true, canEdit = false).canSwitch)
        assertEquals("mesh.waypoint.blocker_relay_off", MeshWaypoint(blocker = "relay_off").sentenceKey)
        assertEquals("mesh.waypoint.note", MeshWaypoint(enabled = true, blocker = "relay_off").sentenceKey)
        assertEquals("mesh.waypoint.not_saved", MeshWaypoint(note = "not_saved", blocker = "relay_off").sentenceKey)
    }

    @Test
    fun theSettingIsTheWholeListByKey() {
        val grants = listOf(
            MeshGrant("key-a", "peer", "10.144.144.1", "fra-gw"),
            MeshGrant("key-b", "subnet", "192.0.2.0/24", null),
        )
        assertEquals(
            Json.parseToJsonElement(
                """{"enabled":true,"grants":[{"member_key":"key-a","to_peer":"10.144.144.1"},
                    {"member_key":"key-b","to_subnet":"192.0.2.0/24"}]}""",
            ),
            MeshWaypointEdit.setting(true, grants),
        )
        assertEquals(Json.parseToJsonElement("""{"enabled":false,"grants":[]}"""), MeshWaypointEdit.setting(false, emptyList()))
    }

    @Test
    fun aGrantNeedsAVerifiedMemberAndATarget() {
        val member = MeshGrantMember("m-1", "fra-gw", "key-a", "10.144.144.1")
        assertEquals(MeshGrant("key-a", "subnet", "192.0.2.0/24", "fra-gw"), MeshWaypointEdit.newGrant(member, " 192.0.2.0/24 "))
        assertEquals("peer", MeshWaypointEdit.newGrant(member, "198.51.100.7")?.kind)
        assertNull(MeshWaypointEdit.newGrant(null, "192.0.2.0/24"))
        assertNull(MeshWaypointEdit.newGrant(member, "  "))
        assertNull(MeshWaypointEdit.newGrant(member.copy(key = null), "192.0.2.0/24"))
        assertNull(MeshWaypointEdit.newGrant(member.copy(key = ""), "192.0.2.0/24"))
    }

    @Test
    fun undoingARemovalPutsTheGrantBackOnceAtItsPlace() {
        val a = MeshGrant("key-a", "subnet", "192.0.2.0/24", "a")
        val b = MeshGrant("key-b", "subnet", "198.51.100.0/24", "b")
        val c = MeshGrant("key-c", "peer", "203.0.113.5", "c")
        assertEquals(listOf(a, b, c), MeshWaypointEdit.withGrantAt(listOf(a, c), b, 1))
        assertEquals(listOf(a, b, c), MeshWaypointEdit.withGrantAt(listOf(a, b, c), b, 1))
        assertEquals(listOf(a, b), MeshWaypointEdit.withGrantAt(listOf(a), b, 9))
        assertEquals(listOf(b, a), MeshWaypointEdit.withGrantAt(listOf(a), b, -3))
    }
}

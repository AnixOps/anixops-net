package io.anixops.net.ui

import io.anixops.net.core.Envelope
import io.anixops.net.core.MeshAcquiring
import io.anixops.net.core.MeshAdvertiser
import io.anixops.net.core.MeshContains
import io.anixops.net.core.MeshCustomPath
import io.anixops.net.core.MeshEntry
import io.anixops.net.core.MeshGroup
import io.anixops.net.core.MeshHostGroup
import io.anixops.net.core.MeshManagedView
import io.anixops.net.core.MeshMemberRow
import io.anixops.net.core.MeshMembers
import io.anixops.net.core.MeshMonitors
import io.anixops.net.core.MeshNamed
import io.anixops.net.core.MeshNetwork
import io.anixops.net.core.MeshNotice
import io.anixops.net.core.MeshPage
import io.anixops.net.core.MeshPaths
import io.anixops.net.core.MeshRegion
import io.anixops.net.core.MeshRegionBasis
import io.anixops.net.core.MeshRegionPanel
import io.anixops.net.core.MeshRegionRequest
import io.anixops.net.core.MeshRegionSuggestion
import io.anixops.net.core.MeshRegionSummary
import io.anixops.net.core.MeshRegionTarget
import io.anixops.net.core.MeshSavedNetwork
import io.anixops.net.core.MeshSelf
import io.anixops.net.core.MeshStatusHead
import io.anixops.net.core.MeshSubnetRow
import io.anixops.net.core.MeshSubnetVm
import io.anixops.net.core.MeshSubnets
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import java.io.File

/**
 * The 组网 page of the screenshots: a joined network with members in two regions, the same made-up network as the
 * iPhone demo (MeshDemo in apps/ios), as the client-view commands answer it.
 */
internal object MeshFixtures {
    /**
     * 受管接入 as the shared samples answer it (crates/client-view/fixtures/mesh_managed.json): [state] is `join` (not
     * enrolled) or what the native protocol switch of the network shows: `off`, `pending`, `active` or `failed`.
     */
    fun managed(state: String): MeshManagedView {
        val file = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "crates/client-view/fixtures/mesh_managed.json") }
            .first { it.isFile }
        val line = "mesh.native.state." + when (state) {
            "off" -> "not_joined"
            "pending" -> "preparing"
            else -> state
        }
        return Envelope.json.parseToJsonElement(file.readText()).jsonArray
            .map { Envelope.json.decodeFromJsonElement(MeshManagedView.serializer(), it.jsonObject.getValue("answer")) }
            .first { view ->
                if (state == "join") {
                    view.visible && view.canJoin && view.control == null
                } else {
                    view.networks.firstOrNull()?.lines?.contains(line) == true
                }
            }
    }

    private val status = Json.parseToJsonElement(
        """{"statusVersion":1,"available":true,"members":[""" +
            """{"id":"m-1","name":"fra-border"},{"id":"m-2","name":"ams-gw"},""" +
            """{"id":"m-3","name":"lon-host"}]}""",
    )

    private val head = MeshStatusHead(
        network = MeshNetwork(id = "office", name = "office", state = "joined", security = "forward_secrecy"),
        own = MeshSelf(
            id = "m-self",
            name = "par-phone",
            address = "10.144.144.5/24",
            domain = "par-phone.eu.mesh.internal",
            region = "eu",
            regionBasis = MeshRegionBasis(border = "fra-border", latencyMs = 12),
        ),
        regions = listOf(MeshRegion("eu", "", local = true), MeshRegion("ap", ""), MeshRegion("cn", "")),
    )

    private val summaryRange = MeshSubnetRow(
        cidr = "10.151.0.0/16",
        display = "10.151.0.0/16",
        kind = "summary",
        region = "ap",
        regionName = "ap",
        advertiser = "fra-border",
        advertisers = listOf(MeshAdvertiser("m-1", "fra-border", inUse = true)),
        path = listOf("fra-border"),
        latencyMs = 231,
        tone = "medium",
    )

    private val members = MeshMembers(
        groupBy = "region",
        total = 5,
        matched = 5,
        groups = listOf(
            MeshGroup(
                key = "eu",
                count = 5,
                matched = 5,
                rows = listOf(
                    MeshMemberRow(
                        id = "m-self",
                        name = "par-phone",
                        isSelf = true,
                        role = "client",
                        region = "eu",
                        address = "10.144.144.5",
                        domain = "par-phone.eu.mesh.internal",
                        regionDomain = "eu.mesh.internal",
                        connection = "self",
                    ),
                    MeshMemberRow(
                        id = "m-2",
                        name = "ams-gw",
                        role = "gateway",
                        region = "eu",
                        address = "10.144.144.2",
                        domain = "ams-gw.eu.mesh.internal",
                        regionDomain = "eu.mesh.internal",
                        connection = "relay",
                        hops = 1,
                        transport = "udp",
                        latencyMs = 24,
                        tone = "fast",
                        contains = MeshContains("subnets", 1),
                    ),
                    MeshMemberRow(
                        id = "m-1",
                        name = "fra-border",
                        role = "border",
                        region = "eu",
                        address = "10.144.144.1",
                        domain = "fra-border.eu.mesh.internal",
                        regionDomain = "eu.mesh.internal",
                        connection = "direct",
                        transport = "udp",
                        latencyMs = 11,
                        tone = "fast",
                    ),
                    MeshMemberRow(
                        id = "m-3",
                        name = "lon-host",
                        role = "host",
                        region = "eu",
                        address = "10.144.144.3",
                        domain = "lon-host.eu.mesh.internal",
                        regionDomain = "eu.mesh.internal",
                        connection = "direct",
                        transport = "tcp",
                        latencyMs = 9,
                        tone = "fast",
                        contains = MeshContains("vms", 2),
                    ),
                    MeshMemberRow(
                        id = "m-5",
                        name = "pve-home",
                        role = "host",
                        region = "eu",
                        address = "10.144.144.6",
                        domain = "pve-home.eu.mesh.internal",
                        regionDomain = "eu.mesh.internal",
                        connection = "direct",
                        transport = "udp",
                        latencyMs = 15,
                        tone = "fast",
                        marks = listOf("external_bridge"),
                    ),
                ),
            ),
            MeshGroup(
                key = "ap",
                count = 0,
                matched = 0,
                open = false,
                summary = MeshRegionSummary(
                    state = "ok",
                    latencyMs = 231,
                    subnets = listOf(summaryRange),
                ),
            ),
            MeshGroup(
                key = "cn",
                count = 0,
                matched = 0,
                open = false,
                summary = MeshRegionSummary(state = "down"),
            ),
        ),
    )

    private val subnets = MeshSubnets(
        rows = listOf(
            MeshSubnetRow(
                cidr = "10.127.3.0/24",
                display = "10.127.3.0/24",
                kind = "host_group",
                region = "eu",
                regionName = "eu",
                advertiser = "lon-host",
                advertisers = listOf(MeshAdvertiser("m-3", "lon-host", inUse = true)),
                hostGroup = MeshHostGroup(gateway = MeshNamed("m-3", "lon-host"), hasBackup = true),
                vms = listOf(
                    MeshSubnetVm("build-1", "build-1.eu.mesh.internal", "10.127.3.11"),
                    MeshSubnetVm("db-1", "db-1.eu.mesh.internal", "10.127.3.12"),
                ),
                path = listOf("lon-host"),
                latencyMs = 11,
                tone = "fast",
            ),
            MeshSubnetRow(
                cidr = "100.101.2.3/32",
                display = "100.101.2.3",
                kind = "external",
                label = "nas",
                region = "eu",
                regionName = "eu",
                advertiser = "pve-home",
                advertisers = listOf(MeshAdvertiser("m-5", "pve-home", inUse = true)),
                bridge = MeshNamed("m-5", "pve-home"),
                path = listOf("pve-home"),
                latencyMs = 17,
                tone = "fast",
            ),
            summaryRange,
            MeshSubnetRow(
                cidr = "192.168.20.0/24",
                region = "eu",
                regionName = "eu",
                advertiser = "ams-gw",
                advertisers = listOf(MeshAdvertiser("m-2", "ams-gw", inUse = true)),
                path = listOf("fra-border", "ams-gw"),
                latencyMs = 26,
                tone = "fast",
            ),
        ),
    )

    private val paths = MeshPaths(
        policy = "latency",
        links = null,
        custom = listOf(
            MeshCustomPath(
                id = "p-1",
                targetKind = "subnet",
                target = "192.168.20.0/24",
                targetLabel = "192.168.20.0/24",
                advertiser = "ams-gw",
                via = listOf("fra-border"),
            ),
        ),
    )

    private val targets = listOf(MeshRegionTarget("ap", "", 214), MeshRegionTarget("cn", ""))

    /** A suggestion to move to 亚太 and no request. */
    private val suggestionRegion = MeshRegionPanel(
        code = "eu",
        name = "",
        basis = MeshRegionBasis(border = "fra-border", latencyMs = 12),
        suggestion = MeshRegionSuggestion("ap", "", currentMedianMs = 180, suggestedMedianMs = 90),
        targets = targets,
        canRequest = true,
        // The made-up network runs as the 0.5 kernel does: it lists the edit commands, so the screenshots keep
        // the path and policy controls.
        canEditPaths = true,
        canSetPolicy = true,
    )

    /** A refused request for 亚太: the reason shows and the request can be made again or withdrawn. */
    private val rejectedRegion = suggestionRegion.copy(
        suggestion = null,
        request = MeshRegionRequest(region = "ap", regionName = "", state = "rejected", rejectReason = "亚太暂不接收新成员。"),
        canWithdraw = true,
    )

    private val linkDown = MeshNotice(id = "mesh.notice.link_down", key = "link_down:cn", values = listOf(JsonPrimitive("cn")))

    private val suggestionNotice = MeshNotice(
        id = "mesh.notice.region_suggestion",
        key = "region_suggestion:ap",
        values = listOf(JsonPrimitive("ap")),
        action = "request_region",
    )

    private val rejectedNotice = MeshNotice(
        id = "mesh.notice.region_rejected",
        key = "region_rejected:ap",
        values = listOf(JsonPrimitive("ap"), JsonPrimitive("亚太暂不接收新成员。")),
        notify = true,
    )

    private val saved = listOf(
        MeshSavedNetwork(name = "office", joined = true, security = "forward_secrecy", peers = 4, address = "10.144.144.5/24"),
    )

    val page = MeshPage(
        status = status,
        head = head,
        entry = MeshEntry(available = true, network = "office", state = "joined", security = "forward_secrecy", online = 5, total = 5),
        members = members,
        subnets = subnets,
        paths = paths,
        notices = listOf(suggestionNotice, linkDown),
        region = suggestionRegion,
    )

    val state = MeshState(page = page, saved = saved)

    /** The same network after the administrator refused the region change request. */
    val rejectedState = MeshState(
        page = page.copy(notices = listOf(rejectedNotice, linkDown), region = rejectedRegion),
        saved = saved,
    )

    private fun monitorRow(id: String) = MeshMemberRow(
        id = id,
        name = "HealthCheckNode",
        role = null,
        connection = "relay",
        hops = 1,
        transport = "tcp",
    )

    /**
     * A short member list with two monitor instances (监测节点): [open] false is the default, folded to its title with
     * the count; true is the list while a search or filter matches them. The members and the count of online ones
     * stay as without the monitors.
     */
    fun monitorState(open: Boolean): MeshState {
        val eu = members.groups.first()
        val few = eu.copy(count = 2, matched = 2, rows = eu.rows.take(2))
        val list = members.copy(
            groups = listOf(few),
            total = 2,
            matched = 2,
            monitors = MeshMonitors(count = 2, matched = 2, open = open, rows = listOf(monitorRow("h1"), monitorRow("h2"))),
        )
        return state.copy(page = page.copy(members = list, notices = emptyList(), region = null))
    }

    /**
     * The same network while this device still waits for its address (nobody shows the range yet): the banner names
     * the reason and offers 网络设置, which needs a network the client may edit.
     */
    val acquiringState = MeshState(
        page = page.copy(
            status = Json.parseToJsonElement(
                """{"statusVersion":1,"available":true,"network":{"id":"office","canEdit":true},"members":[]}""",
            ),
            head = head.copy(own = head.own?.copy(address = null)),
            notices = emptyList(),
            acquiring = MeshAcquiring("mesh.joining.assigning_address", "mesh.acquire.need_range", "network_settings"),
        ),
        saved = saved,
    )
}

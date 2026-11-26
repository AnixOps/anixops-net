package io.anixops.net.ui

import io.anixops.net.core.MeshAdvertiser
import io.anixops.net.core.MeshContains
import io.anixops.net.core.MeshCustomPath
import io.anixops.net.core.MeshEntry
import io.anixops.net.core.MeshGroup
import io.anixops.net.core.MeshGroupLink
import io.anixops.net.core.MeshHostGroup
import io.anixops.net.core.MeshLink
import io.anixops.net.core.MeshMemberRow
import io.anixops.net.core.MeshMembers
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

/**
 * The 组网 page of the screenshots: a joined network with members in two regions, the same made-up network as the
 * iPhone demo (MeshDemo in apps/ios), as the client-view commands answer it.
 */
internal object MeshFixtures {
    private val status = Json.parseToJsonElement(
        """{"statusVersion":1,"available":true,"members":[""" +
            """{"id":"m-1","name":"fra-border"},{"id":"m-2","name":"ams-gw"},""" +
            """{"id":"m-3","name":"lon-host"},{"id":"m-4","name":"tyo-border"}]}""",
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
        regions = listOf(MeshRegion("eu", "欧洲", local = true), MeshRegion("ap", "亚太"), MeshRegion("cn", "中国")),
    )

    private val summaryRange = MeshSubnetRow(
        cidr = "10.151.0.0/16",
        display = "10.151.0.0/16",
        kind = "summary",
        region = "ap",
        regionName = "亚太",
        advertiser = "fra-border",
        advertisers = listOf(MeshAdvertiser("m-1", "fra-border", inUse = true)),
        path = listOf("fra-border"),
        latencyMs = 214,
        tone = "medium",
    )

    private val members = MeshMembers(
        groupBy = "region",
        total = 6,
        matched = 6,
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
                count = 1,
                matched = 1,
                link = MeshGroupLink(latencyMs = 214),
                summary = MeshRegionSummary(
                    state = "ok",
                    exitBorder = MeshNamed("m-1", "fra-border"),
                    latencyMs = 214,
                    loss = 0.012,
                    subnets = listOf(summaryRange),
                ),
                rows = listOf(
                    MeshMemberRow(
                        id = "m-4",
                        name = "tyo-border",
                        role = "border",
                        region = "ap",
                        address = "10.144.146.1",
                        domain = "tyo-border.ap.mesh.internal",
                        regionDomain = "ap.mesh.internal",
                        connection = "cross_region",
                        hops = 1,
                        transport = "udp",
                        latencyMs = 228,
                        tone = "medium",
                        contains = MeshContains("subnets", 1),
                    ),
                ),
            ),
            MeshGroup(
                key = "cn",
                count = 0,
                matched = 0,
                open = false,
                summary = MeshRegionSummary(state = "down", exitBorder = MeshNamed("m-1", "fra-border")),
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
                regionName = "欧洲",
                advertiser = "lon-host",
                advertisers = listOf(MeshAdvertiser("m-3", "lon-host", inUse = true)),
                hostGroup = MeshHostGroup(gateway = MeshNamed("m-3", "lon-host"), backup = MeshNamed("m-2", "ams-gw")),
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
                regionName = "欧洲",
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
                regionName = "欧洲",
                advertiser = "ams-gw",
                advertisers = listOf(MeshAdvertiser("m-2", "ams-gw", inUse = true)),
                path = listOf("fra-border", "ams-gw"),
                latencyMs = 26,
                tone = "fast",
            ),
            MeshSubnetRow(
                cidr = "192.168.30.0/24",
                region = "ap",
                regionName = "亚太",
                advertiser = "tyo-border",
                advertisers = listOf(MeshAdvertiser("m-4", "tyo-border", inUse = true)),
                path = listOf("fra-border", "tyo-border"),
                latencyMs = 231,
                tone = "medium",
            ),
        ),
    )

    private val paths = MeshPaths(
        policy = "latency",
        links = listOf(
            MeshLink(
                from = "eu",
                fromName = "欧洲",
                to = "ap",
                toName = "亚太",
                borders = listOf("fra-border", "tyo-border"),
                latencyMs = 214,
                tone = "medium",
                loss = 0.0,
            ),
        ),
        custom = listOf(
            MeshCustomPath(
                id = "p-1",
                targetKind = "subnet",
                target = "192.168.30.0/24",
                targetLabel = "192.168.30.0/24",
                advertiser = "tyo-border",
                via = listOf("fra-border"),
            ),
        ),
    )

    private val targets = listOf(MeshRegionTarget("ap", "亚太", 214), MeshRegionTarget("cn", "中国"))

    /** A suggestion to move to 亚太 and no request. */
    private val suggestionRegion = MeshRegionPanel(
        code = "eu",
        name = "欧洲",
        basis = MeshRegionBasis(border = "fra-border", latencyMs = 12),
        suggestion = MeshRegionSuggestion("ap", "亚太", currentMedianMs = 180, suggestedMedianMs = 90),
        targets = targets,
        canRequest = true,
    )

    /** A refused request for 亚太: the reason shows and the request can be made again or withdrawn. */
    private val rejectedRegion = suggestionRegion.copy(
        suggestion = null,
        request = MeshRegionRequest(region = "ap", regionName = "亚太", state = "rejected", rejectReason = "该地区暂不接收新成员"),
        canWithdraw = true,
    )

    private val linkDown = MeshNotice(id = "mesh.notice.link_down", key = "link_down:cn", values = listOf(JsonPrimitive("中国")))

    private val suggestionNotice = MeshNotice(
        id = "mesh.notice.region_suggestion",
        key = "region_suggestion:ap",
        values = listOf(JsonPrimitive("亚太")),
        action = "request_region",
    )

    private val rejectedNotice = MeshNotice(
        id = "mesh.notice.region_rejected",
        key = "region_rejected:ap",
        values = listOf(JsonPrimitive("亚太"), JsonPrimitive("该地区暂不接收新成员")),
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
}

package io.anixops.net.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// The 组网 (mesh) answers of the client-view commands `view.mesh_*` (crates/client-view/src/mesh.rs,
// docs/architecture/mesh-client.md). The status snapshot itself stays JSON: it goes to those commands unchanged.

/** `view.mesh_entry`: the overview's 组网 section. */
@Serializable
data class MeshEntry(
    /** False while the engine has no mesh module: the entry is hidden. */
    val available: Boolean = false,
    val network: String? = null,
    /** `joined`, `joining`, `partial`, `not_joined` or `failed`. */
    val state: String = "not_joined",
    /** `forward_secrecy`, `standard` or `none`. */
    val security: String? = null,
    val online: Int = 0,
    val total: Int = 0,
    /** A notice is shown on the mesh page. */
    val attention: Boolean = false,
)

/** `view.mesh_members`: the member list, grouped (N28, N29). */
@Serializable
data class MeshMembers(
    /** `region`, `role` or `none`. */
    val groupBy: String = "none",
    val groups: List<MeshGroup> = emptyList(),
    val total: Int = 0,
    val matched: Int = 0,
    /** The monitor instances (监测节点), listed apart and counted nowhere; null when there is none. */
    val monitors: MeshMonitors? = null,
)

/** `monitors` of `view.mesh_members`: the collapsed 监测节点 group; `count` is all of them, `rows` those matching. */
@Serializable
data class MeshMonitors(
    val count: Int = 0,
    val matched: Int = 0,
    /** Folded unless a search or filter is in force. */
    val open: Boolean = false,
    val rows: List<MeshMemberRow> = emptyList(),
)

@Serializable
data class MeshGroup(
    /** The region code or the role; null when not grouped. */
    val key: String? = null,
    val count: Int = 0,
    val matched: Int = 0,
    /** Shown unfolded: the local region, a group with a problem, or a search or filter. */
    val open: Boolean = true,
    val worst: MeshWorst? = null,
    /** The cross-region link to this region, for another region's summary. */
    val link: MeshGroupLink? = null,
    /** Another region's summary (kernel 0.4); null for the local region and before 0.4. */
    val summary: MeshRegionSummary? = null,
    val rows: List<MeshMemberRow> = emptyList(),
)

@Serializable
data class MeshWorst(
    /** `unreachable` or `fallback`. */
    val state: String,
    val count: Int = 0,
)

/** What another region shows as one row: its state, the exit border, the latency and its summary ranges. */
@Serializable
data class MeshRegionSummary(
    /** `ok`, `detour` or `down`. */
    val state: String = "ok",
    val exitBorder: MeshNamed? = null,
    val via: String? = null,
    val viaName: String? = null,
    val latencyMs: Long? = null,
    /** A fraction (0.012 is 1.2 %); null when not measured. */
    val loss: Double? = null,
    val subnets: List<MeshSubnetRow> = emptyList(),
)

@Serializable
data class MeshNamed(val id: String = "", val name: String = "")

@Serializable
data class MeshGroupLink(
    val latencyMs: Long? = null,
    val via: String? = null,
    val state: String = "ok",
)

@Serializable
data class MeshMemberRow(
    val id: String,
    val name: String = "",
    @SerialName("self") val isSelf: Boolean = false,
    val role: String? = null,
    val region: String? = null,
    val state: String = "online",
    val address: String? = null,
    val domain: String? = null,
    /** The region part of the internal domain name (`eu.mesh.internal`), the row's second line. */
    val regionDomain: String? = null,
    val connection: String = "unreachable",
    val hops: Int = 0,
    val transport: String? = null,
    val latencyMs: Long? = null,
    val tone: String? = null,
    val contains: MeshContains? = null,
    val children: List<MeshChild> = emptyList(),
    /** How many children show before 另 N 项 (N31). */
    val visibleChildren: Int = 0,
    val open: Boolean = false,
    /** `duplicate`, `unmanaged`, `external_bridge`, `fallback`, `first_hop_only`. */
    val marks: List<String> = emptyList(),
    /** Another member in this network's region has the same name (`duplicateOf`). */
    val duplicateInRegion: Boolean = false,
    val duplicateInNetwork: Boolean = false,
    val duplicateAcrossRegions: Boolean = false,
    /** Other networks that answer the same name (display names); only given when there are some. */
    val duplicateNetworks: List<String> = emptyList(),
)

@Serializable
data class MeshContains(
    /** `subnets` or `vms`. */
    val noun: String,
    val count: Int = 0,
)

@Serializable
data class MeshChild(
    /** `subnet`, `device` or `vm`. */
    val kind: String,
    val name: String = "",
    val address: String? = null,
    val domain: String? = null,
    /** The search matched this child. */
    val match: Boolean = false,
)

/** `view.mesh_subnets`. */
@Serializable
data class MeshSubnets(
    val rows: List<MeshSubnetRow> = emptyList(),
    /** Public networks refused, not listed. */
    val refused: Int = 0,
)

@Serializable
data class MeshSubnetRow(
    val cidr: String,
    /** The address as shown: an external one-address network without its prefix (kernel 0.4); else [cidr]. */
    val display: String? = null,
    /** `lan`, `host_group`, `external` or `summary`; `lan` before kernel 0.4. */
    val kind: String = "lan",
    /** The panel's name for the subnet (an external network's). */
    val label: String? = null,
    val hostGroup: MeshHostGroup? = null,
    /** The member an external network is imported through. */
    val bridge: MeshNamed? = null,
    val vms: List<MeshSubnetVm> = emptyList(),
    val region: String? = null,
    val regionName: String? = null,
    /** The advertiser in use. */
    val advertiser: String? = null,
    val advertisers: List<MeshAdvertiser> = emptyList(),
    /** Member names, hop by hop. */
    val path: List<String> = emptyList(),
    val latencyMs: Long? = null,
    val tone: String? = null,
    /** `ok`, `unreachable` or `refused`. */
    val state: String = "ok",
    /** `local` or `mesh`. */
    val route: String = "mesh",
    val overlaps: List<String> = emptyList(),
    /** `multi_source`, `overlap`, `local_overlap`, `refused`. */
    val marks: List<String> = emptyList(),
)

@Serializable
data class MeshHostGroup(val gateway: MeshNamed? = null, val hasBackup: Boolean = false)

@Serializable
data class MeshSubnetVm(val name: String = "", val domain: String? = null, val address: String? = null)

@Serializable
data class MeshAdvertiser(val id: String, val name: String = "", val inUse: Boolean = false)

/** `view.mesh_paths`: default routing, cross-region links (kernel 0.4) and custom paths (kernel 0.5). */
@Serializable
data class MeshPaths(
    /** `latency` or `hops`. */
    val policy: String = "latency",
    /** Null before kernel 0.4: the section is not shown. */
    val links: List<MeshLink>? = null,
    /** Null before kernel 0.5: the section is not shown. */
    val custom: List<MeshCustomPath>? = null,
    /** `network.deviceManaged` (missing is false): device configuration owns the policy and the custom paths, so they are shown read-only. */
    val deviceManaged: Boolean = false,
    /** `notSaved` (missing is false): the network runs from the user's own profile and is not saved here, so an edit would not last and the page is read-only too. */
    val notSaved: Boolean = false,
) {
    /** Device configuration or the profile owns the policy and the custom paths: shown, not changed. */
    val readOnly: Boolean get() = deviceManaged || notSaved
}

@Serializable
data class MeshLink(
    val from: String,
    val fromName: String = "",
    val to: String,
    val toName: String = "",
    val via: String? = null,
    val viaName: String? = null,
    val borders: List<String> = emptyList(),
    val latencyMs: Long? = null,
    val tone: String? = null,
    val loss: Double? = null,
    /** `ok`, `detour` or `down`. */
    val state: String = "ok",
)

@Serializable
data class MeshCustomPath(
    val id: String,
    /** `member` or `subnet`. */
    val targetKind: String,
    val target: String,
    val targetLabel: String = "",
    val advertiser: String? = null,
    val via: List<String> = emptyList(),
    /** `active`, `pending` (the path's nodes are being asked whether they forward on it), `fallback` or `first_hop_only`. */
    val state: String = "active",
    /** Why a path fell back: `unreachable`, `unsupported`, `not_relay`, `hop_limit`, `no_echo` or `pending_timeout` (mesh-status.md); on `fallback` and `first_hop_only`. */
    val reason: String? = null,
    val unreachable: String? = null,
)

/** One entry of `view.mesh_notices`, in the order of docs/mesh-ui.md 提示. */
@Serializable
data class MeshNotice(
    /** `mesh.notice.*`: the text's key. */
    val id: String,
    /** Stable while the same thing is wrong: a dismissed notice stays dismissed until it changes. */
    val key: String,
    /** The values the text names, in order (names, a percentage, a port). */
    val values: List<JsonElement> = emptyList(),
    /** `network_settings`, `take_over`, `request_region` or null. */
    val action: String? = null,
    /** Also sent once as a system notification. */
    val notify: Boolean = false,
)

/** `view.mesh_region`: the region panel (kernel 0.4 fields are absent before it). */
@Serializable
data class MeshRegionPanel(
    val code: String? = null,
    val name: String? = null,
    val basis: MeshRegionBasis? = null,
    /** `auto`, `pinned`, `pending` or `other`. */
    val state: String = "auto",
    val request: MeshRegionRequest? = null,
    val suggestion: MeshRegionSuggestion? = null,
    val targets: List<MeshRegionTarget> = emptyList(),
    val canRequest: Boolean = false,
    val canWithdraw: Boolean = false,
    /**
     * True only when the engine lists the command behind them in `capabilities.mesh_commands`
     * (`mesh_set_paths`, `mesh_set_policy`, `mesh_set_relay`, `mesh_set_host_mode`, `mesh_advertise` with
     * `mesh_withdraw`). Kernel 0.4 has no such list: the paths and the policy are then read-only.
     */
    val canEditPaths: Boolean = false,
    val canSetPolicy: Boolean = false,
    val canSetRelay: Boolean = false,
    val canSetHostMode: Boolean = false,
    val canAdvertise: Boolean = false,
    val backbone: MeshBackbone? = null,
)

@Serializable
data class MeshRegionRequest(
    val id: JsonElement? = null,
    val region: String = "",
    val regionName: String = "",
    /** `pending` or `rejected`. */
    val state: String = "pending",
    val reason: String? = null,
    val rejectReason: String? = null,
)

@Serializable
data class MeshRegionSuggestion(
    val region: String = "",
    val regionName: String = "",
    val currentMedianMs: Long? = null,
    val suggestedMedianMs: Long? = null,
)

@Serializable
data class MeshRegionTarget(val code: String, val name: String = "", val latencyMs: Long? = null)

/** The kernel's backbone state of a border node; never shown on Android (an access endpoint). */
@Serializable
data class MeshBackbone(
    val state: String = "ok",
    val linksUp: Int = 0,
    val linksTotal: Int = 0,
)

/** The parts of the status snapshot the page shows as they are: the network and this device. */
@Serializable
data class MeshStatusHead(
    val network: MeshNetwork? = null,
    @SerialName("self") val own: MeshSelf? = null,
    val regions: List<MeshRegion> = emptyList(),
) {
    fun regionName(code: String?): String? = code?.let { wanted -> regions.firstOrNull { it.code == wanted }?.name?.takeIf { it.isNotEmpty() } ?: wanted }
}

@Serializable
data class MeshNetwork(
    val id: String = "",
    val name: String? = null,
    val state: String = "not_joined",
    val security: String? = null,
    val joining: MeshJoining? = null,
    val routingPolicy: String = "latency",
)

@Serializable
data class MeshJoining(
    /** `connecting`, `assigning_address` or `measuring_regions`. */
    val stage: String? = null,
    val peersConnected: Int? = null,
)

@Serializable
data class MeshSelf(
    val id: String = "",
    val name: String = "",
    val address: String? = null,
    val domain: String? = null,
    val region: String? = null,
    val regionBasis: MeshRegionBasis? = null,
    /** `auto`, `pinned` or `pending`. */
    val regionState: String = "auto",
)

@Serializable
data class MeshRegionBasis(val border: String? = null, val latencyMs: Long? = null, val kind: String? = null)

@Serializable
data class MeshRegion(val code: String, val name: String = "", val local: Boolean = false)

/** What the mesh page reads in one go: the snapshot (for the commands that take it) and the answers. */
data class MeshPage(
    val status: JsonElement,
    val head: MeshStatusHead,
    val entry: MeshEntry,
    val members: MeshMembers,
    val subnets: MeshSubnets,
    val paths: MeshPaths,
    val notices: List<MeshNotice>,
    /** The region panel; null before kernel 0.4 (or when the answer is not there). */
    val region: MeshRegionPanel? = null,
    /** The 「正在取得虚拟地址」 banner; null once the device has an address. */
    val acquiring: MeshAcquiring? = null,
    /** `view.mesh_bidirectional`: the 「双向」 paths and the waypoint setting; null from a core without it. */
    val bidirectional: MeshBidirectional? = null,
    /** This device's NAT type from `view.mesh_direct`; null where the row is left out. */
    val nat: String? = null,
    /** The 「直连」 state of each member that has one (`view.mesh_direct`), by member id. */
    val directs: Map<String, MeshDirectState> = emptyMap(),
) {
    private val networkFields: JsonObject?
        get() = (status as? JsonObject)?.get("network") as? JsonObject

    /** Only the client's explicit authorization permits editing this network. */
    val editableNetworkId: String?
        get() = head.network?.id?.takeIf { it.isNotEmpty() && networkFields?.get("canEdit") == JsonPrimitive(true) }

    val networkEditRefusal: String?
        get() = (networkFields?.get("editRefusal") as? JsonPrimitive)?.takeIf { it.isString }?.content
}

/** Why a mesh command did not take effect: a failure code of docs/architecture/mesh-client.md, or `other`. */
data class MeshRefusal(val code: String, val detail: String? = null)

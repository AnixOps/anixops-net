package io.anixops.net.core

import kotlinx.serialization.Serializable

/**
 * `view.mesh_direct`: how this device reaches a member (`direct`) and this device's NAT (`nat`). The shared layer
 * decides the state, the failure count, the reason and the NAT type (docs/mesh-ui.md, 直连与中转, 共用层判定); the app
 * only chooses the words for them.
 */
@Serializable
data class MeshDirectView(
    /** Null where the 「直连」 and 「原因」 rows are left out. */
    val direct: MeshDirectState? = null,
    /** `open`, `cone`, `symmetric` or `unknown`; null where the 「NAT 类型」 row is left out. */
    val nat: String? = null,
)

@Serializable
data class MeshDirectState(
    /**
     * `connected`, `connected_listener`, `connected_punch`, `trying`, `backoff`, `backoff_wait`, `disabled` or
     * `not_attempted`.
     */
    val state: String,
    /** Failures in a row, at least 1; only given for `backoff`. */
    val failures: Long = 0,
    /**
     * `peer_disable_p2p`, `symmetric_nat`, `punch_failed`, `no_candidates`, `nat_unknown` or `on_demand_idle`; null
     * where the 「原因」 row is left out.
     */
    val reason: String? = null,
)

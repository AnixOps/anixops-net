package io.anixops.net.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import io.anixops.net.R
import io.anixops.net.core.MeshDirectState

/** The words for a `view.mesh_direct` state (`mesh.direct.<state>`); null for one this version has no sentence for. */
@Composable
internal fun directText(direct: MeshDirectState): String? = when (direct.state) {
    "connected" -> stringResource(R.string.mesh_direct_connected)
    "connected_listener" -> stringResource(R.string.mesh_direct_connected_listener)
    "connected_punch" -> stringResource(R.string.mesh_direct_connected_punch)
    "trying" -> stringResource(R.string.mesh_direct_trying)
    "backoff" -> stringResource(R.string.mesh_direct_backoff, direct.failures)
    "backoff_wait" -> stringResource(R.string.mesh_direct_backoff_wait)
    "disabled" -> stringResource(R.string.mesh_direct_disabled)
    "not_attempted" -> stringResource(R.string.mesh_direct_not_attempted)
    else -> null
}

/** The words for a `view.mesh_direct` reason (`mesh.direct.reason.<reason>`). */
@Composable
internal fun directReasonText(reason: String?): String? = when (reason) {
    "peer_disable_p2p" -> stringResource(R.string.mesh_direct_reason_peer_disable_p2p)
    "symmetric_nat" -> stringResource(R.string.mesh_direct_reason_symmetric_nat)
    "punch_failed" -> stringResource(R.string.mesh_direct_reason_punch_failed)
    "no_candidates" -> stringResource(R.string.mesh_direct_reason_no_candidates)
    "nat_unknown" -> stringResource(R.string.mesh_direct_reason_nat_unknown)
    "on_demand_idle" -> stringResource(R.string.mesh_direct_reason_on_demand_idle)
    else -> null
}

/** The words for a `view.mesh_direct` NAT type (`mesh.nat.<nat>`). */
@Composable
internal fun natText(nat: String?): String? = when (nat) {
    "open" -> stringResource(R.string.mesh_nat_open)
    "cone" -> stringResource(R.string.mesh_nat_cone)
    "symmetric" -> stringResource(R.string.mesh_nat_symmetric)
    "unknown" -> stringResource(R.string.mesh_nat_unknown)
    else -> null
}

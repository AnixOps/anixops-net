package io.anixops.net.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.anixops.net.core.Core
import io.anixops.net.core.CoreException
import io.anixops.net.core.MeshAddressPlan
import io.anixops.net.core.MeshNetworkDraft
import io.anixops.net.core.MeshGrant
import io.anixops.net.core.MeshManagedView
import io.anixops.net.core.MeshNetworkReview
import io.anixops.net.core.MeshPage
import io.anixops.net.core.MeshRefusal
import io.anixops.net.core.MeshRouting
import io.anixops.net.core.MeshSavedNetwork
import io.anixops.net.core.MeshWaypointEdit
import io.anixops.net.core.enrollMeshDevice
import io.anixops.net.core.leaveMeshDevice
import io.anixops.net.core.meshManaged
import io.anixops.net.core.resetMeshDevice
import io.anixops.net.core.setMeshNative
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray

/**
 * The 组网 (mesh) entry and page: the engine's status as the shared views show it, and how the member list is
 * grouped, filtered, sorted and searched. [page] is null while the engine is not running or has no mesh module; the
 * entry is then hidden (docs/mesh-ui.md, 入口与导航).
 */
data class MeshState(
    val page: MeshPage? = null,
    /** `region`, `role` or `none`. */
    val groupBy: String = "region",
    /** `all`, `online`, `unreachable`, `gateway`, `host`, `border` or `custom_path`. */
    val filter: String = "all",
    /** `name`, `latency` or `address`. */
    val sort: String = "name",
    val query: String = "",
    /** Why the last join, leave or route change did not take effect. */
    val refusal: MeshRefusal? = null,
    val busy: Boolean = false,
    /** The networks saved on this device, without secrets. */
    val saved: List<MeshSavedNetwork> = emptyList(),
    /** The custom paths before the last removal, for 撤销 (T0); null when there is nothing to undo. */
    val removedPaths: JsonArray? = null,
    val edit: MeshNetworkEdit? = null,
    /** What the shared view read out of the 添加网络 form's address and range; null until it answered. */
    val addPlan: MeshAddPlan? = null,
    /** The last grant removed from the waypoint setting and where it was, for 撤销 (T0); gone after 8 seconds. */
    val removedGrant: RemovedGrant? = null,
    /** 受管接入; null where its entry is hidden. */
    val managed: MeshManagedView? = null,
    /** The code of why the last 受管接入 command was refused. */
    val managedRefusal: String? = null,
)

/** The answer of `view.address_plan` with the fields it was asked about, so a stale answer is never taken for the form. */
data class MeshAddPlan(val address: String, val range: String, val standard: Boolean?, val plan: MeshAddressPlan) {
    fun matches(draft: MeshNetworkDraft): Boolean =
        draft.address == address && draft.range == range && draft.forwardSecrecy?.not() == standard
}

/** A grant taken out of the waypoint setting: the grant and its place in the list. */
data class RemovedGrant(val grant: MeshGrant, val place: Int)

data class MeshNetworkEdit(
    val network: String,
    val initial: MeshNetworkDraft? = null,
    val draft: MeshNetworkDraft? = initial,
    val review: MeshNetworkReview? = null,
    val loading: Boolean = true,
    val saving: Boolean = false,
    val progress: Boolean = false,
    val slow: Boolean = false,
    val refusal: MeshRefusal? = null,
    val targetRefusal: MeshRefusal? = null,
    /** Whether the latest page shows this network as editable. */
    val targetAvailable: Boolean = true,
) {
    val pending: Boolean get() = loading || saving
    val canSave: Boolean
        get() = !pending && targetAvailable && targetRefusal == null && draft != null &&
            review?.changed == true && review.problem(draft) == null
}

/** What the mesh entry and page can ask for. */
data class MeshActions(
    val setJoined: (Boolean) -> Unit = {},
    val setGroupBy: (String) -> Unit = {},
    val setFilter: (String) -> Unit = {},
    val setSort: (String) -> Unit = {},
    val setQuery: (String) -> Unit = {},
    val setSubnetRoute: (cidr: String, route: String) -> Unit = { _, _ -> },
    val dismissRefusal: () -> Unit = {},
    /** Saves the 添加网络 form and joins the network; the answer comes back as [MeshState.refusal]. */
    val addNetwork: (MeshNetworkDraft) -> Unit = {},
    /** Asks the shared view to read the 添加网络 form's address and range; the answer is [MeshState.addPlan]. */
    val planAddress: (MeshNetworkDraft) -> Unit = {},
    /** Removes the network the page shows, after the name was confirmed. */
    val removeNetwork: () -> Unit = {},
    /** The default path policy: `latency` or `hops`. */
    val setPolicy: (String) -> Unit = {},
    /** Removes a custom path, by id; [undoPathRemoval] puts the list back. */
    val removePath: (String) -> Unit = {},
    val undoPathRemoval: () -> Unit = {},
    /** Adds a custom path; false when a member on it has no virtual address. */
    val addPath: (MeshRouting.Draft) -> Boolean = { false },
    /** Asks to change this device's region (kernel 0.4); a refusal comes back as [MeshState.refusal]. */
    val requestRegion: (region: String, reason: String?) -> Unit = { _, _ -> },
    val withdrawRegionRequest: () -> Unit = {},
    /** Whether a subnet holds an external network behind a bridge, for the note of the add path form. */
    val behindBridge: suspend (String) -> Boolean = { false },
    /** The waypoint setting 「作为双向途经点」: the switch, a grant added, a grant removed (by place), and the removal undone. */
    val setWaypoint: (Boolean) -> Unit = {},
    val addGrant: (MeshGrant) -> Unit = {},
    val removeGrant: (Int) -> Unit = {},
    val undoGrantRemoval: () -> Unit = {},
    val openNetworkEdit: (String) -> Unit = {},
    val updateNetworkEdit: (MeshNetworkDraft) -> Unit = {},
    val saveNetworkEdit: () -> Unit = {},
    val closeNetworkEdit: () -> Unit = {},
    /** 受管接入: its poll loop, join with a credential, leave, reset, and the native protocol switch of a network. */
    val pollManaged: suspend () -> Unit = {},
    val enrollManaged: (control: String, credential: String) -> Unit = { _, _ -> },
    val leaveManaged: () -> Unit = {},
    val resetManaged: () -> Unit = {},
    val setNative: (network: String, on: Boolean) -> Unit = { _, _ -> },
)

class MeshViewModel(private val core: Core) : ViewModel() {
    private val _state = MutableStateFlow(MeshState())
    val state: StateFlow<MeshState> = _state.asStateFlow()
    private var reviewJob: Job? = null
    private var planJob: Job? = null
    private var removedJob: Job? = null

    /** Reads the status every [POLL_MILLIS] (2 s in the foreground) until cancelled. */
    suspend fun poll() {
        while (true) {
            refresh()
            delay(POLL_MILLIS)
        }
    }

    /** Reads 受管接入 every [POLL_MILLIS] until cancelled; the mesh page runs it while it shows. */
    suspend fun pollManaged() {
        while (true) {
            refreshManaged()
            delay(POLL_MILLIS)
        }
    }

    suspend fun refreshManaged() {
        val managed = core.meshManaged()
        _state.update { it.copy(managed = managed) }
    }

    fun enrollManaged(control: String, credential: String) = managedCommand { core.enrollMeshDevice(control, credential) }

    fun leaveManaged() = managedCommand { core.leaveMeshDevice() }

    fun resetManaged() = managedCommand { core.resetMeshDevice() }

    fun setNative(network: String, on: Boolean) = managedCommand { core.setMeshNative(network, on) }

    private fun managedCommand(command: suspend () -> String?) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, managedRefusal = null) }
        viewModelScope.launch {
            val refusal = command()
            _state.update { it.copy(managedRefusal = refusal, busy = false) }
            refreshManaged()
            refresh()
        }
    }

    fun setJoined(joined: Boolean) {
        val network = networkId() ?: return
        perform { core.setMeshJoined(network, joined) }
    }

    fun planAddress(draft: MeshNetworkDraft) {
        planJob?.cancel()
        planJob = viewModelScope.launch {
            val standard = draft.forwardSecrecy?.not()
            val plan = try {
                core.meshAddressPlan(draft.address, draft.range, standard)
            } catch (error: CoreException) {
                // Say why 加入 is disabled; the next change of the fields asks again.
                MeshAddressPlan(problem = MeshNetworkDraft.Problem.UNREADABLE)
            }
            ensureActive()
            _state.update { it.copy(addPlan = MeshAddPlan(draft.address, draft.range, standard, plan)) }
        }
    }

    fun addNetwork(draft: MeshNetworkDraft) {
        val plan = _state.value.addPlan?.takeIf { it.matches(draft) }?.plan
        val config = draft.config(plan) ?: return
        perform { core.saveMeshNetwork(config) }
    }

    fun openNetworkEdit(network: String) {
        val current = _state.value
        if (current.busy || current.edit?.draft != null || current.page?.editableNetworkId != network) return
        _state.update { it.copy(busy = true, edit = MeshNetworkEdit(network)) }
        viewModelScope.launch {
            val result = withEditProgress {
                try {
                    val initial = core.meshNetworkForm(network)
                    val loaded = MeshNetworkEdit(network, initial, loading = false)
                    reviewEdit(loaded, initial, initial)
                } catch (error: CoreException) {
                    MeshNetworkEdit(network, loading = false, refusal = MeshRefusal(error.code ?: "edit_load_failed"))
                }
            }
            _state.update {
                it.copy(
                    busy = false,
                    edit = it.edit?.let { pending ->
                        val refusal = pending.targetRefusal
                        if (refusal == null) {
                            result.copy(targetAvailable = pending.targetAvailable)
                        } else {
                            MeshNetworkEdit(network, loading = false, refusal = refusal, targetAvailable = pending.targetAvailable)
                        }
                    },
                )
            }
        }
    }

    fun updateNetworkEdit(draft: MeshNetworkDraft) {
        val edit = _state.value.edit ?: return
        val initial = edit.initial ?: return
        if (edit.pending || draft.name != edit.network) return
        reviewJob?.cancel()
        updateEdit { it.copy(draft = draft, review = null, refusal = null) }
        reviewJob = viewModelScope.launch {
            val checked = reviewEdit(edit, draft, initial)
            ensureActive()
            updateEdit { it.copy(review = checked.review, refusal = checked.refusal) }
        }
    }

    private suspend fun reviewEdit(edit: MeshNetworkEdit, draft: MeshNetworkDraft, initial: MeshNetworkDraft): MeshNetworkEdit =
        try {
            edit.copy(review = core.reviewMeshNetworkDraft(draft, initial), refusal = null)
        } catch (error: CoreException) {
            edit.copy(review = null, refusal = MeshRefusal("edit_review_failed"))
        }

    fun saveNetworkEdit() {
        val current = _state.value
        val edit = current.edit ?: return
        val initial = edit.initial ?: return
        val draft = edit.draft ?: return
        if (current.busy || !edit.canSave || current.page?.editableNetworkId != edit.network) return
        _state.update { it.copy(busy = true, edit = edit.copy(saving = true, refusal = null)) }
        viewModelScope.launch {
            val refusal = withEditProgress { core.editMeshNetwork(draft, initial) }
            _state.update {
                it.copy(
                    busy = false,
                    edit = refusal?.let { reason ->
                        it.edit?.copy(saving = false, progress = false, slow = false, refusal = reason)
                    },
                )
            }
            refresh()
        }
    }

    fun closeNetworkEdit() {
        if (_state.value.edit?.pending == true) return
        reviewJob?.cancel()
        _state.update { it.copy(edit = null) }
    }

    fun removeNetwork() {
        val network = networkId() ?: return
        perform { core.removeMeshNetwork(network) }
    }

    fun setSubnetRoute(cidr: String, route: String) {
        val network = networkId() ?: return
        perform { core.setMeshSubnetRoute(network, cidr, route) }
    }

    fun setPolicy(policy: String) {
        val network = networkId() ?: return
        perform { core.setMeshPolicy(network, policy) }
    }

    fun removePath(id: String) {
        val network = networkId() ?: return
        val status = _state.value.page?.status
        val before = MeshRouting.paths(status) ?: return
        val after = MeshRouting.paths(status, remove = id) ?: return
        perform {
            core.setMeshPaths(network, after).also { refusal ->
                _state.update { it.copy(removedPaths = if (refusal == null) before else null) }
            }
        }
    }

    fun undoPathRemoval() {
        val network = networkId() ?: return
        val paths = _state.value.removedPaths ?: return
        _state.update { it.copy(removedPaths = null) }
        perform { core.setMeshPaths(network, paths) }
    }

    fun addPath(draft: MeshRouting.Draft): Boolean {
        val network = networkId() ?: return false
        val paths = MeshRouting.paths(_state.value.page?.status, add = draft) ?: return false
        _state.update { it.copy(removedPaths = null) }
        perform { core.setMeshPaths(network, paths) }
        return true
    }

    fun requestRegion(region: String, reason: String?) {
        val network = networkId() ?: return
        perform { core.requestMeshRegion(network, region, reason) }
    }

    fun withdrawRegionRequest() {
        val network = networkId() ?: return
        perform {
            core.withdrawMeshRegionRequest(network)?.let { if (it.code == "not_found") it.copy(code = WITHDRAW_NOT_FOUND) else it }
        }
    }

    suspend fun behindBridge(target: String): Boolean {
        val status = _state.value.page?.status ?: return false
        return core.meshBehindBridge(status, target)
    }

    fun setWaypoint(enabled: Boolean) {
        val grants = _state.value.page?.bidirectional?.waypoint?.grants ?: return
        sendWaypoint(enabled, grants)
    }

    fun addGrant(grant: MeshGrant) {
        val waypoint = _state.value.page?.bidirectional?.waypoint ?: return
        _state.update { it.copy(removedGrant = null) }
        sendWaypoint(waypoint.enabled, waypoint.grants + grant)
    }

    fun removeGrant(place: Int) {
        val waypoint = _state.value.page?.bidirectional?.waypoint ?: return
        val grant = waypoint.grants.getOrNull(place) ?: return
        val rest = waypoint.grants.filterIndexed { index, _ -> index != place }
        sendWaypoint(waypoint.enabled, rest) { refusal ->
            if (refusal == null) showRemoved(RemovedGrant(grant, place))
        }
    }

    fun undoGrantRemoval() {
        val waypoint = _state.value.page?.bidirectional?.waypoint ?: return
        val taken = _state.value.removedGrant ?: return
        removedJob?.cancel()
        _state.update { it.copy(removedGrant = null) }
        sendWaypoint(waypoint.enabled, MeshWaypointEdit.withGrantAt(waypoint.grants, taken.grant, taken.place))
    }

    private fun showRemoved(removed: RemovedGrant) {
        removedJob?.cancel()
        _state.update { it.copy(removedGrant = removed) }
        removedJob = viewModelScope.launch {
            delay(REMOVED_MILLIS)
            _state.update { it.copy(removedGrant = null) }
        }
    }

    private fun sendWaypoint(enabled: Boolean, grants: List<MeshGrant>, done: (MeshRefusal?) -> Unit = {}) {
        val network = networkId() ?: return
        perform {
            core.setMeshWaypoint(network, MeshWaypointEdit.setting(enabled, grants)).also(done)
        }
    }

    fun setGroupBy(value: String) = reread { it.copy(groupBy = value) }

    fun setFilter(value: String) = reread { it.copy(filter = value) }

    fun setSort(value: String) = reread { it.copy(sort = value) }

    fun setQuery(value: String) = reread { it.copy(query = value) }

    fun dismissRefusal() = _state.update { it.copy(refusal = null) }

    private suspend fun refresh() {
        val current = _state.value
        // An answer the app cannot read hides the entry, as an engine without the mesh module does.
        val page = try {
            core.meshPage(current.groupBy, current.filter, current.sort, current.query)
        } catch (error: CoreException) {
            null
        }
        val saved = try {
            core.meshNetworks()
        } catch (error: CoreException) {
            _state.value.saved
        }
        _state.update {
            it.copy(
                page = page,
                saved = saved,
                edit = it.edit?.let { edit ->
                    edit.copy(
                        targetAvailable = page?.editableNetworkId == edit.network,
                        targetRefusal = edit.targetRefusal ?: page?.editTargetRefusal(edit.network),
                    )
                },
            )
        }
    }

    private fun MeshPage.editTargetRefusal(network: String): MeshRefusal? = when {
        head.network?.id != network -> MeshRefusal("edit_switched")
        editableNetworkId != network -> MeshRefusal(networkEditRefusal ?: "not_allowed")
        else -> null
    }

    private fun updateEdit(change: (MeshNetworkEdit) -> MeshNetworkEdit) =
        _state.update { it.copy(edit = it.edit?.let(change)) }

    private suspend fun <T> withEditProgress(request: suspend () -> T): T = coroutineScope {
        var shown = false
        val indicator = launch {
            delay(300)
            shown = true
            updateEdit { it.copy(progress = true) }
            delay(400)
        }
        val explanation = launch {
            delay(2_000)
            updateEdit { it.copy(slow = true) }
        }
        try {
            request().also { if (shown) indicator.join() }
        } finally {
            indicator.cancel()
            explanation.cancel()
        }
    }

    private fun networkId(): String? = _state.value.page?.head?.network?.id

    private fun reread(change: (MeshState) -> MeshState) {
        _state.update(change)
        viewModelScope.launch { refresh() }
    }

    private fun perform(command: suspend () -> MeshRefusal?) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            val refusal = command()
            _state.update { it.copy(refusal = refusal, busy = false) }
            refresh()
        }
    }

    companion object {
        const val POLL_MILLIS = 2_000L

        /** How long the notice of a removed grant stays (D8). */
        const val REMOVED_MILLIS = 8_000L
    }
}

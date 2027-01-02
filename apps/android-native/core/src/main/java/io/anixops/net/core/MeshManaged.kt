package io.anixops.net.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull

/** 受管接入 as the shared view answers it (`view.mesh_managed`): ids and text keys only. */
@Serializable
data class MeshManagedView(
    val visible: Boolean = false,
    val status: String? = null,
    val failure: String? = null,
    val notices: List<String> = emptyList(),
    val control: String? = null,
    val canJoin: Boolean = false,
    val canLeave: Boolean = false,
    val canReset: Boolean = false,
    val networks: List<MeshManagedNetwork> = emptyList(),
)

/** One managed network with its native protocol switch; [confirm] is set when turning it off is asked about first. */
@Serializable
data class MeshManagedNetwork(
    val id: String,
    val checked: Boolean = false,
    val available: Boolean = false,
    val confirm: String? = null,
    val lines: List<String> = emptyList(),
    val peers: List<MeshManagedPeer> = emptyList(),
)

@Serializable
data class MeshManagedPeer(val address: String, val path: String)

/** What 受管接入 shows, or null where its entry is hidden: on any error, and without the capability. */
suspend fun Core.meshManaged(): MeshManagedView? = try {
    val device = raw("mesh_device")
    val native: JsonElement = try {
        raw("mesh_native")
    } catch (error: CoreException) {
        JsonNull
    }
    call("view.mesh_managed", MeshManagedView.serializer(), JsonObject(mapOf("device" to device, "native" to native)))
        .takeIf { it.visible }
} catch (error: CoreException) {
    null
}

/** Sends `mesh_device_*` or `set_mesh_native`; the code of why it was refused, or null. Nothing typed is kept. */
private suspend fun Core.meshDeviceCommand(command: String, arguments: Map<String, JsonElement> = emptyMap()): String? = try {
    val answer = raw(command, JsonObject(arguments)) as? JsonObject
    val refused = (answer?.get("ok") as? JsonPrimitive)?.booleanOrNull == false
    val code = ((answer?.get("error") as? JsonObject)?.get("code") as? JsonPrimitive)?.contentOrNull
    if (refused) code ?: "other" else null
} catch (error: CoreException) {
    "other"
}

suspend fun Core.enrollMeshDevice(control: String, credential: String): String? = meshDeviceCommand(
    "mesh_device_enroll",
    mapOf("control" to JsonPrimitive(control.trim()), "credential" to JsonPrimitive(credential.trim())),
)

suspend fun Core.leaveMeshDevice(): String? = meshDeviceCommand("mesh_device_leave")

suspend fun Core.resetMeshDevice(): String? = meshDeviceCommand("mesh_device_reset")

suspend fun Core.setMeshNative(network: String, on: Boolean): String? = meshDeviceCommand(
    "set_mesh_native",
    mapOf("network" to JsonPrimitive(network), "on" to JsonPrimitive(on)),
)

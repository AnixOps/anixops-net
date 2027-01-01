package io.anixops.net.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** What a connection test of an entry would use. */
@Serializable
data class ProbeTarget(val host: String, val port: Int)

/** One redirect of a test environment; [udp] entries and those without [probe] cannot be tested. */
@Serializable
data class EnvironmentEntry(
    val id: String,
    val match: String,
    val target: String,
    val enabled: Boolean = true,
    val draft: RedirectDraft? = null,
    val udp: Boolean = false,
    val probe: ProbeTarget? = null,
) {
    val redirect: TrafficRedirect get() = TrafficRedirect(id, match, target, enabled, draft)
}

/** A named set of redirects; [direct] sends its connections past the node and the rules. */
@Serializable
data class RedirectEnvironment(
    val id: String,
    val name: String,
    val direct: Boolean = true,
    val entries: List<EnvironmentEntry> = emptyList(),
)

/** The saved environments and the id of the one in use (`redirect_environments`). */
@Serializable
data class RedirectEnvironments(
    val environments: List<RedirectEnvironment> = emptyList(),
    val active: String? = null,
) {
    val activeEnvironment: RedirectEnvironment? get() = environments.firstOrNull { it.id == active }
}

/** What one entry did since the engine started. */
@Serializable
data class EnvironmentEntryStatus(
    val id: String,
    val hits: Long = 0,
    val failures: Long = 0,
    val lastError: String? = null,
    val lastAtMs: Long? = null,
)

/** [supported] is false without a running engine and with one that does not count or test. */
@Serializable
data class EnvironmentStatus(
    val supported: Boolean = false,
    val entries: List<EnvironmentEntryStatus> = emptyList(),
)

/** What a connection test answered (`probe_redirect_target`). */
@Serializable
data class ProbeAnswer(
    val supported: Boolean = false,
    val ok: Boolean = false,
    val elapsedMs: Long? = null,
    val error: String? = null,
)

/** How long a connection test waits for the target. */
private const val PROBE_TIMEOUT_MS = 5_000

private fun idArgs(id: String) = buildJsonObject { put("id", id) }

private fun draftJson(draft: RedirectDraft) = Envelope.json.encodeToJsonElement(RedirectDraft.serializer(), draft)

suspend fun Core.redirectEnvironments(): RedirectEnvironments =
    call("redirect_environments", RedirectEnvironments.serializer())

suspend fun Core.redirectEnvironmentStatus(): EnvironmentStatus =
    call("redirect_environment_status", EnvironmentStatus.serializer())

suspend fun Core.createRedirectEnvironment(name: String): OperationResult = call(
    "create_redirect_environment",
    OperationResult.serializer(),
    buildJsonObject {
        put("name", name)
        put("direct", true)
    },
)

suspend fun Core.renameRedirectEnvironment(id: String, name: String): OperationResult = call(
    "rename_redirect_environment",
    OperationResult.serializer(),
    buildJsonObject {
        put("id", id)
        put("name", name)
    },
)

suspend fun Core.deleteRedirectEnvironment(id: String): OperationResult =
    call("delete_redirect_environment", OperationResult.serializer(), idArgs(id))

suspend fun Core.setRedirectEnvironmentDirect(id: String, direct: Boolean): OperationResult = call(
    "set_redirect_environment_direct",
    OperationResult.serializer(),
    buildJsonObject {
        put("id", id)
        put("direct", direct)
    },
)

/** Puts the environment [id] in use, or none; a running engine restarts. */
suspend fun Core.activateRedirectEnvironment(id: String?): OperationResult = call(
    "activate_redirect_environment",
    OperationResult.serializer(),
    JsonObject(mapOf("id" to (id?.let(::JsonPrimitive) ?: JsonNull))),
)

suspend fun Core.addRedirectEnvironmentEntry(id: String, draft: RedirectDraft, replacing: String?): OperationResult = call(
    "add_redirect_environment_entry",
    OperationResult.serializer(),
    JsonObject(
        mapOf(
            "id" to JsonPrimitive(id),
            "draft" to draftJson(draft),
            "replacing" to (replacing?.let(::JsonPrimitive) ?: JsonNull),
        ),
    ),
)

suspend fun Core.saveRedirectEnvironmentEntries(id: String, entries: List<EnvironmentEntry>): OperationResult = call(
    "save_redirect_environment_entries",
    OperationResult.serializer(),
    JsonObject(
        mapOf(
            "id" to JsonPrimitive(id),
            "entries" to Envelope.json.encodeToJsonElement(
                ListSerializer(SavedRedirect.serializer()),
                entries.map { SavedRedirect(it.id, it.match, it.target, it.enabled) },
            ),
        ),
    ),
)

/** The editor's fields for a connection to [target], with the redirect's own target left to fill in. */
suspend fun Core.redirectDraftFromConnection(target: String, network: String): RedirectDraft = call(
    "redirect_draft_from_connection",
    RedirectDraft.serializer(),
    buildJsonObject {
        put("host", target)
        put("network", network)
    },
)

suspend fun Core.probeRedirectTarget(target: ProbeTarget, direct: Boolean): ProbeAnswer = call(
    "probe_redirect_target",
    ProbeAnswer.serializer(),
    buildJsonObject {
        put("host", target.host)
        put("port", target.port)
        put("direct", direct)
        put("timeoutMs", PROBE_TIMEOUT_MS)
    },
)

private fun OperationResult.createdId(): String =
    params["id"] ?: throw CoreException(message, detail = "The new environment has no id")

/** Creates an environment and puts it in use. */
suspend fun Core.createRedirectEnvironmentInUse(name: String): OperationResult =
    activateRedirectEnvironment(createRedirectEnvironment(name).createdId())

/**
 * Adds [draft] to the environment [environment], or to a new one called [name] when it is null, and puts that
 * environment in use. A new environment whose entry is refused is removed again.
 */
suspend fun Core.redirectConnection(
    environment: String?,
    name: String,
    active: String?,
    draft: RedirectDraft,
): OperationResult {
    val id = environment ?: createRedirectEnvironment(name).createdId()
    val added = try {
        addRedirectEnvironmentEntry(id, draft, null)
    } catch (error: CoreException) {
        if (environment == null) {
            // The refusal of the entry is what the user is told.
            runCatching { deleteRedirectEnvironment(id) }
        }
        throw error
    }
    return if (active == id) added else activateRedirectEnvironment(id)
}

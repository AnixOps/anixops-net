package io.anixops.net.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** A rule checked before the matching one; [skipped] when the connection had no address for it to check. */
@Serializable
data class CheckedRule(val position: Long, val rule: String, val skipped: Boolean = false)

/** A policy group on the way and the member it picked, with why when the client knows the reason. */
@Serializable
data class GroupChoice(val group: String, val picked: String, val reason: String? = null)

/** How a connection's route was decided (the `trace` of a `connections` row). */
@Serializable
data class RouteTrace(
    val mode: String = "rule",
    val rule: String? = null,
    val position: Long? = null,
    @SerialName("final") val isFinal: Boolean = false,
    val ruleSet: String? = null,
    val checked: List<CheckedRule> = emptyList(),
    val omitted: Long = 0,
    val skippedByIndex: Long = 0,
    val groups: List<GroupChoice> = emptyList(),
    val outbound: String? = null,
)

/** Where a connection comes from and goes (the `detail` of a `connections` row); what is absent is null. */
@Serializable
data class ConnectionDetail(
    val processPath: String? = null,
    val pid: Long? = null,
    val device: String? = null,
    val remoteIp: String? = null,
    val remoteGeo: String? = null,
)

/** One line of the opened decision, in the order it is read. */
sealed interface DecisionLine {
    data class Omitted(val count: Long) : DecisionLine

    data class Unmatched(val rule: String, val skipped: Boolean) : DecisionLine

    data class SkippedByIndex(val count: Long) : DecisionLine

    data class Matched(val rule: String) : DecisionLine

    /** The matched rule's place in the list and rule set, or that it is the final rule. */
    data class Place(val position: Long?, val ruleSet: String?, val isFinal: Boolean) : DecisionLine

    data class Group(val choice: GroupChoice) : DecisionLine

    data class Outbound(val name: String) : DecisionLine
}

/** The omitted count, the rules that did not match, the index skips, the match, the groups and the exit. */
fun RouteTrace.lines(): List<DecisionLine> = buildList {
    if (omitted > 0) add(DecisionLine.Omitted(omitted))
    checked.forEach { add(DecisionLine.Unmatched(it.rule, it.skipped)) }
    if (skippedByIndex > 0) add(DecisionLine.SkippedByIndex(skippedByIndex))
    rule?.let { add(DecisionLine.Matched(it)) }
    if (position != null || ruleSet != null || isFinal) add(DecisionLine.Place(position, ruleSet, isFinal))
    groups.forEach { add(DecisionLine.Group(it)) }
    outbound?.let { add(DecisionLine.Outbound(it)) }
}

enum class DetailField { Process, Pid, Device, Remote, Region }

/** The detail lines that have a value, in their order. */
fun ConnectionDetail.fields(): List<Pair<DetailField, String>> = listOfNotNull(
    processPath?.let { DetailField.Process to it },
    pid?.let { DetailField.Pid to it.toString() },
    device?.let { DetailField.Device to it },
    remoteIp?.let { DetailField.Remote to it },
    remoteGeo?.let { DetailField.Region to it },
)

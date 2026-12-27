package io.anixops.net.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.core.ConnectionEntry
import io.anixops.net.core.DecisionLine
import io.anixops.net.core.DetailField
import io.anixops.net.core.RouteTrace
import io.anixops.net.core.fields
import io.anixops.net.core.lines
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

internal const val ROUTE_DECISION_TAG = "connections.route_decision"

private val CrossSize = 16.dp

/**
 * 路由判定 under a connection's row: the rules that did not match, the one that did, the groups, the exit and the
 * connection's details. Every line is a row of its own, so the cross stays level with its rule.
 */
@Composable
internal fun RouteDecisionView(entry: ConnectionEntry) {
    Column(Modifier.testTag(ROUTE_DECISION_TAG).fillMaxWidth().padding(bottom = BrandSpacing.sm)) {
        val trace = entry.trace
        if (trace == null) {
            DecisionText(stringResource(R.string.connection_trace_none))
        } else {
            DecisionText(joined(stringResource(R.string.connection_trace_title), stringResource(modeName(trace))))
            trace.lines().forEach { DecisionRow(it) }
        }
        entry.detail?.fields()?.forEach { (field, value) -> DecisionText(joined(stringResource(fieldName(field)), value)) }
    }
}

@Composable
private fun DecisionRow(line: DecisionLine) {
    when (line) {
        is DecisionLine.Omitted -> DecisionText(stringResource(R.string.connection_trace_omitted, line.count.toString()))
        is DecisionLine.Unmatched -> DecisionText(
            if (line.skipped) joined(line.rule, stringResource(R.string.connection_trace_no_address)) else line.rule,
            unmatched = true,
        )
        is DecisionLine.SkippedByIndex ->
            DecisionText(stringResource(R.string.connection_trace_by_index, line.count.toString()))
        is DecisionLine.Matched ->
            DecisionText(joined(stringResource(R.string.connection_trace_matched), line.rule), matched = true)
        is DecisionLine.Place -> DecisionText(placeText(line))
        is DecisionLine.Group -> {
            val step = "${line.choice.group} › ${line.choice.picked}"
            val reason = reasonName(line.choice.reason)?.let { stringResource(it) }
            DecisionText(if (reason == null) step else joined(step, reason))
        }
        is DecisionLine.Outbound -> DecisionText(joined(stringResource(R.string.rules_test_exit), line.name))
    }
}

@Composable
private fun placeText(place: DecisionLine.Place): String {
    val position = place.position?.let { stringResource(R.string.connection_trace_position, it.toString()) }
    val set = place.ruleSet?.let { stringResource(R.string.connection_trace_rule_set, it) }
    val last = stringResource(R.string.connection_trace_final).takeIf { place.isFinal }
    return listOfNotNull(position, set, last).joinToString(" · ")
}

/**
 * One line; [unmatched] puts the cross before it, which reads as "not matched", and [matched] draws the rule
 * that did in the title type step.
 */
@Composable
private fun DecisionText(text: String, unmatched: Boolean = false, matched: Boolean = false) {
    val palette = LocalBrandPalette.current
    val color = if (matched) palette.text else palette.text2
    val style = if (matched) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodySmall
    Row(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .heightIn(min = DecisionLineMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xxs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.xs),
    ) {
        if (unmatched) {
            Icon(
                Icons.Filled.Close,
                contentDescription = stringResource(R.string.connection_trace_unmatched),
                tint = color,
                modifier = Modifier.size(CrossSize),
            )
        }
        OpticalColumn(text, Modifier.weight(1f), style) {
            Text(text, style = style, color = color)
        }
    }
}

/** Lines of Latin letters alone are lower than those with ideographs; with this all one-line rows are equal (G6). */
private val DecisionLineMinHeight = 28.dp

private fun joined(first: String, second: String) = "$first · $second"

private fun modeName(trace: RouteTrace): Int = when (trace.mode) {
    "direct" -> R.string.connection_trace_mode_direct
    "global" -> R.string.connection_trace_mode_global
    else -> R.string.connection_trace_mode_rule
}

private fun reasonName(reason: String?): Int? = when (reason) {
    "selected" -> R.string.connection_trace_reason_selected
    "fastest" -> R.string.connection_trace_reason_fastest
    "first_healthy" -> R.string.connection_trace_reason_first_healthy
    "balanced" -> R.string.connection_trace_reason_balanced
    "subnet" -> R.string.connection_trace_reason_subnet
    "unavailable" -> R.string.connection_trace_reason_unavailable
    else -> null
}

private fun fieldName(field: DetailField): Int = when (field) {
    DetailField.Process -> R.string.connection_detail_process
    DetailField.Pid -> R.string.connection_detail_pid
    DetailField.Device -> R.string.connection_detail_device
    DetailField.Remote -> R.string.connection_detail_remote
    DetailField.Region -> R.string.connection_detail_region
}

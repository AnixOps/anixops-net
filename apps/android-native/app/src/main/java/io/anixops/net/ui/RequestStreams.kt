package io.anixops.net.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import io.anixops.net.R
import io.anixops.net.core.FrameLog
import io.anixops.net.core.H2Frame
import io.anixops.net.core.MappingText
import io.anixops.net.core.MessageLog
import io.anixops.net.core.StreamMessage
import io.anixops.net.core.TimelineEntry
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.BrandType
import io.anixops.net.ui.theme.LocalBrandPalette
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Test tags of the inspector's streams (A9, A10, A11), for the UI tests and the screenshot geometry. */
internal const val MESSAGES_TAG = "requests.messages"
internal const val FRAMES_TAG = "requests.frames"
internal const val TIMELINE_TAG = "requests.timeline"

/** How many frames the list draws; the log keeps more, and the filters narrow what it draws. */
internal const val FRAMES_SHOWN = 200

/** A moment with its milliseconds, in the user's locale's clock. */
internal fun clockMillis(millis: Long, locale: Locale): String =
    SimpleDateFormat("HH:mm:ss.SSS", locale).format(Date(millis))

/** An offset from a request's start: `+1.2 s`, `-35 ms`, `0 ms`. */
internal fun formatOffset(millis: Long): String = when {
    millis == 0L -> "0 ms"
    millis > 0 -> "+${formatDuration(millis)}"
    else -> "-${formatDuration(-millis)}"
}

/**
 * When the request began and ended, then every request of its connection against its start: a keep-alive or HTTP/2
 * connection carries several, and a request that waited shows next to the ones around it. A request the list still
 * has opens on a tap.
 */
@Composable
internal fun TimelineSection(opened: OpenedRequest, requests: RequestsState, actions: RequestsActions) {
    val row = opened.row
    val locale = LocalConfiguration.current.locales[0]
    val entries = opened.timeline.orEmpty()
    Section(stringResource(R.string.timeline), modifier = Modifier.testTag(TIMELINE_TAG)) {
        InfoRow(stringResource(R.string.timeline_started), clockMillis(row.startedAtMs, locale))
        InfoRow(
            stringResource(R.string.timeline_ended),
            row.endedAtMs?.let { clockMillis(it, locale) } ?: stringResource(R.string.request_in_progress),
            divider = true,
        )
        row.messageCount?.let {
            InfoRow(stringResource(R.string.timeline_messages), it.toString(), divider = true)
        }
    }
    if (entries.size > 1) {
        Column {
            Section(stringResource(R.string.timeline_same_connection)) {
                val listed = requests.rows.filter { it.connectionId == row.connectionId }.associateBy { it.index }
                entries.forEachIndexed { position, entry ->
                    if (position > 0) RowDivider()
                    val target = listed[entry.index]
                    TimelineLine(entry, onClick = if (target != null && !entry.current) ({ actions.open(target) }) else null)
                }
            }
            Note(stringResource(R.string.timeline_same_connection_note))
        }
    }
}

@Composable
private fun TimelineLine(entry: TimelineEntry, onClick: (() -> Unit)?) {
    val palette = LocalBrandPalette.current
    val current = stringResource(R.string.timeline_this_request)
    val offset = formatOffset(entry.offsetMs)
    val duration = entry.durationMs?.let(::formatDuration) ?: stringResource(R.string.request_in_progress)
    Row(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .heightIn(min = RowMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                listOfNotNull(entry.method, entry.status?.toString()).joinToString(" ") +
                    if (entry.current) " · $current" else "",
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                entry.url,
                style = MaterialTheme.typography.bodySmall,
                color = palette.text2,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Column(horizontalAlignment = Alignment.End) {
            Text(offset, style = MaterialTheme.typography.bodySmall, fontFamily = BrandType.mono, color = palette.text2)
            Text(duration, style = MaterialTheme.typography.bodySmall, color = palette.text2)
        }
    }
}

/**
 * The events of an event stream or the messages of a WebSocket, as they came: when, which way, what kind, how long,
 * and the start of the data; a tap opens the whole of what capture kept. The WebSocket is read only.
 */
@Composable
internal fun MessagesSection(log: MessageLog, stream: Boolean) {
    val locale = LocalConfiguration.current.locales[0]
    val palette = LocalBrandPalette.current
    var open by rememberSaveable { mutableStateOf<Long?>(null) }
    val gone = log.missed
    Column {
        Section(
            stringResource(if (stream) R.string.messages_events else R.string.messages_websocket) + " · " +
                pluralStringResource(R.plurals.messages_count, log.messages.size, log.messages.size),
            modifier = Modifier.testTag(MESSAGES_TAG),
        ) {
            if (log.messages.isEmpty()) {
                Text(
                    stringResource(R.string.messages_empty),
                    style = MaterialTheme.typography.bodyMedium,
                    color = palette.text2,
                    modifier = Modifier.padding(BrandSpacing.md),
                )
            }
            log.messages.forEachIndexed { index, message ->
                if (index > 0) RowDivider()
                MessageLine(
                    message,
                    locale,
                    expanded = open == message.index,
                    onClick = { open = if (open == message.index) null else message.index },
                )
            }
        }
        if (gone > 0) Note(pluralStringResource(R.plurals.messages_missed, gone.coerceAtMost(Int.MAX_VALUE.toLong()).toInt(), gone))
        Note(stringResource(R.string.messages_note))
    }
}

@Composable
private fun MessageLine(message: StreamMessage, locale: Locale, expanded: Boolean, onClick: () -> Unit) {
    val palette = LocalBrandPalette.current
    val way = stringResource(if (message.upload) R.string.messages_up else R.string.messages_down)
    val title = messageTitle(message)
    val body = message.text ?: if (message.dataBase64.isNotEmpty()) CaptureBytes.hexDump(MappingText.bytes(message.dataBase64)) else ""
    val line = body.replace('\r', ' ').replace('\n', ' ').trim()
    Column(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .heightIn(min = RowMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs)
            .semantics(mergeDescendants = true) { contentDescription = "$way, $title, ${formatBytes(message.size)}" },
        verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm), verticalAlignment = Alignment.CenterVertically) {
            Text(
                clockMillis(message.atMs, locale),
                style = MaterialTheme.typography.labelMedium,
                fontFamily = BrandType.mono,
                color = palette.text2,
            )
            Text(
                way,
                style = MaterialTheme.typography.labelMedium,
                color = if (message.upload) palette.primary else palette.text2,
            )
            Text(title, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(formatBytes(message.size), style = MaterialTheme.typography.bodySmall, color = palette.text2)
        }
        if (expanded) {
            SelectionContainer {
                Text(
                    body.ifEmpty { stringResource(R.string.request_no_body) },
                    style = MaterialTheme.typography.bodySmall,
                    fontFamily = BrandType.mono,
                )
            }
            if (message.truncated) Text(stringResource(R.string.messages_cut), style = MaterialTheme.typography.bodySmall, color = palette.text2)
        } else if (line.isNotEmpty()) {
            Text(
                line,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = BrandType.mono,
                color = palette.text2,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** A short name for the list: the event's name, or the WebSocket frame's kind. */
@Composable
private fun messageTitle(message: StreamMessage): String = when (message.kind) {
    "sse" -> message.label ?: stringResource(R.string.messages_kind_event)
    "text" -> stringResource(R.string.messages_kind_text)
    "binary" -> stringResource(R.string.messages_kind_binary)
    "ping" -> "Ping"
    "pong" -> "Pong"
    "close" -> message.code?.let { stringResource(R.string.messages_kind_close_code, it) } ?: stringResource(R.string.messages_kind_close)
    else -> message.kind
}

/**
 * The HTTP/2 frame headers of the request's connection: on which link (device to engine, engine to server), which way,
 * the type, flags, stream and length, and the error of a reset or a GOAWAY. The link and the notable-only filter
 * narrow the list; only the newest [FRAMES_SHOWN] are drawn.
 */
@Composable
internal fun FramesSection(opened: OpenedRequest, actions: RequestsActions) {
    val locale = LocalConfiguration.current.locales[0]
    val palette = LocalBrandPalette.current
    val log: FrameLog = opened.frames
    val shown = log.shown(opened.frameLink, opened.frameNotable)
    val drawn = shown.takeLast(FRAMES_SHOWN)
    val links = listOf<Pair<String?, Int>>(
        null to R.string.frames_link_all,
        "app" to R.string.frames_link_app,
        "origin" to R.string.frames_link_origin,
    )
    Column {
        Section(
            stringResource(R.string.frames) + " · " + pluralStringResource(R.plurals.frames_count, shown.size, shown.size),
            modifier = Modifier.testTag(FRAMES_TAG),
        ) {
            // The switch is a row of the card like the others: the geometry gate (G7) measures a card by its rows.
            Box(Modifier.testTag(ROW_ITEM_TAG).fillMaxWidth().padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.sm)) {
                SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                    links.forEachIndexed { index, (link, label) ->
                        SegmentedButton(
                            selected = opened.frameLink == link,
                            onClick = { actions.setFrameLink(link) },
                            shape = SegmentedButtonDefaults.itemShape(index, links.size),
                        ) {
                            Text(stringResource(label), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            RowDivider()
            SwitchRow(
                stringResource(R.string.frames_notable),
                stringResource(R.string.frames_notable_hint),
                checked = opened.frameNotable,
                enabled = true,
                onChange = actions.setFrameNotable,
            )
            RowDivider()
            if (drawn.isEmpty()) {
                Box(Modifier.testTag(ROW_ITEM_TAG).fillMaxWidth().padding(BrandSpacing.md)) {
                    Text(
                        stringResource(R.string.frames_empty),
                        style = MaterialTheme.typography.bodyMedium,
                        color = palette.text2,
                    )
                }
            }
            drawn.forEachIndexed { index, frame ->
                if (index > 0) RowDivider()
                FrameLine(frame, locale)
            }
        }
        if (shown.size > drawn.size) Note(pluralStringResource(R.plurals.frames_limited, FRAMES_SHOWN, FRAMES_SHOWN))
        Note(stringResource(R.string.frames_note))
    }
}

@Composable
private fun FrameLine(frame: H2Frame, locale: Locale) {
    val palette = LocalBrandPalette.current
    val way = stringResource(if (frame.upload) R.string.messages_up else R.string.messages_down)
    val link = stringResource(if (frame.link == "origin") R.string.frames_link_origin else R.string.frames_link_app)
    val flags = frame.flags.joinToString("|")
    val detail = frame.detail
    Column(
        modifier = Modifier
            .testTag(ROW_ITEM_TAG)
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {
                contentDescription = "$link, $way, ${frame.type}, #${frame.stream}, ${formatBytes(frame.length)}"
            }
            .heightIn(min = RowMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs),
        verticalArrangement = Arrangement.spacedBy(BrandSpacing.xxs),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm), verticalAlignment = Alignment.CenterVertically) {
            Text(
                clockMillis(frame.atMs, locale),
                style = MaterialTheme.typography.labelMedium,
                fontFamily = BrandType.mono,
                color = palette.text2,
            )
            Text(link, style = MaterialTheme.typography.labelMedium, color = palette.text2)
            Text(way, style = MaterialTheme.typography.labelMedium, color = if (frame.upload) palette.primary else palette.text2)
            Text(
                frame.type,
                style = MaterialTheme.typography.bodyMedium,
                color = if (frame.notable) palette.danger else palette.text,
                modifier = Modifier.weight(1f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            listOfNotNull(
                "#${frame.stream}",
                formatBytes(frame.length),
                flags.ifEmpty { null },
                detail,
            ).joinToString(" · "),
            style = MaterialTheme.typography.bodySmall,
            fontFamily = BrandType.mono,
            color = palette.text2,
        )
    }
}

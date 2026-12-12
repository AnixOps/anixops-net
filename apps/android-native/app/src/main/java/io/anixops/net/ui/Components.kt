package io.anixops.net.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.anixops.net.R
import io.anixops.net.ui.theme.BrandSpacing
import io.anixops.net.ui.theme.LocalBrandPalette

/** Widest a page's content grows on tablets, so rows stay readable (docs/ui-ux.md layout rules). */
internal val ContentMaxWidth = 640.dp

/** Minimum touch height of a row (docs/ui-ux.md: 48dp on Android). */
val RowMinHeight = 48.dp

/**
 * Test tags the density checks count (DensityTest, docs/ui-ux.md N25-N27): a page's content column, each [Section]'s
 * card and each row in one, and the list of things the user adds with its items. They change no layout.
 *
 * The screenshot geometry gate (LayoutDump, docs/ui-ux.md second layer) reads the same tags to find what is on the
 * picture, by their prefix: `section` (the rounded card, not its title), `row` (one line of a card), `icon`,
 * `badge`, `separator`, `switch` and `radio` (the control itself, not the row that toggles it). A row that is
 * not counted by the density checks carries [ROW_ITEM_TAG] instead of [ROW_TAG].
 */
internal const val PAGE_CONTENT_TAG = "page-content"
internal const val SECTION_TAG = "section"
internal const val ROW_TAG = "row"
internal const val ROW_ITEM_TAG = "row-item"
internal const val ICON_TAG = "icon"
internal const val SEPARATOR_TAG = "separator"
internal const val BADGE_TAG = "badge"
internal const val SWITCH_TAG = "switch"
internal const val RADIO_TAG = "radio"
internal const val USER_LIST_TAG = "user-list"
internal const val USER_ITEM_TAG = "user-item"

/**
 * A scrolling page: its title, then [content] in one column, clear of the status bar and centred on tablets.
 * [onBack] puts a back button before the title, for a page opened from another.
 */
@Composable
fun Page(
    title: String,
    modifier: Modifier = Modifier,
    onBack: (() -> Unit)? = null,
    backEnabled: Boolean = true,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            modifier = Modifier
                .widthIn(max = ContentMaxWidth)
                .fillMaxWidth()
                .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.lg)
                // After the padding: the tagged frame is the content inside the gutter, as on Linux.
                .testTag(PAGE_CONTENT_TAG),
            verticalArrangement = Arrangement.spacedBy(BrandSpacing.lg),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (onBack != null) {
                    IconButton(onClick = onBack, enabled = backEnabled) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.action_back))
                    }
                }
                Text(title, style = MaterialTheme.typography.headlineSmall, modifier = if (action == null) Modifier else Modifier.weight(1f))
                action?.invoke()
            }
            content()
        }
    }
}

/** A titled group of rows on one card, as the grouped lists of the other clients; [action] sits right of the title. */
@Composable
fun Section(
    title: String?,
    modifier: Modifier = Modifier,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(BrandSpacing.xs)) {
        if (title != null || action != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = BrandSpacing.md),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    title.orEmpty(),
                    style = MaterialTheme.typography.labelMedium,
                    color = LocalBrandPalette.current.text2,
                    modifier = Modifier.weight(1f),
                )
                action?.invoke()
            }
        }
        Surface(
            shape = MaterialTheme.shapes.medium,
            color = LocalBrandPalette.current.surface,
            contentColor = LocalBrandPalette.current.text,
            modifier = Modifier.fillMaxWidth().testTag(SECTION_TAG),
        ) {
            Column(content = content)
        }
    }
}

/**
 * A titled group of controls that is not a list of rows (a form: fields, then the button that sends them): the title
 * as [Section]'s, the controls on the page itself and not on a card, as a card holds rows (alignment.md G7).
 */
@Composable
fun FormGroup(
    title: String,
    modifier: Modifier = Modifier,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm)) {
        Row(modifier = Modifier.fillMaxWidth().padding(start = BrandSpacing.md), verticalAlignment = Alignment.CenterVertically) {
            Text(
                title,
                style = MaterialTheme.typography.labelMedium,
                color = LocalBrandPalette.current.text2,
                modifier = Modifier.weight(1f),
            )
            action?.invoke()
        }
        Column(verticalArrangement = Arrangement.spacedBy(BrandSpacing.sm), content = content)
    }
}

/**
 * One row's frame. [layoutTag] is what the density and layout checks count (docs/ui-ux.md); [tag] names the control to
 * the parity runner (docs/parity/features.json), which reads the merged tree, so it has to sit on the node that holds the
 * click or toggle and the row's text. A node holds one test tag, so when [tag] is given that node is a box of the same
 * size around the row and the row's own tag stays on the layer inside it; without [tag] the row is as it always was.
 * [control] is the click, toggle or selection, [inner] the minimum height and padding.
 */
@Composable
internal fun TaggedRow(
    tag: String?,
    layoutTag: String,
    modifier: Modifier,
    control: Modifier,
    inner: Modifier,
    verticalAlignment: Alignment.Vertical,
    horizontalArrangement: Arrangement.Horizontal,
    content: @Composable RowScope.() -> Unit,
) {
    if (tag == null) {
        Row(
            modifier = modifier.testTag(layoutTag).fillMaxWidth().then(control).then(inner),
            verticalAlignment = verticalAlignment,
            horizontalArrangement = horizontalArrangement,
            content = content,
        )
    } else {
        Box(modifier = modifier.testTag(tag).fillMaxWidth().then(control)) {
            Row(
                modifier = Modifier.testTag(layoutTag).fillMaxWidth().then(inner),
                verticalAlignment = verticalAlignment,
                horizontalArrangement = horizontalArrangement,
                content = content,
            )
        }
    }
}

/**
 * One label and value line in a [Section]; [divider] draws the hairline above it, [onClick] makes it a button.
 * [tag] names the row as a control and [valueTag] its value as a text, for the parity runner (see [TaggedRow]).
 * A row with [onClick] that is not [enabled] stays a button for the accessibility services, reported as disabled.
 */
@Composable
fun InfoRow(
    label: String,
    value: String,
    modifier: Modifier = Modifier,
    divider: Boolean = false,
    onClick: (() -> Unit)? = null,
    tag: String? = null,
    valueTag: String? = null,
    enabled: Boolean = true,
) {
    if (divider) RowDivider()
    TaggedRow(
        tag = tag,
        layoutTag = ROW_TAG,
        modifier = modifier,
        control = if (onClick != null) Modifier.clickable(enabled = enabled, onClick = onClick) else Modifier,
        inner = Modifier
            .heightIn(min = RowMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.sm),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.md),
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        Text(
            value,
            // Values change as they are read (rates, delays, times): digits of one width keep them from shifting.
            style = MaterialTheme.typography.bodyLarge.copy(fontFeatureSettings = "tnum"),
            color = if (onClick != null && enabled) LocalBrandPalette.current.primary else LocalBrandPalette.current.text2,
            textAlign = TextAlign.End,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).then(if (valueTag != null) Modifier.testTag(valueTag) else Modifier),
        )
    }
}

/** The hairline between rows of a [Section], inset like the rows' text. */
@Composable
fun RowDivider() {
    HorizontalDivider(
        color = LocalBrandPalette.current.border,
        modifier = Modifier.padding(start = BrandSpacing.md).testTag(SEPARATOR_TAG),
    )
}

/** A switch with its name and sentence; the whole row toggles it. [tag] names it to the parity runner (see [TaggedRow]). */
@Composable
fun SwitchRow(
    label: String,
    hint: String?,
    checked: Boolean,
    enabled: Boolean,
    tag: String? = null,
    onChange: (Boolean) -> Unit,
) {
    TaggedRow(
        tag = tag,
        layoutTag = ROW_TAG,
        modifier = Modifier,
        control = Modifier.toggleable(value = checked, enabled = enabled, role = Role.Switch, onValueChange = onChange),
        inner = Modifier
            .heightIn(min = RowMinHeight)
            .padding(horizontal = BrandSpacing.md, vertical = BrandSpacing.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandSpacing.sm),
    ) {
        OpticalColumn(label, Modifier.weight(1f), spacing = BrandSpacing.xxs) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
            if (hint != null) Text(hint, style = MaterialTheme.typography.bodySmall, color = LocalBrandPalette.current.text2)
        }
        Switch(checked = checked, onCheckedChange = null, enabled = enabled, modifier = Modifier.testTag(SWITCH_TAG))
    }
}

/** A list of things the user adds shows this many items, then folds behind "show all" (N26). */
internal const val FOLDED_ITEM_COUNT = 5

/**
 * The items of a list the user adds to, in one column tagged [USER_LIST_TAG] with each item tagged [USER_ITEM_TAG]:
 * the first [collapsed] and, when there are more, a "show all" / "show less" button under them (docs/ui-ux.md N26).
 * Hairlines go between the items, and before the first when [leadingDivider]; [showAll] names the button.
 */
@Composable
fun <T> FoldedList(
    items: List<T>,
    modifier: Modifier = Modifier,
    collapsed: Int = FOLDED_ITEM_COUNT,
    leadingDivider: Boolean = false,
    showAll: @Composable (Int) -> String = { pluralStringResource(R.plurals.list_show_all, it, it) },
    item: @Composable (T) -> Unit,
) {
    val foldable = items.size > collapsed
    var expanded by rememberSaveable { mutableStateOf(false) }
    val shown = if (foldable && !expanded) items.take(collapsed) else items
    Column(modifier.fillMaxWidth().testTag(USER_LIST_TAG)) {
        shown.forEachIndexed { index, entry ->
            if (index > 0 || leadingDivider) RowDivider()
            Box(Modifier.fillMaxWidth().testTag(USER_ITEM_TAG)) { item(entry) }
        }
    }
    if (foldable) {
        RowDivider()
        TextButton(onClick = { expanded = !expanded }, modifier = Modifier.fillMaxWidth().testTag(ROW_ITEM_TAG)) {
            Text(if (expanded) stringResource(R.string.plugins_show_less) else showAll(items.size))
        }
    }
}

/** The sentence under a section, as the other clients' card descriptions. */
@Composable
fun Note(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = LocalBrandPalette.current.text2,
        modifier = Modifier.padding(start = BrandSpacing.md, end = BrandSpacing.md, top = BrandSpacing.xs),
    )
}

/** The ⋮ button and its menu; [items] get a `close` to call before acting. */
@Composable
fun OverflowMenu(label: String, enabled: Boolean, buttonTag: String? = null, items: @Composable (close: () -> Unit) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(
            onClick = { open = true },
            enabled = enabled,
            modifier = if (buttonTag != null) Modifier.testTag(buttonTag) else Modifier,
        ) {
            Icon(Icons.Filled.MoreVert, contentDescription = label)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            items { open = false }
        }
    }
}

@Composable
fun MenuItem(label: Int, close: () -> Unit, onClick: () -> Unit) = TaggedMenuItem(label, close, null, onClick)

/** A menu item the parity runner finds by [tag] (docs/parity/features.json); only the open menu's items exist. */
@Composable
fun TaggedMenuItem(label: Int, close: () -> Unit, tag: String?, onClick: () -> Unit) {
    DropdownMenuItem(
        modifier = if (tag != null) Modifier.testTag(tag) else Modifier,
        text = { Text(stringResource(label)) },
        onClick = {
            close()
            onClick()
        },
    )
}

@Composable
fun TextDialog(
    title: String,
    label: String,
    initial: String,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
    @StringRes confirm: Int = R.string.action_save,
) {
    var text by rememberSaveable { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                singleLine = true,
                label = { Text(label) },
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(text) }, enabled = text.isNotBlank()) { Text(stringResource(confirm)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
fun ConfirmDialog(title: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(stringResource(R.string.action_remove), color = LocalBrandPalette.current.danger)
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/** One point of a list; the dot is drawn because the font's bullet sits high beside Chinese text. */
@Composable
fun BulletLine(text: String) {
    Row {
        Box(
            Modifier
                .padding(top = BulletTop)
                .size(BulletSize)
                .clip(CircleShape)
                .background(LocalBrandPalette.current.text2),
        )
        Spacer(Modifier.width(BrandSpacing.xs))
        Text(text, style = MaterialTheme.typography.bodyMedium)
    }
}

/** Puts the dot on the first line's middle at bodyMedium (20sp line height). */
private val BulletTop = 8.dp
private val BulletSize = 4.dp

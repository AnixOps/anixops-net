package io.anixops.net.ui

import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.LastBaseline
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.isUnspecified
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * A column of texts whose glyphs, not its line boxes, are centred in the space the parent gives it (the Android
 * counterpart of apps/linux-native/src/optical.rs). A row centres the column's box; the glyphs of its lines run from
 * the top of the first line's letters to the last line's baseline, and the empty room under that baseline (the
 * descent of the last, smaller line) makes the text sit off the middle. This reads where the glyphs are from the
 * texts' own baselines and the ink of [firstLine] in [firstStyle], and moves the lines by a whole number of device
 * pixels so the middle of that span is the middle of the column: the text block ui_geometry.py measures (alignment.md
 * G6, G9) is what is centred. Sizes and colours are not touched, and nothing moves after the first frame.
 */
@Composable
fun OpticalColumn(
    firstLine: String,
    modifier: Modifier = Modifier,
    firstStyle: TextStyle = MaterialTheme.typography.bodyLarge,
    spacing: Dp = 0.dp,
    content: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    val inkAscent = remember(firstLine, firstStyle, density) { inkAscentPx(firstLine, firstStyle, density) }
    Layout(content = content, modifier = modifier) { measurables, constraints ->
        val gap = spacing.roundToPx()
        val placeables = measurables.map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }
        val width = constraints.constrainWidth(placeables.maxOfOrNull { it.width } ?: 0)
        var y = 0
        val tops = placeables.map { placeable ->
            val top = y
            y += placeable.height + gap
            top
        }
        val height = constraints.constrainHeight(max(0, y - gap))
        val first = placeables.firstOrNull()?.get(FirstBaseline) ?: AlignmentLine.Unspecified
        val last = placeables.lastOrNull()?.get(LastBaseline) ?: AlignmentLine.Unspecified
        val shift = if (inkAscent > 0f && first != AlignmentLine.Unspecified && last != AlignmentLine.Unspecified) {
            val top = tops.first() + first - inkAscent
            val bottom = (tops.last() + last).toFloat()
            (height / 2f - (top + bottom) / 2f).roundToInt()
        } else {
            0
        }
        layout(width, height) {
            placeables.forEachIndexed { index, placeable -> placeable.placeRelative(0, tops[index] + shift) }
        }
    }
}

/** How far the ink of [text] in [style] rises above its baseline, in pixels (a cap, an ascender, an ideograph). */
private fun inkAscentPx(text: String, style: TextStyle, density: Density): Float {
    if (text.isEmpty() || style.fontSize.isUnspecified) return 0f
    val bold = (style.fontWeight?.weight ?: REGULAR) >= SEMIBOLD
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = with(density) { style.fontSize.toPx() }
        typeface = Typeface.create(Typeface.DEFAULT, if (bold) Typeface.BOLD else Typeface.NORMAL)
    }
    val bounds = Rect()
    paint.getTextBounds(text, 0, text.length, bounds)
    return -bounds.top.toFloat()
}

private const val REGULAR = 400
private const val SEMIBOLD = 600

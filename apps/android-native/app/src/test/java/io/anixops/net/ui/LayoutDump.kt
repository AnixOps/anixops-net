package io.anixops.net.ui

import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.isUnspecified
import org.json.JSONArray
import org.json.JSONObject
import org.robolectric.RuntimeEnvironment
import java.io.File
import kotlin.math.abs

/**
 * The geometry of one screenshot, for `.github/scripts/ui_geometry.py` (docs/ui-ux.md, second layer): the Compose
 * semantics tree (unmerged) of the page, as `<shot>.layout.json` in `build/layout-dumps`, never in the committed
 * screenshots. Every frame is in the picture's pixels with the origin at its top left: the picture is the root of the
 * composition, so a node's `boundsInRoot` is already a picture rectangle ([write] checks the picture's size).
 *
 * A node is on the dump when it has a role to the checker (the schema is documented in ui_geometry.py):
 * - by its test tag, `<kind>` or `<kind>-<name>` for page-content, section, row, icon, badge, separator, switch and
 *   radio (Components.kt names them), so the cards, the rows and the controls the checker measures are what the UI
 *   code says they are and not a guess from the pixels;
 * - else by its semantics role: Switch, Checkbox, RadioButton, Button, Image (an icon with a description);
 * - else a node with text is a `text`, with the size and the baselines of its text layout.
 *
 * A node the picture cuts (scrolled out, under another bar) is left out, as only what is whole on the picture can
 * be measured; the page content is kept with its visible part, as only its left and right edges are measured.
 */
internal object LayoutDump {
    /** Where the dumps go: under the module's build folder, which the screenshot job reads and nothing commits. */
    val directory = File("build/layout-dumps")

    private const val CUT = 1.5f

    /** The kinds a test tag names, in the checker's roles. */
    private val tagged = listOf("page-content", "section", "row", "icon", "badge", "separator", "switch", "radio")

    /** Writes `<name>.layout.json` for the page that [compose] shows now; call it while the page is on screen. */
    fun write(compose: ComposeTestRule, name: String, language: String, dark: Boolean, form: Boolean): Size {
        val all = compose.onAllNodes(SemanticsMatcher("every node") { true }, useUnmergedTree = true).fetchSemanticsNodes()
        val roots = all.filter { it.parent == null }
        check(roots.size == 1) { "$name: ${roots.size} compose roots on the screen, expected one" }
        val root = roots[0]
        val width = root.size.width
        val height = root.size.height
        val density = RuntimeEnvironment.getApplication().resources.displayMetrics.density

        val ids = HashMap<Int, String>()
        val kept = ArrayList<Pair<SemanticsNode, String>>()
        for (node in all) {
            val role = roleOf(node) ?: continue
            val bounds = node.boundsInRoot
            if (bounds.width <= 0f || bounds.height <= 0f) continue
            val cut = abs(bounds.width - node.size.width) > CUT || abs(bounds.height - node.size.height) > CUT
            if (cut && role != "page-content") continue
            ids[node.id] = "n${kept.size}"
            kept += node to role
        }

        val nodes = JSONArray()
        for ((node, role) in kept) {
            var parent = node.parent
            while (parent != null && parent.id !in ids) parent = parent.parent
            val bounds = node.boundsInRoot
            var left = bounds.left
            var right = bounds.right
            val texts = node.config.getOrNull(SemanticsProperties.Text)
            val descriptions = node.config.getOrNull(SemanticsProperties.ContentDescription)
            val json = JSONObject()
                .put("id", ids.getValue(node.id))
                .put("parent", parent?.let { ids[it.id] } ?: JSONObject.NULL)
                .put("role", role)
                .put("name", node.config.getOrNull(SemanticsProperties.TestTag).orEmpty())
                .put(
                    "label",
                    texts?.joinToString("") { it.text } ?: descriptions?.joinToString(" ").orEmpty(),
                )
            if (role == "text") {
                val layout = layoutOf(node)
                if (layout != null && layout.lineCount > 0) {
                    // The lines' own extent: a right-aligned or centred text sits inside a wider box.
                    var low = Float.MAX_VALUE
                    var high = 0f
                    for (line in 0 until layout.lineCount) {
                        low = minOf(low, layout.getLineLeft(line))
                        high = maxOf(high, layout.getLineRight(line))
                    }
                    left = bounds.left + low
                    right = bounds.left + high
                    val style = layout.layoutInput.style
                    if (!style.fontSize.isUnspecified) {
                        json.put("fontPx", with(layout.layoutInput.density) { style.fontSize.toPx() }.toDouble())
                    }
                    // `baselinePx` is the last line's, the bottom of the text block (the checker's G6, G7, G9);
                    // `firstBaselinePx` the first line's, which a key and its value line up on (G8).
                    json.put("baselinePx", (bounds.top + layout.getLineBaseline(layout.lineCount - 1)).toDouble())
                    json.put("firstBaselinePx", (bounds.top + layout.getLineBaseline(0)).toDouble())
                    json.put("monospace", style.fontFamily == FontFamily.Monospace)
                    json.put("lines", layout.lineCount)
                }
            }
            json.put(
                "frame",
                JSONArray().put(left.toDouble()).put(bounds.top.toDouble())
                    .put((right - left).toDouble()).put(bounds.height.toDouble()),
            )
            nodes.put(json)
        }

        val document = JSONObject()
            .put("schema", 1)
            .put("platform", "android")
            .put("page", name)
            .put("theme", if (dark) "dark" else "light")
            .put("language", language)
            .put("scale", density.toDouble())
            .put("size", JSONArray().put(width).put(height))
            .put("form", form)
            .put("nodes", nodes)
        directory.mkdirs()
        File(directory, "$name.layout.json").writeText(document.toString())
        return Size(width, height)
    }

    data class Size(val width: Int, val height: Int)

    /** The picture's size from its PNG header; null when there is no picture (a shot not recorded yet). */
    fun pictureSize(picture: File): Size? {
        if (!picture.isFile) return null
        val header = picture.inputStream().use { it.readNBytes(HEADER) }
        if (header.size < HEADER) return null
        fun int(at: Int) = ((header[at].toInt() and 0xff) shl 24) or ((header[at + 1].toInt() and 0xff) shl 16) or
            ((header[at + 2].toInt() and 0xff) shl 8) or (header[at + 3].toInt() and 0xff)
        return Size(int(WIDTH_AT), int(HEIGHT_AT))
    }

    private const val HEADER = 24
    private const val WIDTH_AT = 16
    private const val HEIGHT_AT = 20

    private fun roleOf(node: SemanticsNode): String? {
        val config = node.config
        val tag = config.getOrNull(SemanticsProperties.TestTag)
        if (tag != null) {
            tagged.firstOrNull { tag == it || tag.startsWith("$it-") }?.let { return it }
        }
        when (config.getOrNull(SemanticsProperties.Role)) {
            Role.Switch -> return "switch"
            // A Material FilterChip is `selectable(role = Checkbox)`: a filter, not a checkbox. A real Checkbox is
            // a tri-state toggleable, so it is the one that has a toggle state.
            Role.Checkbox -> return if (config.contains(SemanticsProperties.ToggleableState)) "checkbox" else "button"
            Role.RadioButton -> return "radio"
            Role.Button -> return "button"
            Role.Image -> return "icon"
            else -> Unit
        }
        val texts = config.getOrNull(SemanticsProperties.Text)
        return if (texts != null && texts.isNotEmpty()) "text" else null
    }

    private fun layoutOf(node: SemanticsNode): TextLayoutResult? {
        val results = ArrayList<TextLayoutResult>()
        node.config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(results)
        return results.firstOrNull()
    }
}

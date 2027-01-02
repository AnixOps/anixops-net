//! The geometry of a screenshot: next to `<name>.png` the window writes `<name>.layout.json`, the widgets that
//! are on the picture with their frames in picture pixels. `.github/scripts/ui_geometry.py` reads both and
//! checks the alignment rules of AnixOps Design (`guidelines/alignment.md`, G1-G11) and the sizes of the macOS-like
//! style (L1-L3: the switch, the sidebar's rows, the rows of the node table).
//!
//! Only widgets that are mapped and have a size are written; A widget
//! becomes a node when it has a role: switch, checkbox, radio, button, badge, text, icon, separator, row,
//! section (a boxed list, or a list view of rows) and page-content (what a page's scroller shows). Texts carry
//! the font size and the baseline from their Pango layout. The navigation sidebar is written too: its list is a
//! section with `"chrome": true` (window chrome, which G3 and G4 do not measure) and its items are rows.

use std::path::Path;

use adw::prelude::*;
use gtk::pango;
use serde_json::{json, Value};

/// What the checker has to know about the picture besides the widgets.
#[derive(Clone, Copy, Debug)]
pub struct Meta {
    /// The id of the page the window is on.
    pub page: &'static str,
    /// The language id the window shows.
    pub language: &'static str,
    /// The picture is a form that is sent with a button (a dialog), where a checkbox is allowed (G1).
    pub form: bool,
}

/// Writes the layout of `window` next to `picture`, as `<file stem>.layout.json`. `full` is the size in logical
/// pixels of what was drawn into the picture: the window with its decoration around it. The widgets are placed
/// in the window's own coordinates, which start inside the decoration, so every frame is moved by half of what
/// the picture has more than the window.
pub fn write(
    window: &adw::ApplicationWindow,
    picture: &Path,
    meta: Meta,
    full: (f64, f64),
) -> Result<(), String> {
    let scale = f64::from(window.scale_factor().max(1));
    let dpi = gtk::Settings::default()
        .map(|settings| f64::from(settings.gtk_xft_dpi()) / 1024.0)
        .filter(|dpi| *dpi > 0.0)
        .unwrap_or(96.0);
    let root: &gtk::Widget = window.upcast_ref();
    let mut dump = Dump {
        root,
        offset: (
            (full.0 - f64::from(window.width())) / 2.0,
            (full.1 - f64::from(window.height())) / 2.0,
        ),
        scale,
        dpi,
        clip: None,
        nodes: Vec::new(),
    };
    // A dialog is the picture's subject: the page under it is dimmed and partly hidden, so its frames and the pixels
    // that are measured against them do not agree. Only the dialog is written (as the other platforms do), and
    // the page is not.
    match window.visible_dialog() {
        Some(dialog) => dump.walk(dialog.upcast_ref(), None),
        None => dump.walk(root, None),
    }
    let theme = if adw::StyleManager::default().is_dark() {
        "dark"
    } else {
        "light"
    };
    let document = json!({
        "schema": 1,
        "platform": "linux",
        "page": meta.page,
        "theme": theme,
        "language": meta.language,
        "scale": scale,
        "size": [
            (full.0 * scale).round() as i64,
            (full.1 * scale).round() as i64,
        ],
        "form": meta.form,
        // The picture is drawn in the macOS-like style (docs/ui-ux.md, Linux): ui_geometry.py also checks L1-L3.
        "style": "macos-like",
        "nodes": dump.nodes,
    });
    let stem = picture
        .file_stem()
        .ok_or("the picture has no file name")?
        .to_string_lossy();
    let file = picture.with_file_name(format!("{stem}.layout.json"));
    let bytes = serde_json::to_vec(&document).map_err(|error| error.to_string())?;
    std::fs::write(&file, bytes).map_err(|error| format!("{}: {error}", file.display()))
}

struct Dump<'a> {
    root: &'a gtk::Widget,
    /// Where the window's coordinates start in the picture, in logical pixels: the decoration around the window.
    offset: (f64, f64),
    /// Picture pixels per logical pixel.
    scale: f64,
    /// The dots per inch the text sizes are given in.
    dpi: f64,
    /// The part of the picture the widgets being walked can be seen in, in picture pixels: the intersection of
    /// the frames of the ancestors that clip their children. `None` while no ancestor clips.
    clip: Option<[f64; 4]>,
    nodes: Vec<Value>,
}

/// How far a frame may differ from its clip before it counts as clipped, in picture pixels: it absorbs the
/// rounding of the frames, so a widget that is fully visible is written exactly as it is allocated.
const CLIP_EPS: f64 = 0.5;

/// The intersection of two frames `[x, y, width, height]`, or `None` when it is empty.
fn intersect(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    (right - left > 0.0 && bottom - top > 0.0).then_some([left, top, right - left, bottom - top])
}

/// Whether the widget cuts off what its children draw outside its frame: a scrolled window and its viewport, and
/// a widget whose overflow is hidden.
fn clips_children(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::ScrolledWindow>()
        || widget.is::<gtk::Viewport>()
        || widget.overflow() == gtk::Overflow::Hidden
}

impl Dump<'_> {
    fn walk(&mut self, widget: &gtk::Widget, parent: Option<&str>) {
        // A widget that is mapped but fully transparent draws nothing, and nor does what is inside it.
        if !widget.is_mapped() || widget.opacity() < 0.01 {
            return;
        }
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            if !entry_title_drawn(label) {
                return;
            }
        }
        let outer = self.clip;
        // What is wholly outside an ancestor's clip is not drawn, nor is what is inside it.
        if let (Some(clip), Some(frame)) = (outer, self.frame_of(widget)) {
            if intersect(frame, clip).is_none() {
                return;
            }
        }
        // The widget's own clip applies to its children (and to a page's content, which is its child), not to itself.
        let inner = if clips_children(widget) {
            self.frame_of(widget).map(|frame| match outer {
                Some(clip) => intersect(frame, clip).unwrap_or([frame[0], frame[1], 0.0, 0.0]),
                None => frame,
            })
        } else {
            None
        };
        let mut here = parent.map(str::to_owned);
        if let Some(role) = role_of(widget) {
            here = self.emit(widget, role, parent).or(here);
        } else if let Some(content) = page_content(widget) {
            self.clip = inner.or(outer);
            here = self.emit(&content, "page-content", parent).or(here);
        }
        self.clip = inner.or(outer);
        let mut child = widget.first_child();
        while let Some(current) = child {
            self.walk(&current, here.as_deref());
            child = current.next_sibling();
        }
        self.clip = outer;
    }

    /// The widget's frame in picture pixels, or `None` when it has none.
    fn frame_of(&self, widget: &gtk::Widget) -> Option<[f64; 4]> {
        let bounds = widget.compute_bounds(self.root)?;
        Some([
            (f64::from(bounds.x()) + self.offset.0) * self.scale,
            (f64::from(bounds.y()) + self.offset.1) * self.scale,
            f64::from(bounds.width()) * self.scale,
            f64::from(bounds.height()) * self.scale,
        ])
    }

    /// Adds a node and returns its id; a widget without a size on the picture is not a node.
    fn emit(
        &mut self,
        widget: &gtk::Widget,
        role: &'static str,
        parent: Option<&str>,
    ) -> Option<String> {
        let mut frame = self.frame_of(widget)?;
        if frame[2] <= 0.0 || frame[3] <= 0.0 {
            return None;
        }
        if let Some(text) = widget.downcast_ref::<gtk::Text>() {
            if let Some(typed) = self.typed_frame(text, frame) {
                frame = typed;
            }
        }
        // Only the part inside the ancestors' clips is on the picture (a scrolled page runs under the status
        // bar, but is cut off at its viewport). A widget that is wholly outside is not a node; one that is partly
        // outside keeps its real frame (rows are measured by it) and gets the part that is drawn as `visibleFrame`.
        let mut visible_frame = None;
        if let Some(clip) = self.clip {
            let visible = intersect(frame, clip)?;
            if frame
                .iter()
                .zip(visible.iter())
                .any(|(whole, seen)| (whole - seen).abs() > CLIP_EPS)
            {
                visible_frame = Some(visible);
            }
        }
        let id = format!("n{}", self.nodes.len());
        let mut node = json!({
            "id": id,
            "parent": parent,
            "role": role,
            "name": widget.widget_name().as_str(),
            "label": label_of(widget),
            "frame": frame,
        });
        if let Some(visible) = visible_frame {
            node["visibleFrame"] = json!(visible);
        }
        // The sidebar is the way to the pages and not a page: its section is chrome.
        if role == "section" && widget.has_css_class("navigation-sidebar") {
            node["chrome"] = json!(true);
        }
        if widget.is::<gtk::Text>() {
            // What is typed in a row of a form: the text of the entry, as a text, without a baseline of its own
            // (the checker reads the bottom of its glyphs).
            let (font_px, monospace) = self.font(widget);
            if let Some(font_px) = font_px {
                node["fontPx"] = json!(font_px);
            }
            node["monospace"] = json!(monospace);
        }
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            let (font_px, monospace) = self.font(label.upcast_ref());
            if let Some(font_px) = font_px {
                node["fontPx"] = json!(font_px);
            }
            node["monospace"] = json!(monospace);
            // Where each line's baseline is: where the layout starts inside the label, plus the line's own.
            // `baselinePx` is the last line's, which ends a row's text block; `firstBaselinePx` is the first
            // line's, which a key and its value line up on.
            let (_, offset) = label.layout_offsets();
            let layout = label.layout();
            let on_picture = |baseline: i32| {
                frame[1]
                    + (f64::from(offset) + f64::from(baseline) / f64::from(pango::SCALE))
                        * self.scale
            };
            let mut lines = layout.iter();
            let mut last = lines.baseline();
            while lines.next_line() {
                last = lines.baseline();
            }
            node["baselinePx"] = json!(on_picture(last));
            node["firstBaselinePx"] = json!(on_picture(layout.baseline()));
            node["lines"] = json!(layout.line_count());
            // What the box that centres this label's glyphs measured, for the report of a failed check.
            if let Some(report) = optical_report(label) {
                node["optical"] = json!({
                    "label_y_in_box": report.label_y,
                    "ink_top": report.ink_top,
                    "ink_bottom": report.ink_bottom,
                    "baseline": report.baseline,
                    "box_height": report.box_height,
                    "desired_centre": report.desired_centre,
                    "shift_px": report.shift_px,
                    "scale": report.scale,
                });
            }
        }
        self.nodes.push(node);
        Some(id)
    }

    /// Where the typed text of an entry is drawn: the text widget draws its layout with the baseline
    /// the widget was allocated (the row places the widget so that it sits under the small title), so the layout's
    /// top is that baseline minus the layout's own ascent. Without an allocated baseline the layout is centred in the
    /// widget's content area, as the widget does.
    fn typed_frame(&self, text: &gtk::Text, frame: [f64; 4]) -> Option<[f64; 4]> {
        #[allow(deprecated)]
        let pad = text.style_context().padding();
        let layout = text.create_pango_layout(Some(text.text().as_str()));
        let (width, height) = layout.pixel_size();
        let ascent = f64::from(layout.baseline()) / f64::from(pango::SCALE);
        let (width, height, ascent) = (
            f64::from(width) * self.scale,
            f64::from(height) * self.scale,
            ascent * self.scale,
        );
        let left = f64::from(pad.left()) * self.scale;
        let right = f64::from(pad.right()) * self.scale;
        let top = f64::from(pad.top()) * self.scale;
        let bottom = f64::from(pad.bottom()) * self.scale;
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let allocated = text.baseline();
        let y = if allocated >= 0 {
            frame[1] + f64::from(allocated) * self.scale - ascent
        } else {
            let room = frame[3] - top - bottom;
            frame[1] + top + ((room - height) / 2.0)
        };
        Some([
            frame[0] + left,
            y,
            width.min(frame[2] - left - right).max(1.0),
            height,
        ])
    }

    /// The size of the label's letters in picture pixels, and whether they are monospaced.
    fn font(&self, label: &gtk::Widget) -> (Option<f64>, bool) {
        let by_class = label.has_css_class("monospace");
        let Some(description) = label.pango_context().font_description() else {
            return (None, by_class);
        };
        let text = description.to_str().to_string();
        // Pango writes an absolute size (the CSS pixels) with a "px" after it, a size in points without.
        let absolute = text
            .split('@')
            .next()
            .unwrap_or_default()
            .trim_end()
            .ends_with("px");
        let size = f64::from(description.size()) / f64::from(pango::SCALE);
        if size <= 0.0 {
            return (None, by_class);
        }
        let logical = if absolute {
            size
        } else {
            size * self.dpi / 72.0
        };
        (
            Some(logical * self.scale),
            by_class || text.to_lowercase().contains("mono"),
        )
    }
}

/// What the widget is to the checker, or `None` when it is only a container.
/// The report of the box that centres the glyphs of this label, if one does.
fn optical_report(label: &gtk::Label) -> Option<crate::optical::Report> {
    let mut up = label.parent();
    while let Some(widget) = up {
        if let Some(boxed) = widget.downcast_ref::<crate::optical::OpticalBox>() {
            return boxed.report(label);
        }
        up = widget.parent();
    }
    None
}

fn role_of(widget: &gtk::Widget) -> Option<&'static str> {
    if widget.is::<gtk::Switch>() {
        return Some("switch");
    }
    if widget.is::<gtk::CheckButton>() {
        return Some(if is_radio(widget) {
            "radio"
        } else {
            "checkbox"
        });
    }
    if widget.is::<gtk::Separator>() {
        return Some("separator");
    }
    // A button with the `pill` class is still a button; only a label can be a badge.
    if widget.is::<gtk::Button>() || widget.is::<gtk::MenuButton>() {
        return Some("button");
    }
    // The text typed into a row of a form (the entry of an entry row); other entries are not written.
    if let Some(text) = widget.downcast_ref::<gtk::Text>() {
        let in_row = widget.ancestor(adw::EntryRow::static_type()).is_some();
        return (in_row && !text.text().is_empty()).then_some("text");
    }
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        if label.text().is_empty() {
            return None;
        }
        let badge = widget.has_css_class("badge") || widget.has_css_class("pill");
        return Some(if badge { "badge" } else { "text" });
    }
    if widget.is::<gtk::Image>() {
        return Some("icon");
    }
    // The rounded card of a group is its list box; a list view of rows is the same thing, drawn or not.
    if widget.is::<gtk::ListBox>()
        && (widget.has_css_class("boxed-list")
            || widget.has_css_class("boxed-list-separate")
            || widget.has_css_class("navigation-sidebar"))
    {
        return Some("section");
    }
    // A list view inside a row is a part of the row (the shown choice of a combo row), not a card of its own.
    if widget.is::<gtk::ListView>() && widget.ancestor(gtk::ListBoxRow::static_type()).is_none() {
        return Some("section");
    }
    // The item a combo row shows is a list item (also named "row") inside the row: part of that row, not another.
    if widget.is::<gtk::ListBoxRow>()
        || (widget.css_name() == "row" && widget.ancestor(gtk::ListBoxRow::static_type()).is_none())
    {
        return Some("row");
    }
    None
}

/// An entry row keeps two labels for its title: a large one that stands in the place of the text while the entry is
/// empty, and a small one above the text once it has some (or has the focus). Only one is drawn; the other is
/// hidden by the row's own styling, which the widget tree does not show.
fn entry_title_drawn(label: &gtk::Label) -> bool {
    let Some(row) = label
        .ancestor(adw::EntryRow::static_type())
        .and_then(|row| row.downcast::<adw::EntryRow>().ok())
    else {
        return true;
    };
    if label.text() != row.title() {
        return true;
    }
    let Some(text) = find_text(row.upcast_ref()) else {
        return true;
    };
    // Both sizes are read the same way, so their unit does not matter.
    let size = |widget: &gtk::Widget| {
        widget
            .pango_context()
            .font_description()
            .map(|d| f64::from(d.size()) / f64::from(pango::SCALE))
            .filter(|size| *size > 0.0)
    };
    let (Some(title), Some(typed)) = (size(label.upcast_ref()), size(text.upcast_ref())) else {
        return true;
    };
    let small = title < typed * 0.97;
    let floating =
        !text.text().is_empty() || row.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
    small == floating
}

fn find_text(widget: &gtk::Widget) -> Option<gtk::Text> {
    if let Some(text) = widget.downcast_ref::<gtk::Text>() {
        return Some(text.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = find_text(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// A grouped check button draws its indicator as a `radio` instead of a `check`.
fn is_radio(widget: &gtk::Widget) -> bool {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if current.css_name() == "radio" {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

/// What a page's scroller shows: its child, with the viewport and the clamps around it taken away. A child
/// that is a section or a row on its own is not page content in addition.
fn page_content(widget: &gtk::Widget) -> Option<gtk::Widget> {
    let scroller = widget.downcast_ref::<gtk::ScrolledWindow>()?;
    let mut content = scroller.child()?;
    while content.is::<gtk::Viewport>()
        || content.is::<adw::Clamp>()
        || content.is::<adw::ClampScrollable>()
    {
        content = content.first_child()?;
    }
    (content.is_mapped()
        && !content.has_css_class("navigation-sidebar")
        && role_of(&content).is_none())
    .then_some(content)
}

/// The words that name the widget in a failure message.
fn label_of(widget: &gtk::Widget) -> String {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        return label.text().to_string();
    }
    if let Some(text) = widget.downcast_ref::<gtk::Text>() {
        return text.text().to_string();
    }
    if let Some(button) = widget.downcast_ref::<gtk::Button>() {
        if let Some(text) = button.label() {
            return text.to_string();
        }
        return button
            .tooltip_text()
            .map(|text| text.to_string())
            .unwrap_or_default();
    }
    if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
        return row.title().to_string();
    }
    String::new()
}

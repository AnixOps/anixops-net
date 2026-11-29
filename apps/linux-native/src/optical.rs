//! Optical centring of a label's text in its row.
//!
//! GTK centres the line box of a label (ascent plus descent, from the font's metrics) in its row. The letters
//! of a line do not fill that box: they run from the top of the glyphs to the baseline, and the room under the
//! baseline (the descent) is empty for most texts. Measured as the eye sees it, the text then sits a little
//! above the middle of the row, by an amount that depends on the font that draws it (a Chinese label falls back
//! to another font than a Latin one). This module moves the text by the difference, taken from the label's own
//! Pango layout: the middle between the top of its ink and its baseline goes to the middle of the row, where the
//! icon beside it is centred. Fonts, sizes and colours are not touched.

use adw::prelude::*;
use gtk::pango;

/// Centres the ink of `label` on its row's middle once it is on the screen, by margins on `target`: the label
/// itself when it fills the height of its row, or the box that holds it with others that must move with it.
/// The margins are whole logical pixels in pairs (one side gets twice the shift), so the shift is exact to half
/// a pixel at any scale.
pub fn centre(label: &gtk::Label, target: &gtk::Widget) {
    let target = target.clone();
    label.connect_map(move |label| shift(label, &target));
}

fn shift(label: &gtk::Label, target: &gtk::Widget) {
    let layout = label.layout();
    let (ink, logical) = layout.extents();
    if ink.width() <= 0 || ink.height() <= 0 {
        return;
    }
    let unit = f64::from(pango::SCALE);
    // From the top of the layout: the glyphs' top to the baseline, and the line box.
    let baseline = f64::from(layout.baseline()) / unit;
    let block_middle = (f64::from(ink.y()) / unit + baseline) / 2.0;
    let line_middle = (f64::from(logical.y()) + f64::from(logical.height()) / 2.0) / unit;
    // Moving a widget that is centred by `n` takes `n` of margin on one side and none on the other.
    let margin = (2.0 * (line_middle - block_middle)).round() as i32;
    target.set_margin_top(margin.max(0));
    target.set_margin_bottom((-margin).max(0));
}

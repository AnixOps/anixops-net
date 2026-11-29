//! Optical centring of a label's text in its row.
//!
//! GTK centres the line box of a label (ascent plus descent, from the font's metrics) in its row. The letters
//! of a line do not fill that box: they run from the top of the glyphs to the baseline, and the room under the
//! baseline (the descent) is empty for most texts. Measured as the eye sees it, the text then sits a little
//! above the middle of the row, by an amount that depends on the font that draws it (a Chinese label falls back
//! to another font than a Latin one). This module moves the text by the difference, taken from the label's own
//! Pango layout, measured in the row's own coordinates: the middle between the top of its ink and its baseline
//! goes to the middle of the row, where the icon beside it is centred. Fonts, sizes and colours are not touched.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};

/// How many frames the shift waits for the row to have its size.
const PATIENCE: u8 = 30;

/// Centres the ink of `label` on the middle of its list row once the row is laid out, by margins on `target`:
/// the label itself when it fills the height of its row, or the box that holds it with others that must move
/// with it. Both are centred in the row, so a margin of `m` on one side moves the text by `m / 2`: the margins
/// are whole logical pixels, which makes the shift exact to half a pixel at any scale.
pub fn centre(label: &gtk::Label, target: &gtk::Widget) {
    let target = target.clone();
    let done = Rc::new(Cell::new(false));
    // The frame clock is asked for only while the label is on the screen and not yet placed.
    label.connect_map(move |label| {
        if done.get() {
            return;
        }
        let (target, done) = (target.clone(), Rc::clone(&done));
        let waited = Cell::new(0u8);
        label.add_tick_callback(move |label, _| {
            waited.set(waited.get().saturating_add(1));
            match shift(label, &target) {
                Some(true) => {
                    done.set(true);
                    glib::ControlFlow::Break
                }
                Some(false) => glib::ControlFlow::Break,
                None if waited.get() < PATIENCE => glib::ControlFlow::Continue,
                None => glib::ControlFlow::Break,
            }
        });
    });
}

/// `None` while the row has no size yet; otherwise whether the shift was made.
fn shift(label: &gtk::Label, target: &gtk::Widget) -> Option<bool> {
    let Some(row) = label.ancestor(gtk::ListBoxRow::static_type()) else {
        return Some(false);
    };
    if !label.is_mapped() || label.height() <= 0 || row.height() <= 0 {
        return None;
    }
    let layout = label.layout();
    let (ink, _) = layout.pixel_extents();
    if ink.width() <= 0 || ink.height() <= 0 {
        return Some(false);
    }
    let bounds = label.compute_bounds(&row)?;
    // Where the layout starts in the row, then the glyphs' top and the baseline from there.
    let (_, offset) = label.layout_offsets();
    let top = f64::from(bounds.y()) + f64::from(offset);
    let ink_top = top + f64::from(ink.y());
    let baseline = top + f64::from(layout.baseline()) / f64::from(pango::SCALE);
    let delta = f64::from(row.height()) / 2.0 - (ink_top + baseline) / 2.0;
    let margin = (2.0 * delta).round() as i32;
    target.set_margin_top(margin.max(0));
    target.set_margin_bottom((-margin).max(0));
    Some(true)
}

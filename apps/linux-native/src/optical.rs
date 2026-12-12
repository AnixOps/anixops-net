//! Optical centring of a label's text in its row.
//!
//! GTK centres the line box of a label (ascent plus descent, from the font's metrics) in its row. The letters
//! of a line do not fill that box: they run from the top of the glyphs to the baseline, and the room under the
//! baseline (the descent) is empty for most texts. Measured as the eye sees it, the text then sits a little
//! above the middle of the row, by an amount that depends on the font that draws it (a Chinese label falls back
//! to another font than a Latin one).
//!
//! [`OpticalBox`] is a container of one child that corrects this while it is allocated, in the same layout pass
//! as everything else, so the first frame is already right and nothing moves afterwards: it lets the child take
//! its place, reads where the glyphs of a reference label ended up in the box (the top of their ink and the
//! baseline, from the label's own Pango layout), and offsets the child by what is needed to bring the middle
//! of that span to the middle of the box, which the parents centre in the row, where the icon beside it is centred. The offset is a whole number of
//! device pixels, so it is exact at any scale. Fonts, sizes and colours are not touched.

use adw::prelude::*;
use gtk::glib;
use gtk::graphene;
use gtk::gsk;
use gtk::pango;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Default)]
    pub struct OpticalBox {
        pub child: RefCell<Option<gtk::Widget>>,
        pub reference: RefCell<Option<gtk::Label>>,
        pub also: RefCell<Vec<gtk::Label>>,
        pub report: Cell<Option<super::Report>>,
        pub even_height: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for OpticalBox {
        const NAME: &'static str = "AnixOpticalBox";
        type Type = super::OpticalBox;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for OpticalBox {
        fn dispose(&self) {
            drop(self.reference.take());
            self.also.take();
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for OpticalBox {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            match self.child.borrow().as_ref() {
                Some(child) => child.request_mode(),
                None => gtk::SizeRequestMode::ConstantSize,
            }
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (min, natural, min_baseline, natural_baseline) = match self.child.borrow().as_ref()
            {
                Some(child) if child.is_visible() => child.measure(orientation, for_size),
                _ => return (0, 0, -1, -1),
            };
            if orientation == gtk::Orientation::Vertical && self.even_height.get() {
                (
                    min + min % 2,
                    natural + natural % 2,
                    min_baseline,
                    natural_baseline,
                )
            } else {
                (min, natural, min_baseline, natural_baseline)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            if !child.is_visible() {
                return;
            }
            // First where the child goes without a correction, then where its glyphs are.
            child.allocate(width, height, baseline, None);
            let report = self.centre_shift(&child, height);
            self.report.set(report);
            let shift = report.map_or(0.0, |report| report.shift_px / report.scale);
            if shift != 0.0 {
                let transform =
                    gsk::Transform::new().translate(&graphene::Point::new(0.0, shift as f32));
                child.allocate(width, height, baseline, Some(transform));
            }
        }
    }

    impl OpticalBox {
        /// The top and bottom of the ink and the baseline of a label's first line, in the child's coordinates.
        fn glyphs(label: &gtk::Label, child: &gtk::Widget) -> Option<(f64, f64, f64)> {
            let layout = label.layout();
            let (ink, _) = layout.pixel_extents();
            if ink.width() <= 0 || ink.height() <= 0 {
                return None;
            }
            let label_y = f64::from(label.compute_bounds(child)?.y());
            // Where the layout starts in the label, then the glyphs' top and bottom and the baseline from there.
            let (_, offset) = label.layout_offsets();
            let start = label_y + f64::from(offset);
            let ink_top = start + f64::from(ink.y());
            let baseline = start + f64::from(layout.baseline()) / f64::from(pango::SCALE);
            Some((ink_top, ink_top + f64::from(ink.height()), baseline))
        }

        /// Where the glyphs of the reference label are in this box, taken from the label's allocation inside
        /// the child (which is placed at the box's origin without a transform, so no earlier shift is in it)
        /// and from its Pango layout, and what shift brings their middle to the middle of the box.
        ///
        /// The middle of the glyphs is halfway between the top of the ink and the baseline. The shift is
        /// `box_height / 2 - (ink_top + baseline) / 2`, rounded to device pixels; positive moves the child down.
        /// Worked example (a 13 px label, 16 px high, at the top of an 18 px box): ink top 2, baseline 13.4,
        /// glyph middle 7.7, box middle 9, shift +1.3 px: one pixel down at scale 1; at scale 2 it is 2.6,
        /// so 3 device pixels (1.5 logical) down.
        fn centre_shift(&self, child: &gtk::Widget, box_height: i32) -> Option<super::Report> {
            let obj = self.obj();
            let reference = self.reference.borrow();
            let label = reference.as_ref()?;
            if box_height <= 0 {
                return None;
            }
            let label_y = f64::from(label.compute_bounds(child)?.y());
            let (ink_top, ink_bottom, baseline) = Self::glyphs(label, child)?;
            // The glyphs of the other texts of the row count too: the span runs from the highest top of any
            // of them to the lowest baseline, as the eye (and the geometry check) reads the row's text.
            let (mut ink_top, mut ink_bottom, mut baseline) = (ink_top, ink_bottom, baseline);
            for other in self.also.borrow().iter() {
                if !other.is_visible() {
                    continue;
                }
                if let Some((top, bottom, base)) = Self::glyphs(other, child) {
                    ink_top = ink_top.min(top);
                    ink_bottom = ink_bottom.max(bottom);
                    baseline = baseline.max(base);
                }
            }
            let scale = f64::from(obj.scale_factor().max(1));
            let desired_centre = f64::from(box_height) / 2.0;
            let shift_px = ((desired_centre - (ink_top + baseline) / 2.0) * scale).round();
            Some(super::Report {
                label_y,
                ink_top,
                ink_bottom,
                baseline,
                box_height: f64::from(box_height),
                desired_centre,
                shift_px,
                scale,
            })
        }
    }
}

/// What the box measured and decided at its last allocation, in logical pixels of the box (the shift in device
/// pixels); the layout dump of the screenshots writes it next to the label's node.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub label_y: f64,
    pub ink_top: f64,
    pub ink_bottom: f64,
    pub baseline: f64,
    pub box_height: f64,
    pub desired_centre: f64,
    pub shift_px: f64,
    pub scale: f64,
}

glib::wrapper! {
    /// One child, offset in its place so that the glyphs of one of its labels are centred in the list row.
    pub struct OpticalBox(ObjectSubclass<imp::OpticalBox>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl OpticalBox {
    /// Round vertical size requests up to even logical pixels so a centred control of even height
    /// can share the midpoint on a whole logical pixel.
    pub(crate) fn request_even_height(&self) {
        if !self.imp().even_height.replace(true) {
            self.queue_resize();
        }
    }

    /// Adds the other texts of the row to the span that is centred: it then runs from the highest top of any
    /// of the labels to the lowest baseline among them, whatever alignment each has inside the row.
    pub fn count_also(&self, labels: &[&gtk::Label]) {
        *self.imp().also.borrow_mut() = labels.iter().map(|label| (*label).clone()).collect();
    }

    /// What the last allocation measured, when `label` is the label this box centres.
    pub fn report(&self, label: &gtk::Label) -> Option<Report> {
        if self.imp().reference.borrow().as_ref() != Some(label) {
            return None;
        }
        self.imp().report.get()
    }

    /// `child` is moved as a whole; `reference` is the label inside it (or the child itself) whose glyphs are
    /// centred in the box, which the parents centre in the row.
    pub fn new(child: &impl IsA<gtk::Widget>, reference: &gtk::Label) -> Self {
        let this: Self = glib::Object::new();
        child.set_parent(&this);
        *this.imp().child.borrow_mut() = Some(child.clone().upcast());
        *this.imp().reference.borrow_mut() = Some(reference.clone());
        this
    }
}

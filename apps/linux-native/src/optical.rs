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
//! its place, reads where the glyphs of a reference label ended up in the list row (the top of their ink and the
//! baseline, from the label's own Pango layout), and offsets the child by what is needed to bring the middle
//! of that span to the middle of the row, where the icon beside it is centred. The offset is a whole number of
//! device pixels, so it is exact at any scale. Fonts, sizes and colours are not touched.

use adw::prelude::*;
use gtk::glib;
use gtk::graphene;
use gtk::gsk;
use gtk::pango;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct OpticalBox {
        pub child: RefCell<Option<gtk::Widget>>,
        pub reference: RefCell<Option<gtk::Label>>,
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
            match self.child.borrow().as_ref() {
                Some(child) if child.is_visible() => child.measure(orientation, for_size),
                _ => (0, 0, -1, -1),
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
            let shift = self.shift();
            if shift != 0.0 {
                let transform = gsk::Transform::new().translate(&graphene::Point::new(0.0, shift));
                child.allocate(width, height, baseline, Some(transform));
            }
        }
    }

    impl OpticalBox {
        /// How far down (in logical pixels, a whole number of device pixels) the child goes to have the middle
        /// of the glyphs on the middle of the row.
        fn shift(&self) -> f32 {
            let obj = self.obj();
            let reference = self.reference.borrow();
            let (Some(label), Some(row)) = (
                reference.as_ref(),
                obj.ancestor(gtk::ListBoxRow::static_type()),
            ) else {
                return 0.0;
            };
            let layout = label.layout();
            let (ink, _) = layout.pixel_extents();
            if ink.width() <= 0 || ink.height() <= 0 || row.height() <= 0 {
                return 0.0;
            }
            let Some(bounds) = label.compute_bounds(&row) else {
                return 0.0;
            };
            // Where the layout starts in the row, then the glyphs' top and the baseline from there.
            let (_, offset) = label.layout_offsets();
            let top = f64::from(bounds.y()) + f64::from(offset);
            let ink_top = top + f64::from(ink.y());
            let baseline = top + f64::from(layout.baseline()) / f64::from(pango::SCALE);
            let delta = f64::from(row.height()) / 2.0 - (ink_top + baseline) / 2.0;
            let scale = f64::from(obj.scale_factor().max(1));
            ((delta * scale).round() / scale) as f32
        }
    }
}

glib::wrapper! {
    /// One child, offset in its place so that the glyphs of one of its labels are centred in the list row.
    pub struct OpticalBox(ObjectSubclass<imp::OpticalBox>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl OpticalBox {
    /// `child` is moved as a whole; `reference` is the label inside it (or the child itself) whose glyphs are
    /// centred in the list row the box is in. Without a list row around it, the box places the child as it is.
    pub fn new(child: &impl IsA<gtk::Widget>, reference: &gtk::Label) -> Self {
        let this: Self = glib::Object::new();
        child.set_parent(&this);
        *this.imp().child.borrow_mut() = Some(child.clone().upcast());
        *this.imp().reference.borrow_mut() = Some(reference.clone());
        this
    }
}

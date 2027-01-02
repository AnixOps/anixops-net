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

/// The baseline of the layout's last line, in Pango units from the layout's top. A row's text block ends there
/// (alignment.md G6), so a wrapped label is centred, and measured, by all its lines.
pub(crate) fn last_baseline(layout: &pango::Layout) -> i32 {
    let mut lines = layout.iter();
    let mut last = lines.baseline();
    while lines.next_line() {
        last = lines.baseline();
    }
    last
}

/// The top and bottom of a label's ink and the baseline of its last line, in the coordinates of `relative_to`.
fn label_glyphs(label: &gtk::Label, relative_to: &gtk::Widget) -> Option<(f64, f64, f64)> {
    let layout = label.layout();
    let (ink, _) = layout.pixel_extents();
    if ink.width() <= 0 || ink.height() <= 0 {
        return None;
    }
    let label_y = f64::from(label.compute_bounds(relative_to)?.y());
    // Where the layout starts in the label, then the glyphs' top and bottom and the baseline from there.
    let (_, offset) = label.layout_offsets();
    let start = label_y + f64::from(offset);
    let ink_top = start + f64::from(ink.y());
    let baseline = start + f64::from(last_baseline(&layout)) / f64::from(pango::SCALE);
    Some((ink_top, ink_top + f64::from(ink.height()), baseline))
}

fn shift_in_pixels(centre: f64, top: f64, baseline: f64, scale: f64) -> f64 {
    ((centre - (top + baseline) / 2.0) * scale).round()
}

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
            let (ink_top, ink_bottom, baseline) = label_glyphs(label, child)?;
            // The glyphs of the other texts of the row count too: the span runs from the highest top of any
            // of them to the lowest baseline, as the eye (and the geometry check) reads the row's text.
            let (mut ink_top, mut ink_bottom, mut baseline) = (ink_top, ink_bottom, baseline);
            for other in self.also.borrow().iter() {
                if !other.is_visible() {
                    continue;
                }
                if let Some((top, bottom, base)) = label_glyphs(other, child) {
                    ink_top = ink_top.min(top);
                    ink_bottom = ink_bottom.max(bottom);
                    baseline = baseline.max(base);
                }
            }
            let scale = f64::from(obj.scale_factor().max(1));
            let desired_centre = f64::from(box_height) / 2.0;
            let shift_px = shift_in_pixels(desired_centre, ink_top, baseline, scale);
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

mod native_row {
    use super::*;

    #[derive(Default)]
    pub struct Layout;

    #[glib::object_subclass]
    impl ObjectSubclass for Layout {
        const NAME: &'static str = "AnixOpticalRowLayout";
        type Type = super::OpticalRowLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Layout {}

    impl LayoutManagerImpl for Layout {
        fn request_mode(&self, row: &gtk::Widget) -> gtk::SizeRequestMode {
            row.first_child()
                .map(|child| child.request_mode())
                .unwrap_or(gtk::SizeRequestMode::ConstantSize)
        }

        fn measure(
            &self,
            row: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            match row.first_child().filter(|child| child.should_layout()) {
                Some(child) => child.measure(orientation, for_size),
                None => (0, 0, -1, -1),
            }
        }

        fn allocate(&self, row: &gtk::Widget, width: i32, height: i32, baseline: i32) {
            let Some(child) = row.first_child().filter(|child| child.should_layout()) else {
                return;
            };
            child.allocate(width, height, baseline, None);
            let Some((top, base)) = text_span(row) else {
                return;
            };
            let Some(bounds) = row.compute_bounds(row) else {
                return;
            };
            let centre = f64::from(bounds.y()) + f64::from(bounds.height()) / 2.0;
            let scale = f64::from(row.scale_factor().max(1));
            let shift = shift_in_pixels(centre, top, base, scale) / scale;
            if shift != 0.0 {
                let transform =
                    gsk::Transform::new().translate(&graphene::Point::new(0.0, shift as f32));
                child.allocate(width, height, baseline, Some(transform));
            }
        }
    }

    fn text_span(row: &gtk::Widget) -> Option<(f64, f64)> {
        let (mut top, mut baseline) = (f64::INFINITY, f64::NEG_INFINITY);
        visit_widgets(row, &mut |widget| {
            let Some(label) = widget.downcast_ref::<gtk::Label>().filter(|label| {
                label.is_visible()
                    && label.opacity() >= 0.5
                    && (label.has_css_class("title") || label.has_css_class("subtitle"))
            }) else {
                return;
            };
            if let Some((label_top, _, label_baseline)) = label_glyphs(label, row) {
                top = top.min(label_top);
                baseline = baseline.max(label_baseline);
            }
        });
        if let Some(input) =
            entry_text(row).filter(|input| input.opacity() >= 0.5 && input.text_length() > 0)
        {
            // The native entry puts the title above its value. Only the value's baseline is
            // needed, so measuring the row never requires reading the text of the field.
            baseline = baseline.max(input_baseline(&input, row)?);
        }
        top.is_finite().then_some((top, baseline))
    }

    fn input_baseline(input: &gtk::Text, row: &gtk::Widget) -> Option<f64> {
        let bounds = input.compute_bounds(row)?;
        let allocated = input.baseline();
        if allocated >= 0 {
            return Some(f64::from(bounds.y()) + f64::from(allocated));
        }
        // Without an allocated baseline, a single line sits in the centre of the input's content area.
        #[allow(deprecated)]
        let pad = input.style_context().padding();
        let layout = input.create_pango_layout(Some("M"));
        let ascent = f64::from(layout.baseline()) / f64::from(pango::SCALE);
        let room = f64::from(bounds.height()) - f64::from(pad.top()) - f64::from(pad.bottom());
        let line_top = f64::from(pad.top()) + (room - f64::from(layout.pixel_size().1)) / 2.0;
        Some(f64::from(bounds.y()) + line_top + ascent)
    }
}

glib::wrapper! {
    pub struct OpticalRowLayout(ObjectSubclass<native_row::Layout>) @extends gtk::LayoutManager;
}

fn entry_text(row: &gtk::Widget) -> Option<gtk::Text> {
    row.downcast_ref::<adw::EntryRow>()
        .and_then(gtk::prelude::EditableExt::delegate)
        .and_then(|editable| editable.downcast::<gtk::Text>().ok())
}

fn visit_widgets(widget: &gtk::Widget, visit: &mut impl FnMut(&gtk::Widget)) {
    visit(widget);
    let mut child = widget.first_child();
    while let Some(current) = child {
        visit_widgets(&current, visit);
        child = current.next_sibling();
    }
}

/// Centres native preference rows without changing their widget trees or their controls.
pub(crate) fn centre_preference_rows(groups: &[&adw::PreferencesGroup]) {
    for group in groups {
        visit_widgets(group.upcast_ref(), &mut |widget| {
            if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
                let layout: OpticalRowLayout = glib::Object::new();
                row.set_layout_manager(Some(layout));
                if let Some(input) = entry_text(widget) {
                    let weak_row = row.downgrade();
                    let relayout = move |_: &gtk::Text| {
                        if let Some(row) = weak_row.upgrade() {
                            row.queue_allocate();
                        }
                    };
                    input.connect_changed(relayout.clone());
                    // The entry fades the value in as its title floats up.
                    input.connect_opacity_notify(relayout);
                }
            }
        });
    }
}

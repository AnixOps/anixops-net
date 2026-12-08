//! The overview page's panels under the counters: the speed chart and its peak, the subscription in use and its
//! update button, the delay of fixed sites with the button that measures again, the exit address and the delay of
//! a site reached around the proxy, and the lists made from the open connections. What they say is decided in
//! [`crate::overview_panels`]; this asks the core for it on its own once a second and draws it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use client_window::{CoreLink, LinkState};
use gtk::{gio, glib};
use serde_json::{json, Value};

use crate::connections;
use crate::overview::{Overview, State};
use crate::overview_page::KeyValue;
use crate::overview_panels::{self as panels, Probe, Usage};
use crate::subscriptions::Subscription;
use crate::Language;

/// How long the core gets to say how things are. It only reads its own state for this.
const ASK_PATIENCE: Duration = Duration::from_secs(10);
/// How long the core gets to update a subscription, or to time a site through a node.
const SLOW_PATIENCE: Duration = Duration::from_secs(120);
/// How often the panels ask again, in seconds.
const REFRESH_SECONDS: u32 = 1;
/// How many seconds pass between two questions about the subscription.
const SUBSCRIPTION_EVERY: u32 = 5;
/// How high the chart is, in logical pixels.
const CHART_HEIGHT: i32 = 72;

/// The panels, to put into the page's column.
pub struct OverviewPanels {
    inner: Rc<Inner>,
}

struct Inner {
    language: Language,
    link: Arc<CoreLink>,
    root: gtk::Box,
    peak: KeyValue,
    chart: gtk::DrawingArea,
    /// What the chart draws: download and upload as heights between 0 and 1.
    heights: Rc<RefCell<(Vec<f64>, Vec<f64>)>>,
    subscription: KeyValue,
    update: gtk::Button,
    update_error: gtk::Label,
    retest: gtk::Button,
    delay_list: gtk::ListBox,
    egress_ip: KeyValue,
    direct: KeyValue,
    top_traffic: gtk::ListBox,
    top_apps: gtk::ListBox,
    egress_split: gtk::ListBox,
    recent: gtk::ListBox,

    /// The overview as the page last got it.
    latest: RefCell<Option<Overview>>,
    history: RefCell<panels::History>,
    subscription_state: RefCell<Option<Subscription>>,
    updating: Cell<bool>,
    update_failure: RefCell<Option<String>>,
    probe: RefCell<Option<Probe>>,
    probing: Cell<bool>,
    delays: RefCell<BTreeMap<String, Option<u64>>>,
    testing: Cell<bool>,
    usage: RefCell<Option<Usage>>,
    asking: Cell<bool>,
    last_state: Cell<Option<State>>,
    ticks: Cell<u32>,
    /// Counts the times the link to the core came back: an answer asked of a core that went away is dropped.
    era: Cell<u32>,
    was_up: Cell<bool>,
    /// What each list holds now, so that a list is rebuilt only when it changes.
    drawn: RefCell<BTreeMap<&'static str, String>>,
}

/// A group of rows drawn as the page draws its others: a boxed list.
fn boxed(rows: &[&gtk::ListBoxRow]) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    for row in rows {
        list.append(*row);
    }
    list
}

/// A list of rows that is named for what it lists. A screen reader says "Top traffic, list".
fn named_list(name: &str) -> gtk::ListBox {
    let list = boxed(&[]);
    list.set_valign(gtk::Align::Start);
    list.update_property(&[gtk::accessible::Property::Label(name)]);
    list
}

/// A small heading over a group.
fn heading(title: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.add_css_class("heading");
    label
}

/// A flat button with only a picture: what it does is its name to a screen reader and its tooltip.
fn icon_button(icon: &str, says: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_valign(gtk::Align::Center);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(says));
    button.update_property(&[gtk::accessible::Property::Label(says)]);
    button
}

/// Keeps a long name from widening the page: the name is cut with an ellipsis.
fn trim(row: &KeyValue) {
    if let Some(name) = row.line.first_child().and_downcast::<gtk::Label>() {
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_max_width_chars(32);
    }
    row.value.set_ellipsize(gtk::pango::EllipsizeMode::End);
    row.value.set_max_width_chars(28);
}

/// Puts the lines into a list, unless it holds just these.
fn fill(
    drawn: &RefCell<BTreeMap<&'static str, String>>,
    key: &'static str,
    list: &gtk::ListBox,
    rows: &[(String, String)],
    empty: &str,
) {
    let placeholder = [(empty.to_owned(), String::new())];
    let rows = if rows.is_empty() {
        &placeholder[..]
    } else {
        rows
    };
    let signature = rows
        .iter()
        .map(|(name, value)| format!("{name}\t{value}"))
        .collect::<Vec<_>>()
        .join("\n");
    if drawn.borrow().get(key) == Some(&signature) {
        return;
    }
    drawn.borrow_mut().insert(key, signature);
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    for (index, (name, value)) in rows.iter().enumerate() {
        let row = KeyValue::new(name, index > 0);
        row.value.set_label(value);
        trim(&row);
        list.append(&row.root);
    }
}

impl OverviewPanels {
    pub fn new(language: Language, link: Arc<CoreLink>) -> Self {
        let text = |id: &str| client_strings::text(language, id);

        // The speed: its peak and the chart of the last two minutes.
        let peak = KeyValue::new(text("overview.traffic_peak"), false);
        let heights: Rc<RefCell<(Vec<f64>, Vec<f64>)>> = Rc::default();
        let chart = gtk::DrawingArea::new();
        chart.set_content_height(CHART_HEIGHT);
        chart.set_hexpand(true);
        chart.set_accessible_role(gtk::AccessibleRole::Img);
        chart.update_property(&[gtk::accessible::Property::Label(text(
            "overview.traffic_chart",
        ))]);
        chart.set_draw_func({
            let heights = Rc::clone(&heights);
            move |area, cr, width, height| {
                let color = area.color();
                let heights = heights.borrow();
                let (width, height) = (f64::from(width), f64::from(height));
                // Upload under download, both on the scale of the highest speed.
                for (values, alpha) in [(&heights.1, 0.4_f64), (&heights.0, 1.0_f64)] {
                    if values.len() < 2 {
                        continue;
                    }
                    cr.set_source_rgba(
                        f64::from(color.red()),
                        f64::from(color.green()),
                        f64::from(color.blue()),
                        alpha * f64::from(color.alpha()),
                    );
                    cr.set_line_width(2.0);
                    for (index, value) in values.iter().enumerate() {
                        // The newest sample is at the right edge; the chart fills from there.
                        let x = width * (panels::CAPACITY - values.len() + index) as f64
                            / (panels::CAPACITY - 1) as f64;
                        let y = height - 1.0 - value * (height - 2.0);
                        if index == 0 {
                            cr.move_to(x, y);
                        } else {
                            cr.line_to(x, y);
                        }
                    }
                    let _ = cr.stroke();
                }
            }
        });
        let chart_row = gtk::ListBoxRow::new();
        chart_row.set_activatable(false);
        chart_row.set_focusable(false);
        chart_row.add_css_class("anx-keyvalue");
        // The row says what it holds; the name stays the chart's own, so that only one node carries it.
        chart_row.update_property(&[gtk::accessible::Property::Description(text(
            "overview.traffic_chart",
        ))]);
        let chart_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        chart_box.set_margin_top(12);
        chart_box.set_margin_bottom(12);
        chart_box.set_margin_start(12);
        chart_box.set_margin_end(12);
        chart_box.append(&chart);
        let chart_outer = gtk::Overlay::new();
        chart_outer.set_child(Some(&chart_box));
        let chart_line = gtk::Separator::new(gtk::Orientation::Horizontal);
        chart_line.set_valign(gtk::Align::Start);
        chart_line.set_can_target(false);
        chart_line.set_margin_start(12);
        chart_outer.add_overlay(&chart_line);
        chart_row.set_child(Some(&chart_outer));
        let speed_group = boxed(&[&peak.root, &chart_row]);

        // The subscription in use, with the button that downloads it again.
        let subscription = KeyValue::new(text("overview.subscription"), false);
        trim(&subscription);
        let update = icon_button(
            "view-refresh-symbolic",
            text("overview.subscription_update"),
        );
        subscription.line.append(&update);
        let update_error = gtk::Label::new(None);
        update_error.set_xalign(0.0);
        update_error.set_wrap(true);
        update_error.set_selectable(true);
        update_error.add_css_class("error");
        update_error.add_css_class("caption");
        update_error.set_visible(false);
        let subscription_group = boxed(&[&subscription.root]);
        let subscription_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        subscription_section.append(&heading(text("overview.subscription")));
        subscription_section.append(&subscription_group);
        subscription_section.append(&update_error);

        // The delay of the fixed sites, and what the exit and the direct path look like.
        let retest = icon_button("view-refresh-symbolic", text("overview.delay_retest"));
        let delay_head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let delay_title = heading(text("overview.delay"));
        delay_title.set_hexpand(true);
        delay_head.append(&delay_title);
        delay_head.append(&retest);
        let delay_list = named_list(text("overview.delay"));
        let egress_ip = KeyValue::new(text("overview.egress_ip"), false);
        let direct = KeyValue::new(text("overview.direct_probe"), true);
        let path_group = boxed(&[&egress_ip.root, &direct.root]);
        let delay_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        delay_section.append(&delay_head);
        delay_section.append(&delay_list);
        delay_section.append(&path_group);

        let top_traffic = named_list(text("overview.top_traffic"));
        let top_apps = named_list(text("overview.top_apps"));
        let egress_split = named_list(text("overview.egress_split"));
        let recent = named_list(text("overview.recent"));
        let section = |title: &str, list: &gtk::ListBox| {
            let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
            section.append(&heading(title));
            section.append(list);
            section
        };

        let root = gtk::Box::new(gtk::Orientation::Vertical, 24);
        root.append(&speed_group);
        root.append(&subscription_section);
        root.append(&delay_section);
        root.append(&section(text("overview.top_traffic"), &top_traffic));
        root.append(&section(text("overview.top_apps"), &top_apps));
        root.append(&section(text("overview.egress_split"), &egress_split));
        root.append(&section(text("overview.recent"), &recent));

        let inner = Rc::new(Inner {
            language,
            link,
            root,
            peak,
            chart,
            heights,
            subscription,
            update,
            update_error,
            retest,
            delay_list,
            egress_ip,
            direct,
            top_traffic,
            top_apps,
            egress_split,
            recent,
            latest: RefCell::new(None),
            history: RefCell::new(panels::History::default()),
            subscription_state: RefCell::new(None),
            updating: Cell::new(false),
            update_failure: RefCell::new(None),
            probe: RefCell::new(None),
            probing: Cell::new(false),
            delays: RefCell::new(BTreeMap::new()),
            testing: Cell::new(false),
            usage: RefCell::new(None),
            asking: Cell::new(false),
            last_state: Cell::new(None),
            ticks: Cell::new(0),
            era: Cell::new(0),
            was_up: Cell::new(false),
            drawn: RefCell::new(BTreeMap::new()),
        });
        Inner::connect(&inner);
        inner.draw();
        Self { inner }
    }

    /// The panels, to put into the page.
    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    /// Takes the overview the page was given; what depends on it is drawn at the next tick.
    pub fn show(&self, overview: Option<&Overview>) {
        let changed = *self.inner.latest.borrow() != overview.cloned();
        if changed {
            *self.inner.latest.borrow_mut() = overview.cloned();
            self.inner.draw_buttons();
        }
    }
}

impl Inner {
    fn connect(me: &Rc<Self>) {
        me.update.connect_clicked({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.update_subscription();
                }
            }
        });
        me.retest.connect_clicked({
            let me = Rc::downgrade(me);
            move |_| {
                if let Some(me) = me.upgrade() {
                    me.test_delays();
                    me.run_probe();
                }
            }
        });
        glib::timeout_add_seconds_local(REFRESH_SECONDS, {
            let me = Rc::downgrade(me);
            move || match me.upgrade() {
                Some(me) => {
                    me.tick();
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            }
        });
    }

    fn text(&self, id: &str) -> &'static str {
        client_strings::text(self.language, id)
    }

    /// Asks the core on another thread; the answer is awaited on the interface's own.
    fn ask(
        &self,
        command: &'static str,
        args: Value,
        patience: Duration,
    ) -> impl std::future::Future<Output = Result<Value, String>> {
        let link = Arc::clone(&self.link);
        let task = gio::spawn_blocking(move || link.ask(command, args, patience));
        async move {
            task.await
                .unwrap_or_else(|_| Err("the question did not finish".to_owned()))
        }
    }

    fn connected(&self) -> bool {
        self.latest
            .borrow()
            .as_ref()
            .is_some_and(|overview| overview.state == State::Connected)
    }

    /// Whether there is a node in use to time the sites through.
    fn testable(&self) -> bool {
        matches!(
            self.latest.borrow().as_ref(),
            Some(Overview {
                state: State::Connected,
                node_id: Some(_),
                ..
            })
        )
    }

    fn tick(self: &Rc<Self>) {
        let up = matches!(self.link.state(), LinkState::Connected { .. });
        if !up {
            if self.was_up.replace(false) {
                self.forget();
            }
            self.draw();
            return;
        }
        self.was_up.set(true);
        let latest = self.latest.borrow().clone();
        let state = latest.as_ref().map(|overview| overview.state);
        if state != self.last_state.get() {
            self.last_state.set(state);
            self.history.borrow_mut().clear();
            self.delays.borrow_mut().clear();
            *self.usage.borrow_mut() = None;
            if state.is_some() {
                self.run_probe();
                if state == Some(State::Connected) {
                    self.test_delays();
                }
            }
        }
        if let Some(traffic) = latest.and_then(|overview| overview.traffic) {
            self.history
                .borrow_mut()
                .add(traffic.upload_rate, traffic.download_rate);
        }
        self.fetch_usage();
        let tick = self.ticks.get();
        self.ticks.set(tick.wrapping_add(1));
        if tick.is_multiple_of(SUBSCRIPTION_EVERY) {
            self.fetch_subscription();
        }
        self.draw();
    }

    /// Forgets what a core that is gone said.
    fn forget(&self) {
        self.era.set(self.era.get() + 1);
        self.history.borrow_mut().clear();
        *self.subscription_state.borrow_mut() = None;
        *self.update_failure.borrow_mut() = None;
        self.updating.set(false);
        *self.probe.borrow_mut() = None;
        self.delays.borrow_mut().clear();
        self.testing.set(false);
        *self.usage.borrow_mut() = None;
        self.last_state.set(None);
        self.ticks.set(0);
    }

    fn fetch_usage(self: &Rc<Self>) {
        if self.asking.get() || !self.connected() {
            return;
        }
        self.asking.set(true);
        let era = self.era.get();
        let task = self.ask(connections::COMMAND, connections::args(""), ASK_PATIENCE);
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            let answer = task.await;
            me.asking.set(false);
            if let Ok(answer) = answer {
                if me.era.get() == era && me.connected() {
                    *me.usage.borrow_mut() =
                        Some(panels::usage(me.language, &connections::read(&answer)));
                    me.draw();
                }
            }
        });
    }

    fn fetch_subscription(self: &Rc<Self>) {
        let era = self.era.get();
        let task = self.ask(crate::subscriptions::COMMAND, json!({}), ASK_PATIENCE);
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            if let Ok(answer) = task.await {
                if me.era.get() == era {
                    *me.subscription_state.borrow_mut() = panels::read_subscription(&answer);
                    me.draw();
                }
            }
        });
    }

    fn update_subscription(self: &Rc<Self>) {
        if self.updating.get() {
            return;
        }
        self.updating.set(true);
        *self.update_failure.borrow_mut() = None;
        self.draw();
        let era = self.era.get();
        let task = self.ask(panels::UPDATE, json!({}), SLOW_PATIENCE);
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            let answer = task.await;
            if me.era.get() != era {
                return;
            }
            me.updating.set(false);
            *me.update_failure.borrow_mut() = answer.err();
            me.fetch_subscription();
            me.draw();
        });
    }

    /// Times each fixed site through the node in use, one after the other; each answer is drawn as it comes.
    fn test_delays(self: &Rc<Self>) {
        let node = match self.latest.borrow().as_ref() {
            Some(Overview {
                state: State::Connected,
                node_id: Some(node),
                ..
            }) => node.clone(),
            _ => return,
        };
        if self.testing.get() {
            return;
        }
        self.testing.set(true);
        self.delays.borrow_mut().clear();
        self.draw();
        let era = self.era.get();
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            for site in panels::SITES {
                let answer = me
                    .ask(
                        panels::DELAY,
                        panels::delay_args(&node, site.url),
                        SLOW_PATIENCE,
                    )
                    .await;
                if me.era.get() != era {
                    return;
                }
                // A site that cannot be timed is a site that did not answer.
                let measured = answer.ok().and_then(|answer| panels::read_delay(&answer));
                me.delays
                    .borrow_mut()
                    .insert(site.name.to_owned(), measured);
                me.draw();
            }
            me.testing.set(false);
            me.draw();
        });
    }

    /// Asks which address the sites see and how long a site reached around the proxy takes.
    fn run_probe(self: &Rc<Self>) {
        if self.probing.get() {
            return;
        }
        self.probing.set(true);
        let era = self.era.get();
        let connected = self.connected();
        let task = self.ask(panels::PROBE, panels::probe_args(connected), SLOW_PATIENCE);
        let me = Rc::clone(self);
        glib::spawn_future_local(async move {
            let answer = task.await;
            me.probing.set(false);
            if me.era.get() == era {
                if let Ok(answer) = answer {
                    *me.probe.borrow_mut() = Some(panels::read_probe(&answer));
                }
                me.draw();
            }
        });
    }

    /// The buttons: the update button waits while an update is out, the test button needs a node in use.
    fn draw_buttons(&self) {
        let up = matches!(self.link.state(), LinkState::Connected { .. });
        let card = panels::show_subscription(
            self.language,
            self.subscription_state.borrow().as_ref(),
            self.updating.get(),
        );
        self.update.set_sensitive(up && card.can_update);
        self.retest
            .set_sensitive(up && self.testable() && !self.testing.get());
    }

    fn draw(&self) {
        let language = self.language;
        self.peak
            .value
            .set_label(&panels::peak(language, &self.history.borrow()));
        *self.heights.borrow_mut() = panels::chart(&self.history.borrow());
        self.chart.queue_draw();

        let card = panels::show_subscription(
            language,
            self.subscription_state.borrow().as_ref(),
            self.updating.get(),
        );
        self.subscription.value.set_label(&card.title);
        self.subscription.set_detail(&card.details);
        let failure = self.update_failure.borrow().clone().or(card.error);
        self.update_error
            .set_label(failure.as_deref().unwrap_or_default());
        self.update_error.set_visible(failure.is_some());

        let probe = self.probe.borrow();
        self.egress_ip
            .value
            .set_label(&panels::exit_ip(probe.as_ref()));
        self.direct
            .value
            .set_label(&panels::direct_delay(language, probe.as_ref()));
        drop(probe);

        let empty = self.text("overview.list.empty");
        let delays = self.delays.borrow();
        let delay_rows = if delays.is_empty() && !self.testable() {
            vec![(self.text("overview.delay.idle").to_owned(), String::new())]
        } else {
            panels::delay_rows(language, &delays)
        };
        drop(delays);
        fill(&self.drawn, "delay", &self.delay_list, &delay_rows, empty);
        let usage = self.usage.borrow();
        let usage = usage.as_ref();
        let none: Vec<(String, String)> = Vec::new();
        fill(
            &self.drawn,
            "top_traffic",
            &self.top_traffic,
            usage.map_or(&none, |usage| &usage.top_traffic),
            empty,
        );
        fill(
            &self.drawn,
            "top_apps",
            &self.top_apps,
            usage.map_or(&none, |usage| &usage.top_apps),
            empty,
        );
        fill(
            &self.drawn,
            "egress_split",
            &self.egress_split,
            usage.map_or(&none, |usage| &usage.egress_split),
            empty,
        );
        fill(
            &self.drawn,
            "recent",
            &self.recent,
            usage.map_or(&none, |usage| &usage.recent),
            empty,
        );
        self.draw_buttons();
    }
}

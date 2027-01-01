//! The window: a sidebar with the pages and the page that is chosen, in GTK 4 and libadwaita.
//!
//! The layout is libadwaita's own (a split view that folds into one column on a narrow window), the colours
//! are the system's with the brand's accent on top, and every sentence comes from the shared catalogue.
//!
//! The engine is not in this process. It runs in the daemon, which the window reaches over the daemon's
//! socket (`client-window`); the foot of the sidebar says whether the daemon answers.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use adw::prelude::*;
use client_session::session::LocalSession;
use client_session::system_proxy::Desktop;
use client_window::{CoreLink, LinkOptions, LinkState, WindowEnd};
use gtk::{gdk, gio, glib};
use relm4::{ComponentParts, ComponentSender, RelmApp, SimpleComponent};
use serde_json::{json, Value};

use crate::activity_page::ActivityPage;
use crate::app_mode::{self, AppMode, AppPrefs};
use crate::checkup;
use crate::connection_list;
use crate::connections;
use crate::extensions_page::ExtensionsPage;
use crate::groups::{self, Choice, Group};
use crate::launch::{Appearance, Launch};
use crate::layout_dump::{self, Meta};
use crate::mesh::{self, Answers as MeshAnswers, Link as MeshLink, Query as MeshQuery};
use crate::mesh_own::{Outcome, Region as MeshRegion, Request as MeshRequest};
use crate::mesh_page::{Asked as MeshAsked, MeshPage};
use crate::network::{self as net, Change as NetworkChange};
use crate::node::{self, Details, Draft};
use crate::node_dialog::Wish;
use crate::overview::{self, Overview, Pending, Press};
use crate::overview_page::OverviewPage;
use crate::proxies::{self, Action, Busy, Proxies, View};
use crate::proxies_page::{Asked, ProxiesPage};
use crate::requests_page::RequestsPage;
use crate::rules::Tab as RulesTab;
use crate::rules_page::{self, RulesPage};
use crate::sections::{self, Section};
use crate::settings::UiPrefs;
use crate::settings_window::Opener;
use crate::subscriptions::{self, Change, Subscription};
use crate::{Language, APP_ID};

mod helpers;
mod messages;
mod shell_impl;

use self::helpers::*;
use self::messages::*;

const BRAND_LIGHT: &str = include_str!("../data/brand-light.css");
const BRAND_DARK: &str = include_str!("../data/brand-dark.css");
/// The style classes of the mesh page, in the brand's colour names.
const MESH_STYLE: &str = include_str!("../data/mesh.css");

/// The usual size of the window, in logical pixels.
const DEFAULT_SIZE: (i32, i32) = (1080, 720);
/// Below this width the sidebar and the page no longer fit side by side.
const NARROW: f64 = 640.0;
/// How long the window is left to settle (first layout, icons, fonts) before it is drawn into a file.
const SETTLE: Duration = Duration::from_millis(800);
/// How long a screenshot waits, after `SETTLE`, for the window to be given a size. A cold first start
/// on a busy machine can map the window later than `SETTLE`.
const SIZE_PATIENCE: Duration = Duration::from_secs(15);
/// How often a screenshot looks again whether the window has a size.
const SIZE_POLL: Duration = Duration::from_millis(100);
/// The least a screenshot waits for the window to be painted, when the deadline for its size has gone by.
const PAINT_PATIENCE: Duration = Duration::from_secs(5);
/// How often the overview is asked for again, in seconds.
const REFRESH_SECONDS: u32 = 1;
/// How long the core gets to say how things are. It only reads its own state for this.
const ASK_PATIENCE: Duration = Duration::from_secs(10);
/// How long the core gets to connect or disconnect: starting the engine can mean downloading rule lists.
const PRESS_PATIENCE: Duration = Duration::from_secs(120);
/// How long the core gets to test a list of nodes: a node that does not answer takes seconds, and a
/// subscription can have thousands.
/// A checkup runs latency rounds and, when asked, a download of several seconds; the daemon answers when
/// it is over.
const CHECKUP_PATIENCE: Duration = Duration::from_secs(120);
const TEST_PATIENCE: Duration = Duration::from_secs(1800);

/// Set when the window was asked for a screenshot and could not make it.
static FAILED: AtomicBool = AtomicBool::new(false);

/// Shows the window and returns when it is closed. `false` means a screenshot was asked for and not made.
pub fn run(launch: Launch) -> bool {
    if !launch.links.is_empty() {
        crate::app_links_page::hand_over(&launch.links, launch.socket.clone());
    }
    let mut flags = gio::ApplicationFlags::empty();
    if launch.screenshot.is_some() || launch.page != crate::sections::OVERVIEW || launch.settings {
        // A screenshot, or a window that opens on a page of its own choice (a test's), is its own window, also while
        // the user's window is open.
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let application = adw::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();
    // The options are read by `Launch`; GTK gets none of them.
    RelmApp::from_app(application)
        .with_args(vec![APP_ID.to_owned()])
        .run::<Shell>(launch);
    !FAILED.load(Ordering::SeqCst)
}

/// The language for this desktop session.
fn desktop_language() -> Language {
    glib::language_names()
        .first()
        .map(|name| Language::preferred(name))
        .unwrap_or(Language::English)
}

struct Shell {
    language: Language,
    /// How the app is used (proxy or network debugging): which rows the sidebar offers. Shared with the settings
    /// window, which changes it.
    mode: Rc<Cell<AppMode>>,
    /// A confirmation of an AI tool's action is on the screen: one at a time.
    confirming: Rc<Cell<bool>>,
    /// The place of the page that is shown in [`sections::ALL`].
    current: usize,
    /// Whether the daemon answers.
    core: LinkState,
    /// Keeps looking for the daemon for as long as the window lives.
    link: Arc<CoreLink>,
    /// The overview as the daemon last described it; `None` while it does not answer.
    overview: Option<Overview>,
    /// The routing mode and TUN mode as the daemon last said them; `None` while it does not answer.
    network: Option<net::Network>,
    /// A change of either is out: what the user chose stands on the page, and the daemon's answers wait.
    network_busy: bool,
    /// Changes the user made while the page could not take them (a change or the connect button is still
    /// out); sent in order once it can, so a click is never lost.
    network_waiting: Vec<NetworkChange>,
    /// Counts the changes sent and answered; an answer about the network that was asked under an older
    /// count is stale and ignored, or it would put the state from before a change back on the page.
    network_epoch: u64,
    /// Why the last change of either did not work.
    network_failure: Option<String>,
    /// A question about the overview is out; the next one waits for its answer.
    refreshing: Arc<AtomicBool>,
    /// Why the last refresh got no answer.
    trouble: Option<String>,
    /// What the user pressed that the daemon has not finished.
    pending: Pending,
    /// Why the last press did not work.
    failure: Option<String>,
    /// The node list as the daemon last described it; `None` while it does not answer.
    proxies: Option<Proxies>,
    /// What the user searches the node list for.
    query: String,
    /// A question about the node list is out; the next one waits for its answer.
    listing: Arc<AtomicBool>,
    /// Why the last question about the node list got no answer.
    list_trouble: Option<String>,
    /// What the user asked for on the proxies page that the daemon has not finished.
    busy: Busy,
    /// Why the last thing asked for on the proxies page did not work.
    list_failure: Option<String>,
    /// What narrows and orders the nodes the page shows.
    view: View,
    /// What the last check of the profile or choice of the fastest node said.
    proxy_result: Option<String>,
    /// Whether the daemon sends all traffic directly; `None` while it does not say.
    direct_egress: Option<bool>,
    /// A question about that is out; the next one waits for its answer.
    egressing: Arc<AtomicBool>,
    /// The subscriptions as the daemon last described them; `None` while it does not say.
    subscriptions: Option<Vec<Subscription>>,
    /// A question about the subscriptions is out; the next one waits for its answer.
    subscribing: Arc<AtomicBool>,
    /// The subscriptions the daemon is still downloading, renaming or removing.
    changing: Vec<String>,
    /// The policy groups as the daemon last described them; `None` while it does not say.
    groups: Option<Vec<Group>>,
    /// A question about the policy groups is out; the next one waits for its answer.
    grouping: Arc<AtomicBool>,
    /// The policy groups the daemon is still choosing a member for.
    choosing: Vec<String>,
    /// The node whose dialog is shown, as the daemon last described it.
    node: Option<Details>,
    /// Whether the daemon is saving or removing that node, and why the last time it could not.
    node_busy: bool,
    node_problem: Option<String>,
    /// The checkup of that node, and the number of the last one asked for: the answer for a dialog that
    /// has closed since is dropped.
    checkup: checkup::Shown,
    checkups: u32,
    /// Set until the details of the list's first node were asked for, when the window was started to
    /// show them.
    first_node: bool,
    /// Whether the list of open connections is shown, what it is searched for, and the connections as the
    /// daemon last described them.
    watching: bool,
    connection_query: String,
    connections: Option<connections::List>,
    /// A question about the connections is out; the next one waits for its answer.
    counting: Arc<AtomicBool>,
    /// The connections the daemon is still closing, and whether it is closing all of them.
    closing: Vec<u64>,
    closing_all: bool,
    /// How many subscriptions the daemon took in for this window; the link's box empties at each.
    imports: u32,
    /// Counts the changes of the link to the daemon, so that the answer to something asked of a daemon
    /// that has gone since is not taken for the present one's.
    era: u32,
    /// The mesh page's state.
    mesh: MeshState,
    /// Set while a screenshot of the mesh page still waits for what it is to show (the page's answers).
    waiting: Arc<AtomicBool>,
}

struct ShellWidgets {
    pages: gtk::ListBox,
    footer: gtk::ListBox,
    content: adw::NavigationPage,
    /// The overview page, or the placeholder of a page that is not built yet.
    stack: gtk::Stack,
    overview: OverviewPage,
    proxies: ProxiesPage,
    extensions: ExtensionsPage,
    mesh: MeshPage,
    /// Held so the page and its timers live as long as the window.
    #[allow(dead_code)]
    activity: ActivityPage,
    #[allow(dead_code)]
    requests: RequestsPage,
    rules: RulesPage,
    /// The dot of the mesh row in the sidebar, shown while a notice stands.
    mesh_dot: gtk::Image,
    /// The value of [`Shell::imports`] at which the link's box was last emptied.
    emptied: u32,
    core: gtk::Label,
    /// Opens the settings window, a window of its own (the menu and Ctrl+,).
    settings: std::rc::Rc<Opener>,
    /// The page's name over the page, with the line under it (the node count on the proxies page).
    title: adw::WindowTitle,
    /// The connection switch at the foot of the sidebar, and the dot beside it.
    connect: gtk::Switch,
    connect_dot: gtk::Image,
    /// Set while the window itself moves the switch, so that this is not taken for the user pressing it.
    syncing: Rc<Cell<bool>>,
    /// Set while the window puts the chosen page on the sidebar, which the sidebar does not report as a click.
    paging: Rc<Cell<bool>>,
    /// The line of the status bar under the page.
    status_bar: gtk::Label,
    /// Over the page while the daemon is of another version than the window; the actions stay available.
    mismatch: adw::Banner,
}

/// The names of the two things the page area shows.
const OVERVIEW_PAGE: &str = "overview";
const PROXIES_PAGE: &str = "proxies";
const EXTENSIONS_PAGE: &str = "extensions";
const MESH_PAGE: &str = "mesh";
const ACTIVITY_PAGE: &str = "activity";
const REQUESTS_PAGE: &str = "requests";
const RULES_PAGE: &str = "rules";

impl SimpleComponent for Shell {
    type Init = Launch;
    type Input = Show;
    type Output = ();
    type Root = adw::ApplicationWindow;
    type Widgets = ShellWidgets;

    fn init_root() -> Self::Root {
        adw::ApplicationWindow::builder()
            .default_width(DEFAULT_SIZE.0)
            .default_height(DEFAULT_SIZE.1)
            .width_request(360)
            .height_request(294)
            .build()
    }

    fn init(
        launch: Self::Init,
        window: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        // What the settings window saved applies where the command line says nothing.
        let saved = UiPrefs::load();
        let appearance = match launch.appearance {
            Appearance::System => saved.appearance,
            chosen => chosen,
        };
        // How the app is used, as it was left; someone who used the app before there were modes keeps the proxy.
        let app_prefs =
            AppPrefs::load().settle_existing(UiPrefs::path().is_some_and(|path| path.exists()));
        let asks = app_mode::asks_on_start(
            launch.socket.is_some(),
            launch.screenshot.is_some(),
            launch.first_run,
        );
        let mode = app_prefs.mode_in_use();
        let start_page = if launch.page == sections::OVERVIEW && !launch.settings {
            app_mode::home(mode)
        } else {
            launch.page
        };
        let model = Shell {
            mode: Rc::new(Cell::new(mode)),
            confirming: Rc::new(Cell::new(false)),
            language: launch
                .language
                .or(saved.language)
                .unwrap_or_else(desktop_language),
            current: sections::position(start_page).unwrap_or(0),
            core: LinkState::Connecting,
            link: Arc::new(link(launch.socket.clone(), &sender)),
            overview: None,
            network: None,
            network_busy: false,
            network_waiting: Vec::new(),
            network_epoch: 0,
            network_failure: None,
            refreshing: Arc::new(AtomicBool::new(false)),
            trouble: None,
            pending: Pending::Nothing,
            failure: None,
            proxies: None,
            query: String::new(),
            listing: Arc::new(AtomicBool::new(false)),
            list_trouble: None,
            busy: Busy::default(),
            list_failure: None,
            view: View::default(),
            proxy_result: None,
            direct_egress: None,
            egressing: Arc::new(AtomicBool::new(false)),
            subscriptions: None,
            subscribing: Arc::new(AtomicBool::new(false)),
            changing: Vec::new(),
            groups: None,
            grouping: Arc::new(AtomicBool::new(false)),
            choosing: Vec::new(),
            node: None,
            node_busy: false,
            node_problem: None,
            checkup: checkup::Shown::default(),
            checkups: 0,
            first_node: launch.node,
            watching: false,
            connection_query: String::new(),
            connections: None,
            counting: Arc::new(AtomicBool::new(false)),
            closing: Vec::new(),
            closing_all: false,
            imports: 0,
            era: 0,
            mesh: MeshState {
                demo: launch.demo_mesh,
                variant: launch.mesh_variant,
                available: false,
                unavailable: false,
                attention: false,
                answers: None,
                query: MeshQuery::default(),
                refusal: None,
                joining: None,
                asking: Arc::new(AtomicBool::new(false)),
                changing: 0,
                recheck: false,
            },
            // Some screenshots are taken once the page has what it shows.
            waiting: Arc::new(AtomicBool::new(launch.screenshot_waits())),
        };

        let style = adw::StyleManager::default();
        style.set_color_scheme(match appearance {
            Appearance::System => adw::ColorScheme::Default,
            Appearance::Light => adw::ColorScheme::ForceLight,
            Appearance::Dark => adw::ColorScheme::ForceDark,
        });
        brand(&style);

        window.set_title(Some(model.text("app.name")));
        if let Some((width, height)) = launch.size {
            window.set_default_size(width, height);
        }

        // The sidebar: the pages, and settings at the bottom.
        let pages = gtk::ListBox::new();
        let footer = gtk::ListBox::new();
        for list in [&pages, &footer] {
            list.set_selection_mode(gtk::SelectionMode::Single);
            list.add_css_class("navigation-sidebar");
            list.update_property(&[gtk::accessible::Property::Label(model.text("nav.label"))]);
        }
        let mut mesh_dot = None;
        for section in sections::shown() {
            let list = if section.footer { &footer } else { &pages };
            let (row, dot) = row(
                section,
                model.text(app_mode::title(model.mode.get(), section)),
            );
            mesh_dot = mesh_dot.or(dot);
            list.append(&row);
        }
        let mesh_dot = mesh_dot.unwrap_or_default();
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_child(Some(&pages));

        let sidebar_bar = adw::HeaderBar::new();
        sidebar_bar.add_css_class("anx-sidebar-header");
        sidebar_bar.set_title_widget(Some(&adw::WindowTitle::new(model.text("app.name"), "")));
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&sidebar_bar);
        sidebar_view.set_content(Some(&scroller));
        // The foot of the sidebar: the connection switch with a dot, its name and, in small print, whether the
        // daemon answers.
        let core = gtk::Label::new(None);
        core.set_widget_name("core-status");
        core.set_xalign(0.0);
        core.set_wrap(true);
        core.add_css_class("caption");
        core.add_css_class("mesh-quiet");
        let connect_name = gtk::Label::new(Some(model.text("connection.switch")));
        connect_name.set_xalign(0.0);
        connect_name.add_css_class("anx-connect-name");
        let connect_texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        connect_texts.set_hexpand(true);
        connect_texts.set_valign(gtk::Align::Center);
        connect_texts.append(&connect_name);
        connect_texts.append(&core);
        let connect_dot = gtk::Image::from_icon_name("media-record-symbolic");
        connect_dot.set_pixel_size(8);
        connect_dot.set_valign(gtk::Align::Center);
        connect_dot.set_accessible_role(gtk::AccessibleRole::Presentation);
        // The switch is named for what it controls, and keeps the name whether it is on or off. It is not named
        // as the overview's button is: two different controls do not share one name.
        let connect = gtk::Switch::new();
        connect.set_widget_name("connect-switch");
        connect.set_valign(gtk::Align::Center);
        connect.update_property(&[gtk::accessible::Property::Label(
            model.text("connection.switch"),
        )]);
        let syncing = Rc::new(Cell::new(false));
        connect.connect_active_notify({
            let sender = sender.clone();
            let syncing = Rc::clone(&syncing);
            move |_| {
                if !syncing.get() {
                    sender.input(Show::Press);
                }
            }
        });
        let connect_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        connect_line.add_css_class("anx-connect");
        connect_line.append(&connect_dot);
        connect_line.append(&connect_texts);
        connect_line.append(&connect);
        let foot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        foot.append(&connect_line);
        sidebar_view.add_bottom_bar(&foot);
        let sidebar = adw::NavigationPage::new(&sidebar_view, model.text("app.name"));

        // The page: the overview, or for a page that is not built yet, what it will hold.
        let overview = OverviewPage::new(
            model.language,
            Arc::clone(&model.link),
            {
                let sender = sender.clone();
                move || sender.input(Show::Press)
            },
            {
                let sender = sender.clone();
                move |wish| sender.input(Show::Connections(wish))
            },
            {
                let sender = sender.clone();
                move |change| sender.input(Show::NetworkAsk(change))
            },
        );
        let proxies = ProxiesPage::new(model.language, {
            let sender = sender.clone();
            move |asked| sender.input(Show::Ask(asked))
        });
        let extensions = ExtensionsPage::new(model.language, Arc::clone(&model.link));
        let mesh = MeshPage::new(
            model.language,
            {
                let sender = sender.clone();
                move |asked| sender.input(Show::MeshAsk(asked))
            },
            mesh_sender(Arc::clone(&model.link), &model.mesh, sender.clone()),
        );
        // The search field has the focus when the page opens (K6); a screenshot is drawn as it is.
        if launch.screenshot.is_none() {
            mesh.focus_on_open();
        }
        // The segment and the member or subnet a screenshot of the mesh page shows (`--mesh-view`, `--mesh-select`).
        if let Some(view) = launch.mesh_view {
            mesh.show_view(view);
        }
        if let Some(wanted) = &launch.mesh_select {
            mesh.select_on_show(wanted);
        }
        if launch.mesh_variant == Some("monitors-open") {
            mesh.open_monitors_on_show();
        }
        if let Some(dialog) = launch.mesh_dialog {
            mesh.open_dialog_on_show(dialog);
        }
        if let Some(name) = &launch.mesh_scroll {
            mesh.scroll_on_show(name);
        }
        let activity = ActivityPage::new(model.language, Arc::clone(&model.link));
        if launch.path_latency {
            activity.wait_for_path(Arc::clone(&model.waiting));
        }
        let requests = RequestsPage::new(model.language, Arc::clone(&model.link));
        // The rules page asks the daemon itself; with `--demo-rules` it shows made-up rules and changes nothing.
        let rules = RulesPage::new(
            model.language,
            if launch.demo_rules {
                rules_page::demo_send()
            } else {
                rules_page::link_send(Arc::clone(&model.link))
            },
            launch.rules_tab.unwrap_or(RulesTab::Mine),
        );
        let stack = gtk::Stack::new();
        // The page that is shown sets the width, not the widest of all of them.
        stack.set_hhomogeneous(false);
        stack.add_named(overview.widget(), Some(OVERVIEW_PAGE));
        stack.add_named(proxies.widget(), Some(PROXIES_PAGE));
        stack.add_named(extensions.widget(), Some(EXTENSIONS_PAGE));
        stack.add_named(mesh.widget(), Some(MESH_PAGE));
        stack.add_named(activity.widget(), Some(ACTIVITY_PAGE));
        stack.add_named(requests.widget(), Some(REQUESTS_PAGE));
        stack.add_named(rules.widget(), Some(RULES_PAGE));
        let content_view = adw::ToolbarView::new();
        // The settings are a window of their own: the main menu has the entry, and Ctrl+, opens it.
        let settings = std::rc::Rc::new(Opener::new(
            &window,
            model.language,
            appearance,
            Arc::clone(&model.link),
        ));
        // A change of the mode (in the settings, or in the first start's question) moves to the new mode's page.
        let moved: Rc<dyn Fn(AppMode)> = Rc::new({
            let (cell, input) = (Rc::clone(&model.mode), sender.input_sender().clone());
            move |mode| {
                if cell.replace(mode) != mode {
                    let home = sections::position(app_mode::home(mode)).unwrap_or(0);
                    let _ = input.send(Show::Page(home));
                }
            }
        });
        settings.set_mode(Rc::clone(&model.mode), Rc::clone(&moved));
        crate::app_links_page::install(&window, model.language, Arc::clone(&model.link));
        if asks {
            // Asked once the main window is on the screen, over it.
            let asked = Rc::new(Cell::new(false));
            let (language, moved) = (model.language, Rc::clone(&moved));
            window.connect_map(move |window| {
                if !asked.replace(true) {
                    let moved = Rc::clone(&moved);
                    crate::first_run_dialog::present(
                        window,
                        language,
                        app_prefs,
                        Rc::new(move |prefs: AppPrefs| moved(prefs.mode_in_use())),
                    );
                }
            });
        }
        let open_settings = gio::SimpleAction::new("settings", None);
        open_settings.connect_activate({
            let settings = std::rc::Rc::clone(&settings);
            move |_, _| {
                settings.open(None);
            }
        });
        window.add_action(&open_settings);
        // Ctrl+Shift+C connects or disconnects, as the overview's button does (nothing while it cannot).
        let toggle_connection = gio::SimpleAction::new("connect", None);
        toggle_connection.connect_activate({
            let sender = sender.clone();
            move |_, _| sender.input(Show::Press)
        });
        window.add_action(&toggle_connection);
        if let Some(application) = gio::Application::default()
            .and_then(|application| application.downcast::<gtk::Application>().ok())
        {
            application.set_accels_for_action("win.settings", &["<Control>comma"]);
            application.set_accels_for_action("win.connect", &["<Control><Shift>c"]);
        }
        let main_menu = gio::Menu::new();
        main_menu.append(Some(model.text("nav.settings")), Some("win.settings"));
        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        menu_button.set_menu_model(Some(&main_menu));
        menu_button.set_widget_name("main-menu");
        menu_button.set_tooltip_text(Some(model.text("menu.main")));
        menu_button.update_property(&[gtk::accessible::Property::Label(model.text("menu.main"))]);
        // Title bar and toolbar in one: the page's name with a line under it.
        let title = adw::WindowTitle::new(
            model.text(app_mode::title(
                model.mode.get(),
                &sections::ALL[model.current],
            )),
            "",
        );
        let content_bar = adw::HeaderBar::new();
        content_bar.set_title_widget(Some(&title));
        content_bar.pack_end(&menu_button);
        // The buttons of the rules page are the header bar's while that page is shown.
        content_bar.pack_end(rules.toolbar());
        content_view.add_top_bar(&content_bar);
        // The daemon of another version than the window: stays until the versions agree (core_compat).
        let mismatch = adw::Banner::new("");
        mismatch.set_widget_name("core-mismatch");
        mismatch.set_use_markup(false);
        mismatch.set_revealed(false);
        content_view.add_top_bar(&mismatch);
        content_view.set_content(Some(&stack));
        // The status bar under the page.
        let status_bar = gtk::Label::new(None);
        status_bar.set_widget_name("status-bar");
        status_bar.set_xalign(0.0);
        status_bar.set_ellipsize(gtk::pango::EllipsizeMode::End);
        status_bar.add_css_class("anx-statusbar");
        content_view.add_bottom_bar(&status_bar);
        let content = adw::NavigationPage::new(&content_view, "");

        let split = adw::NavigationSplitView::new();
        split.set_min_sidebar_width(200.0);
        split.set_max_sidebar_width(280.0);
        split.set_sidebar(Some(&sidebar));
        split.set_content(Some(&content));
        window.set_content(Some(&split));

        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            NARROW,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        // The rules page's header bar has no room for its search and the inspector's button in a narrow window.
        for part in rules.narrow_hidden() {
            narrow.add_setter(part, "visible", Some(&false.to_value()));
        }
        window.add_breakpoint(narrow);

        // Set while the window itself puts the chosen row on a list, so the list does not report the model's own
        // choice back as the user's.
        let paging = Rc::new(Cell::new(false));
        for (list, is_footer) in [(&pages, false), (&footer, true)] {
            list.connect_row_selected({
                let sender = sender.clone();
                let paging = Rc::clone(&paging);
                move |_, row| {
                    if paging.get() {
                        return;
                    }
                    if let Some(index) = row.and_then(|row| section_at(is_footer, row.index())) {
                        sender.input(Show::Page(index));
                    }
                }
            });
            // On a narrow window the sidebar and the page take turns: choosing a page moves on to it, also
            // when it is the page that was already chosen.
            list.connect_row_activated({
                let split = split.clone();
                move |_, _| split.set_show_content(true)
            });
        }

        let mut widgets = ShellWidgets {
            pages,
            footer,
            content,
            stack,
            overview,
            proxies,
            extensions,
            mesh,
            activity,
            requests,
            rules,
            mesh_dot,
            emptied: 0,
            core,
            settings: std::rc::Rc::clone(&settings),
            title,
            connect,
            connect_dot,
            syncing,
            paging,
            status_bar,
            mismatch,
        };
        // The settings window goes with the main window.
        window.connect_close_request({
            let settings = std::rc::Rc::clone(&settings);
            move |_| {
                settings.close();
                glib::Propagation::Proceed
            }
        });
        // The overview follows the daemon for as long as the window lives.
        glib::timeout_add_seconds_local(REFRESH_SECONDS, {
            let sender = sender.clone();
            move || {
                sender.input(Show::Tick);
                glib::ControlFlow::Continue
            }
        });
        model.update_view(&mut widgets, sender);
        // The keyboard starts on the chosen page's row. Left to itself the window would focus the first row
        // of the sidebar, and a list selects the row the keyboard lands on: `--page` would open on Overview.
        let (in_footer, at) = place(model.current);
        let chosen = if in_footer {
            &widgets.footer
        } else {
            &widgets.pages
        }
        .row_at_index(at);
        gtk::prelude::GtkWindowExt::set_focus(&window, chosen.as_ref());

        // `--page settings` and `--settings-tab` open the settings window over the main one. A screenshot of it is
        // of that window, and the main window goes with it.
        let settings_window = (launch.settings && launch.screenshot.is_some())
            .then(|| settings.open(launch.settings_tab));
        if launch.settings && launch.screenshot.is_none() {
            // Opened once the main window is on the screen, as the menu opens it: a window that is shown before
            // the one it belongs to is not on the accessibility bus under it.
            let opened = std::rc::Rc::new(std::cell::Cell::new(false));
            let (settings, tab) = (std::rc::Rc::clone(&settings), launch.settings_tab);
            window.connect_map(move |_| {
                if !opened.replace(true) {
                    settings.open(tab);
                }
            });
        }
        if launch.subscriptions {
            widgets.proxies.open_subscriptions();
        }
        if launch.groups {
            widgets.proxies.open_groups();
        }
        if launch.connection_decision {
            widgets
                .overview
                .reveal_first_decision(Arc::clone(&model.waiting));
        }
        if launch.connections {
            widgets.overview.open_connections();
        }
        if let Some(file) = launch.screenshot {
            // The page the screenshot is of, not the sidebar, when only one of them fits.
            split.set_show_content(true);
            let main_window = window.clone();
            let window = settings_window.clone().unwrap_or_else(|| window.clone());
            if settings_window.is_some() {
                window.connect_destroy(move |_| {
                    main_window.destroy();
                    // The picture is done: the application ends with it, whatever else still holds a window.
                    if let Some(application) = gio::Application::default() {
                        application.quit();
                    }
                });
            }
            // What the picture's layout file says about it. The node's details are a dialog with a button
            // that saves them, a form; the pages are not.
            let meta = Meta {
                page: if launch.settings {
                    sections::SETTINGS
                } else {
                    launch.page
                },
                language: model.language.id(),
                form: launch.node || launch.mesh_dialog.is_some(),
            };
            let waiting = Arc::clone(&model.waiting);
            glib::timeout_add_local_once(SETTLE, move || {
                shoot(window, file, meta, Instant::now() + SIZE_PATIENCE, waiting);
            });
        }

        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Self::Input, sender: ComponentSender<Self>) {
        match message {
            Show::Page(index) => {
                self.current = index;
                self.list(&sender);
                self.refresh_mesh(&sender);
            }
            Show::Core(state) => {
                self.core = state;
                // Whatever was known belongs to the connection that was; a daemon that comes back may be
                // another version with other nodes.
                self.overview = None;
                self.network = None;
                self.network_busy = false;
                self.network_waiting.clear();
                self.network_epoch += 1;
                self.network_failure = None;
                self.trouble = None;
                self.failure = None;
                self.pending = Pending::Nothing;
                self.proxies = None;
                self.list_trouble = None;
                self.list_failure = None;
                self.busy = Busy::default();
                self.proxy_result = None;
                self.direct_egress = None;
                self.subscriptions = None;
                self.changing.clear();
                self.groups = None;
                self.choosing.clear();
                self.node = None;
                self.node_busy = false;
                self.node_problem = None;
                self.forget_checkup();
                self.connections = None;
                self.closing.clear();
                self.closing_all = false;
                self.era = self.era.wrapping_add(1);
                // The mesh of the daemon that was is not the mesh of the one that comes back.
                self.mesh.available = false;
                self.mesh.unavailable = false;
                self.mesh.answers = None;
                self.mesh.attention = false;
                self.mesh.refusal = None;
                self.mesh.joining = None;
                self.refresh(&sender);
                self.list(&sender);
                self.list_connections(&sender);
                self.refresh_mesh(&sender);
            }
            Show::Confirm(action, reply) => {
                crate::agent_confirm_dialog::ask(self.language, &action, reply, &self.confirming);
            }
            Show::Notice(title, body) => {
                let notice = gio::Notification::new(&title);
                notice.set_body(Some(&body));
                if let Some(application) = gio::Application::default() {
                    application.send_notification(None, &notice);
                }
            }
            Show::Tick => {
                self.refresh(&sender);
                self.list(&sender);
                self.list_connections(&sender);
                self.refresh_mesh(&sender);
            }
            // An answer from a daemon that has gone since says nothing about now.
            Show::Mesh(era, ..) | Show::MeshJoined(era, _) if era != self.era => {}
            Show::Mesh(..) if !self.core_answers() => {}
            // A round asked before a change of the user's ended says nothing about the network after it.
            Show::Mesh(..) if self.mesh.changing > 0 || self.mesh.recheck => {
                if self.mesh.changing == 0 {
                    self.mesh.recheck = false;
                    self.refresh_mesh(&sender);
                }
            }
            Show::Mesh(_, query, reply) => {
                match reply {
                    MeshReply::Unavailable => {
                        self.mesh.available = false;
                        self.mesh.unavailable = true;
                        self.mesh.answers = None;
                        self.mesh.attention = false;
                    }
                    MeshReply::Failed => {
                        // Keep read-only status until the next tick; a failed read grants no region action.
                        if let Some(region) = self
                            .mesh
                            .answers
                            .as_mut()
                            .and_then(|answers| answers.region.as_mut())
                        {
                            region.can_request = false;
                            region.can_withdraw = false;
                        }
                    }
                    MeshReply::Status(status, attention) => {
                        self.mesh.available = status.available;
                        self.mesh.unavailable = false;
                        self.mesh.attention = attention;
                    }
                    MeshReply::Round(answers) => {
                        self.mesh.available = true;
                        self.mesh.unavailable = false;
                        self.mesh.attention = answers.entry.attention;
                        // An answer to a search the user has typed past is not shown.
                        if query == self.mesh.query {
                            self.mesh.answers = Some(*answers);
                        }
                    }
                }
                if query != self.mesh.query {
                    self.refresh_mesh(&sender);
                }
            }
            Show::MeshAsk(MeshAsked::Search(search)) => {
                self.mesh.query.search = search;
                self.refresh_mesh(&sender);
            }
            Show::MeshAsk(MeshAsked::GroupBy(group_by)) => {
                self.mesh.query.group_by = group_by;
                self.refresh_mesh(&sender);
            }
            Show::MeshAsk(MeshAsked::Filter(filter)) => {
                self.mesh.query.filter = filter;
                self.refresh_mesh(&sender);
            }
            Show::MeshAsk(MeshAsked::Sort(sort)) => {
                self.mesh.query.sort = sort;
                self.refresh_mesh(&sender);
            }
            Show::MeshAsk(MeshAsked::Retry) => self.refresh_mesh(&sender),
            Show::MeshAsk(MeshAsked::Join(wanted)) => self.join_mesh(wanted, &sender),
            Show::MeshChanging => self.mesh.changing += 1,
            // Taken or refused, the network is asked for as it is now: a refused switch turns back to the truth.
            Show::MeshChanged(taken) => {
                self.mesh.changing = self.mesh.changing.saturating_sub(1);
                if taken {
                    self.mesh.refusal = None;
                }
                if self.mesh.asking.load(Ordering::SeqCst) {
                    self.mesh.recheck = true;
                }
                self.refresh_mesh(&sender);
            }
            Show::MeshJoined(_, code) => {
                self.mesh.joining = None;
                self.mesh.refusal = code;
                // The network as it is after this, not at the next tick.
                self.refresh_mesh(&sender);
            }
            Show::Connections(connection_list::Wish::Opened) => {
                self.watching = true;
                self.list_connections(&sender);
            }
            Show::Connections(connection_list::Wish::Closed) => {
                self.watching = false;
                self.connection_query.clear();
                self.connections = None;
            }
            Show::Connections(connection_list::Wish::Search(query)) => {
                self.connection_query = query;
                self.list_connections(&sender);
            }
            Show::Connections(connection_list::Wish::Close(id)) => {
                // A connection is closed once.
                if self.core_answers() && !self.closing_all && !self.closing.contains(&id) {
                    self.close_connections(Some(id), &sender);
                }
            }
            Show::Connections(connection_list::Wish::CloseAll) => {
                if self.core_answers() && !self.closing_all {
                    self.close_connections(None, &sender);
                }
            }
            // An answer from a daemon that has gone since says nothing about now.
            Show::Listed(era, ..) | Show::Closed(era, _) if era != self.era => {}
            // An answer to a search the user has typed past: ask for the one that stands now.
            Show::Listed(_, query, _) if query != self.connection_query => {
                self.list_connections(&sender);
            }
            Show::Listed(_, _, Ok(list)) => self.connections = Some(list),
            // Asked again at the next tick; what was listed stays until then.
            Show::Listed(_, _, Err(_)) => {}
            Show::Closed(_, id) => {
                match id {
                    Some(id) => self.closing.retain(|closing| *closing != id),
                    None => self.closing_all = false,
                }
                // The list as it is after this, not at the next tick.
                self.list_connections(&sender);
            }
            // An answer that comes after the daemon went away says nothing about now.
            Show::Overview(_) if !self.core_answers() => {}
            Show::Overview(Ok(overview)) => {
                self.overview = Some(overview);
                self.trouble = None;
            }
            Show::Overview(Err(problem)) => {
                self.overview = None;
                self.trouble = Some(crate::core_compat::describe(self.language, &problem));
            }
            // An answer that comes after the daemon went away, or while a change is out (it was asked before
            // the change took), says nothing about now.
            // An answer asked before the last change was sent or answered is just as stale.
            Show::Network(epoch, _)
                if !self.core_answers() || self.network_busy || epoch != self.network_epoch =>
            {
                crate::net_trace!(
                    "ignored a stale answer (epoch {} now {}, busy={}, answers={})",
                    epoch,
                    self.network_epoch,
                    self.network_busy,
                    self.core_answers()
                );
            }
            Show::Network(_, Ok(mut network)) => {
                // A click that waits stands on the controls, or the daemon's older state would take it back.
                net::overlay(&mut network, &self.network_waiting);
                crate::net_trace!("daemon says {:?}", network);
                self.network = Some(network);
            }
            Show::Network(_, Err(problem)) => {
                crate::net_trace!("daemon's network state failed: {}", problem);
                self.network = None;
            }
            Show::NetworkAsk(change) => {
                // One change at a time, and only what the page offers.
                let shown = self.network_shown();
                let allowed = match change {
                    NetworkChange::Routing(_) => shown.routing_enabled,
                    NetworkChange::Tun(_) | NetworkChange::Decrypt(_) => shown.tun_enabled,
                };
                if allowed {
                    crate::net_trace!("ask {:?}: sent", change);
                    self.change_network(change, &sender);
                } else {
                    // The click came while a change or the connect button was still out, or before the core
                    // said its state: keep it and send it as soon as it can be, never drop it. It stands on
                    // the control meanwhile. (A daemon that is gone drops it with the rest of what was known.)
                    crate::net_trace!(
                        "ask {:?}: queued (busy={} pending={} answers={} known={})",
                        change,
                        self.network_busy,
                        self.pending != Pending::Nothing,
                        self.core_answers(),
                        self.network.is_some()
                    );
                    if self.core_answers() {
                        net::queue(&mut self.network_waiting, change);
                        if let Some(network) = self.network.as_mut() {
                            change.apply(network);
                        }
                    } else {
                        crate::net_trace!("ask {:?}: dropped, the daemon does not answer", change);
                    }
                }
            }
            Show::NetworkDone(answer) => {
                self.network_busy = false;
                self.network_epoch += 1;
                self.network_failure = answer
                    .err()
                    .map(|problem| crate::core_compat::describe(self.language, &problem));
                self.send_waiting_network(&sender);
                // The state as it is after this, whether the daemon took the change or not.
                self.refresh(&sender);
            }
            Show::Press => {
                let shown = self.overview_shown();
                if shown.enabled {
                    self.press(shown.press, &sender);
                }
            }
            Show::Pressed(answer) => {
                self.pending = Pending::Nothing;
                self.failure = answer
                    .err()
                    .map(|problem| crate::core_compat::describe(self.language, &problem));
                self.send_waiting_network(&sender);
                // Ask again at once, not at the next tick.
                self.refresh(&sender);
            }
            // An answer that comes after the daemon went away says nothing about now.
            Show::Proxies(..) if !self.core_answers() => {}
            // An answer to a search the user has typed past: ask for the one that stands now.
            Show::Proxies(query, _) if query != self.query => self.list(&sender),
            Show::Proxies(_, Ok(proxies)) => {
                let first = proxies
                    .sections
                    .iter()
                    .find_map(|section| section.nodes.first())
                    .map(|node| node.id.clone());
                self.proxies = Some(proxies);
                self.list_trouble = None;
                if let Some(id) = first.filter(|_| self.first_node) {
                    self.first_node = false;
                    self.details(id, &sender);
                }
            }
            Show::Proxies(_, Err(problem)) => {
                self.proxies = None;
                self.list_trouble = Some(problem);
            }
            Show::Ask(Asked::Search(query)) => {
                self.query = query;
                self.list(&sender);
            }
            Show::Ask(Asked::Protocol(protocol)) => self.view.protocol = protocol,
            Show::Ask(Asked::Sort(sort)) => self.view.sort = sort,
            Show::Ask(Asked::Change(change)) => {
                // One thing at a time is asked of a subscription.
                if self.core_answers() && !self.changing.iter().any(|id| id == change.id()) {
                    self.change(change, &sender);
                }
            }
            Show::Ask(Asked::Choose(choice)) => {
                // One member at a time is chosen for a group.
                if self.core_answers() && !self.choosing.contains(&choice.group) {
                    self.choose(choice, &sender);
                }
            }
            Show::Ask(Asked::Details(id)) => {
                if self.core_answers() {
                    self.list_failure = None;
                    self.details(id, &sender);
                }
            }
            Show::Ask(Asked::Node(Wish::Closed)) => {
                self.node = None;
                self.node_busy = false;
                self.node_problem = None;
                self.forget_checkup();
            }
            // One thing at a time is asked of a node.
            Show::Ask(Asked::Node(_)) if !self.core_answers() || self.node_busy => {}
            Show::Ask(Asked::Node(Wish::Save(draft))) => self.save_node(draft, &sender),
            Show::Ask(Asked::Node(Wish::Remove)) => self.remove_node(&sender),
            Show::Ask(Asked::Node(Wish::Checkup(throughput))) => {
                self.check_node(throughput, &sender)
            }
            Show::Checked(number, _) if number != self.checkups => {}
            Show::Checked(_, answer) => {
                self.checkup.running = false;
                match answer {
                    Ok(sections) => {
                        self.checkup.sections = Some(sections);
                        self.checkup.problem = None;
                    }
                    Err(problem) => {
                        self.checkup.sections = None;
                        self.checkup.problem = Some(problem);
                    }
                }
            }
            Show::Ask(asked) => {
                let shown = self.proxies_shown();
                let action = match asked {
                    Asked::Import(location) if shown.can_import => Some(Action::Import(location)),
                    Asked::Test if shown.can_test => Some(Action::Test(self.query.clone())),
                    Asked::TestOne(id) if shown.can_test => Some(Action::TestOne(id)),
                    Asked::Fastest if shown.can_fastest => Some(Action::Fastest),
                    Asked::Check if shown.can_check => Some(Action::Check),
                    Asked::UpdateCurrent if shown.can_update => Some(Action::UpdateCurrent),
                    Asked::DirectEgress(on)
                        if shown.can_egress && self.direct_egress != Some(on) =>
                    {
                        Some(Action::DirectEgress(on))
                    }
                    // Choosing the node that is already in use asks for nothing.
                    Asked::Switch(id)
                        if shown.can_switch
                            && !shown.rows.iter().any(|row| row.selected && row.id == id) =>
                    {
                        Some(Action::Switch(id))
                    }
                    _ => None,
                };
                if let Some(action) = action {
                    self.act(action, &sender);
                }
            }
            // The daemon that was asked is gone; what it was busy with went with it.
            Show::Done(era, ..) if era != self.era => {}
            Show::Done(_, action, answer) => {
                self.busy.set(&action, false);
                if matches!(action, Action::Import(_)) && answer.is_ok() {
                    self.imports += 1;
                }
                if let (Action::DirectEgress(on), Ok(_)) = (&action, &answer) {
                    self.direct_egress = Some(*on);
                }
                match answer {
                    Ok(said) => {
                        self.proxy_result = (!said.is_empty()).then_some(said);
                        self.list_failure = None;
                    }
                    Err(problem) => self.list_failure = Some(problem),
                }
                // Ask again at once, not at the next tick: the list, and the overview's node in use.
                self.list(&sender);
                self.refresh(&sender);
            }
            // An answer that comes after the daemon went away says nothing about now.
            Show::Subscriptions(_) if !self.core_answers() => {}
            // An answer that did not come leaves what was known; the question goes out again.
            Show::Subscriptions(Err(_)) => {}
            Show::Subscriptions(Ok(subscriptions)) => self.subscriptions = Some(subscriptions),
            Show::Egress(_) if !self.core_answers() => {}
            Show::Egress(Err(_)) => {}
            // Not while a change of it is out: the answer may be from before the change.
            Show::Egress(Ok(on)) if !self.busy.egress => self.direct_egress = Some(on),
            Show::Egress(Ok(_)) => {}
            Show::Groups(_) if !self.core_answers() => {}
            Show::Groups(Err(_)) => {}
            Show::Groups(Ok(groups)) => self.groups = Some(groups),
            Show::Chose(era, ..) if era != self.era => {}
            Show::Chose(_, choice, answer, after) => {
                self.choosing.retain(|group| *group != choice.group);
                if after.is_some() {
                    self.groups = after;
                }
                self.list_failure = answer.err();
                // The nodes and the overview's node in use, as they are after this.
                self.list(&sender);
                self.refresh(&sender);
            }
            Show::Node(era, _) if era != self.era => {}
            Show::Node(_, Ok(details)) => {
                self.node = Some(details);
                self.node_busy = false;
                self.node_problem = None;
            }
            Show::Node(_, Err(problem)) => self.list_failure = Some(problem),
            Show::Saved(era, ..) | Show::Removed(era, ..) if era != self.era => {}
            // The dialog was closed, or shows another node, since.
            Show::Saved(_, id, ..) | Show::Removed(_, id, _)
                if self.node.as_ref().map(|node| node.id.as_str()) != Some(id.as_str()) =>
            {
                self.list(&sender);
                self.refresh(&sender);
            }
            Show::Saved(_, _, answer, after) => {
                self.node_busy = false;
                self.node_problem = match answer {
                    Ok(problem) => problem,
                    Err(problem) => Some(problem),
                };
                if after.is_some() {
                    self.node = after;
                }
                // The node's name in the list and on the overview, as it is after this.
                self.list(&sender);
                self.refresh(&sender);
            }
            Show::Removed(_, _, answer) => {
                self.node_busy = false;
                match answer {
                    // The node is gone, and its dialog with it.
                    Ok(()) => self.node = None,
                    Err(problem) => self.node_problem = Some(problem),
                }
                self.list(&sender);
                self.refresh(&sender);
            }
            Show::Changed(era, ..) if era != self.era => {}
            Show::Changed(_, change, answer, after) => {
                self.changing.retain(|id| id != change.id());
                if after.is_some() {
                    self.subscriptions = after;
                }
                self.list_failure = answer.err();
                // The subscriptions, their nodes, and the overview's node in use, as they are after this.
                self.list(&sender);
                self.refresh(&sender);
            }
        }
        // Whatever the message was, a click that waits goes out as soon as the page can take it; it never
        // depends on a particular answer coming.
        self.send_waiting_network(&sender);
    }

    fn update_view(&self, widgets: &mut Self::Widgets, _sender: ComponentSender<Self>) {
        let section = &sections::ALL[self.current];
        let (in_footer, at) = place(self.current);
        let (list, other) = if in_footer {
            (&widgets.footer, &widgets.pages)
        } else {
            (&widgets.pages, &widgets.footer)
        };
        // Only one row of the two lists is the chosen one. These are the model's own writes: reported back as the
        // user's they would be a click on a page that may already be an older one, and two such echoes (a click
        // and the answer to the click before it) send the window back and forth between two pages without end.
        widgets.paging.set(true);
        other.unselect_all();
        let row = list.row_at_index(at);
        if list.selected_row() != row {
            list.select_row(row.as_ref());
        }
        widgets.paging.set(false);

        let name = self.text(app_mode::title(self.mode.get(), section));
        widgets.content.set_title(name);
        widgets.title.set_title(name);
        widgets.overview.show(
            &self.overview_shown(),
            &self.network_shown(),
            self.connections_shown().as_ref(),
            self.overview.as_ref(),
        );
        let subscriptions = self.subscriptions.as_ref().map(|subscriptions| {
            subscriptions::shown(self.language, subscriptions, &self.changing)
        });
        let groups = self
            .groups
            .as_ref()
            .map(|groups| groups::shown(self.language, groups, &self.choosing));
        let node = self.node.as_ref().map(|details| {
            let mut shown = node::shown(
                self.language,
                details,
                self.node_busy,
                self.node_problem.as_deref(),
            );
            shown.checkup = self.checkup.clone();
            shown
        });
        widgets.proxies.show(
            &self.proxies_shown(),
            self.busy.switching,
            subscriptions.as_deref(),
            groups.as_deref(),
            node.as_ref(),
            self.direct_egress,
        );
        if widgets.emptied != self.imports {
            widgets.proxies.clear_link();
            widgets.emptied = self.imports;
        }
        // The mesh row is in the sidebar while the daemon has a mesh (or in demo mode), and while its page is open.
        for (index, candidate) in sections::ALL.iter().enumerate() {
            let (footer, at) = place(index);
            let list = if footer {
                &widgets.footer
            } else {
                &widgets.pages
            };
            if let Some(row) = list.row_at_index(at) {
                retitle(&row, self.text(app_mode::title(self.mode.get(), candidate)));
                row.set_visible(
                    sections::is_visible(
                        candidate,
                        self.mesh.available,
                        self.mesh.demo,
                        index == self.current,
                    ) && app_mode::visible(self.mode.get(), candidate.id, index == self.current),
                );
                if candidate.id == sections::MESH {
                    row.update_property(&[gtk::accessible::Property::Description(
                        if self.mesh.attention {
                            self.text("mesh.entry.attention")
                        } else {
                            ""
                        },
                    )]);
                }
            }
        }
        widgets.mesh_dot.set_visible(self.mesh.attention);
        let mesh_shown = self.mesh_shown();
        widgets.mesh.show(
            &mesh_shown,
            (self.mesh.demo || (self.mesh.joining.is_none() && self.core_answers()))
                && mesh_shown.header.is_some(),
        );
        if section.id == sections::MESH && mesh_shown.kind == mesh::PageKind::Network {
            self.waiting.store(false, Ordering::SeqCst);
        }
        let was_extensions = widgets.stack.visible_child_name().as_deref() == Some(EXTENSIONS_PAGE);
        widgets.stack.set_visible_child_name(match section.id {
            sections::OVERVIEW => OVERVIEW_PAGE,
            sections::PROXIES => PROXIES_PAGE,
            sections::EXTENSIONS => EXTENSIONS_PAGE,
            sections::MESH => MESH_PAGE,
            sections::ACTIVITY => ACTIVITY_PAGE,
            sections::REQUESTS => REQUESTS_PAGE,
            sections::RULES => RULES_PAGE,
            _ => OVERVIEW_PAGE,
        });
        widgets
            .rules
            .toolbar()
            .set_visible(section.id == sections::RULES);
        if section.id == sections::EXTENSIONS && !was_extensions {
            // The page asks the daemon again each time it is shown.
            widgets.extensions.refresh();
        }
        widgets.core.set_label(&self.core_text());
        let notice = match &self.core {
            LinkState::Connected { core_version } => crate::core_compat::notice(
                self.language,
                crate::core_compat::APP_VERSION,
                core_version,
            ),
            _ => None,
        };
        widgets.mismatch.set_title(
            &notice
                .as_ref()
                .map(|notice| notice.text())
                .unwrap_or_default(),
        );
        widgets.mismatch.set_revealed(notice.is_some());
        widgets.settings.set_core(match &self.core {
            LinkState::Connected { core_version } => Some(core_version.as_str()),
            _ => None,
        });

        // The connection switch follows the daemon; pressing it asks for the opposite, as the overview's button does.
        let overview = self.overview_shown();
        let on = self.pending == Pending::Connecting
            || (overview.press == Press::Disconnect && self.pending != Pending::Disconnecting);
        widgets.syncing.set(true);
        if widgets.connect.is_active() != on {
            widgets.connect.set_active(on);
        }
        widgets.syncing.set(false);
        widgets.connect.set_sensitive(overview.enabled);
        if self.core_answers() {
            widgets.connect_dot.remove_css_class("mesh-quiet");
            widgets.connect_dot.add_css_class("success");
        } else {
            widgets.connect_dot.remove_css_class("success");
            widgets.connect_dot.add_css_class("mesh-quiet");
        }

        // The line under the page's name (on the proxies page how many nodes there are), and the status bar under
        // the page: the rates of the traffic.
        let subtitle = if section.id == sections::PROXIES {
            self.proxies_shown().count
        } else {
            String::new()
        };
        let bar = format!(
            "{} {} · {} {}",
            self.text("overview.download"),
            overview.download_rate,
            self.text("overview.upload"),
            overview.upload_rate
        );
        widgets.title.set_subtitle(&subtitle);
        widgets.status_bar.set_label(&bar);
    }
}

/// Puts the brand's accent over libadwaita's colours, for the scheme that is showing, and with it the style classes
/// of the mesh page. High contrast keeps the system's colours.
fn brand(style: &adw::StyleManager) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let apply = move |style: &adw::StyleManager| {
        let css = if style.is_high_contrast() {
            String::new()
        } else {
            format!(
                "{}\n{MESH_STYLE}",
                if style.is_dark() {
                    BRAND_DARK
                } else {
                    BRAND_LIGHT
                }
            )
        };
        provider.load_from_string(&css);
    };
    apply(style);
    style.connect_dark_notify(apply.clone());
    style.connect_high_contrast_notify(apply);
}

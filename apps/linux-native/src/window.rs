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

/// What the window knows about the mesh and what the user asked of it.
struct MeshState {
    /// The made-up network of `--demo-mesh`, which replaces the daemon's answer to `mesh_status`.
    demo: bool,
    variant: Option<&'static str>,
    /// The daemon last said it has a mesh. With the demo this decides whether the sidebar shows the entry.
    available: bool,
    /// The daemon said it has no mesh.
    unavailable: bool,
    /// A notice stands (`view.mesh_entry`): the sidebar's row has the dot.
    attention: bool,
    /// The last round of answers; `None` until the daemon has given one.
    answers: Option<MeshAnswers>,
    /// What the list is narrowed by.
    query: MeshQuery,
    /// The error code of the last refused press of the join switch.
    refusal: Option<String>,
    /// The daemon is joining (`Some(true)`) or leaving (`Some(false)`) the network the user chose.
    joining: Option<bool>,
    /// A question about the mesh is out; the next one waits for its answer.
    asking: Arc<AtomicBool>,
    /// Changes the page has sent that the core has not answered yet. A round answered meanwhile was asked before
    /// the change took, and shows the network as it was: a switch the user just turned would turn back.
    changing: u32,
    /// A round was out when the last change ended: its answer is dropped and the network asked for again.
    recheck: bool,
}

#[derive(Debug)]
enum Show {
    Page(usize),
    /// The link to the daemon changed.
    Core(LinkState),
    /// Time to ask the daemon how things are.
    Tick,
    /// The daemon tells the window to show a notification: its title and its words.
    Notice(String, String),
    /// The daemon asks the user to confirm an action an AI tool asked for, and waits for the answer.
    Confirm(Value, Sender<Result<Value, String>>),
    /// The daemon's answer to that.
    Overview(Result<Overview, String>),
    /// The daemon's routing mode and TUN mode.
    Network(u64, Result<net::Network, String>),
    /// The user chose a routing mode or turned TUN mode on or off.
    NetworkAsk(NetworkChange),
    /// The daemon finished that, or could not.
    NetworkDone(Result<(), String>),
    /// The user pressed the overview's button.
    Press,
    /// The daemon finished what the button asked for, or could not.
    Pressed(Result<(), String>),
    /// The daemon's node list for a search.
    Proxies(String, Result<Proxies, String>),
    /// The user asked for something on the proxies page.
    Ask(Asked),
    /// The daemon finished that, or could not. The number is the [`Shell::era`] it was asked in.
    Done(u32, Action, Result<String, String>),
    /// The daemon's subscriptions.
    Subscriptions(Result<Vec<Subscription>, String>),
    /// The daemon finished what was asked of a subscription, or could not; the number as in `Done`. With
    /// it, the subscriptions as they are after that, if the daemon said.
    Changed(u32, Change, Result<(), String>, Option<Vec<Subscription>>),
    /// The daemon's policy groups.
    Groups(Result<Vec<Group>, String>),
    /// Whether the daemon sends all traffic directly.
    Egress(Result<bool, String>),
    /// The daemon uses the member chosen for a policy group, or could not; the number as in `Done`. With
    /// it, the groups as they are after that, if the daemon said.
    Chose(u32, Choice, Result<(), String>, Option<Vec<Group>>),
    /// The daemon's details of the node whose button was pressed; the number as in `Done`.
    Node(u32, Result<Details, String>),
    /// What the daemon said to a change of the node with this id: whether it saved it (`Ok(None)`), why
    /// it will not (`Ok(Some(..))`, in the window's language), or that it could not be asked. With it, the
    /// node as it is after that, if the daemon said.
    Saved(u32, String, Result<Option<String>, String>, Option<Details>),
    /// The daemon removed the node with this id, or could not.
    Removed(u32, String, Result<(), String>),
    /// What a checkup found, by its number, or why it did not work.
    Checked(u32, Result<Vec<checkup::Section>, String>),
    /// The user asked for something in the list of open connections.
    Connections(connection_list::Wish),
    /// The daemon's open connections for a search; the number as in `Done`.
    Listed(u32, String, Result<connections::List, String>),
    /// The daemon closed the connection with this id (all of them for `None`), or could not; the number as
    /// in `Done`.
    Closed(u32, Option<u64>),
    /// The daemon's answers about the mesh to a question asked in this era with this query.
    Mesh(u32, MeshQuery, MeshReply),
    /// The user asked for something on the mesh page.
    MeshAsk(MeshAsked),
    /// The daemon finished joining or leaving, or could not; with the code of why it would not.
    MeshJoined(u32, Option<String>),
    /// The mesh page is sending a change to the core.
    MeshChanging,
    /// A change the mesh page sent was answered, taken (`true`) or refused: the network as it is after this is
    /// asked for now.
    MeshChanged(bool),
}

/// What came of asking the daemon about the mesh.
#[derive(Debug)]
enum MeshReply {
    /// The daemon has no mesh (it refused the question).
    Unavailable,
    /// The question did not get through; it is asked again at the next tick.
    Failed,
    /// Only the status and the entry's attention were asked for (the mesh page is not shown).
    Status(Box<mesh::Status>, bool),
    /// The whole round.
    Round(Box<MeshAnswers>),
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

impl Shell {
    fn text(&self, id: &str) -> &'static str {
        client_strings::text(self.language, id)
    }

    fn core_answers(&self) -> bool {
        matches!(self.core, LinkState::Connected { .. })
    }

    /// The overview page for what is known now.
    fn overview_shown(&self) -> overview::Shown {
        overview::shown(
            self.language,
            self.core_answers(),
            self.overview.as_ref(),
            self.pending,
            self.failure.as_deref().or(self.trouble.as_deref()),
        )
    }

    /// The routing mode and TUN mode for what is known now.
    fn network_shown(&self) -> net::Shown {
        net::shown(
            self.language,
            self.core_answers(),
            self.network.as_ref(),
            self.network_busy || self.pending != Pending::Nothing,
            self.network_failure.as_deref(),
        )
    }

    /// The proxies page for what is known now.
    fn proxies_shown(&self) -> proxies::Shown {
        let mut shown = proxies::shown(
            self.language,
            self.core_answers(),
            self.proxies.as_ref(),
            self.busy,
            self.list_failure
                .as_deref()
                .or(self.list_trouble.as_deref()),
        );
        // The subscription in use can be downloaded again when it is a link the core is not working on.
        shown.can_update = self.core_answers()
            && !self.busy.updating
            && self.subscriptions.as_ref().is_some_and(|subscriptions| {
                subscriptions.iter().any(|subscription| {
                    subscription.selected
                        && subscription.refreshable
                        && !self.changing.contains(&subscription.id)
                })
            });
        shown.result.clone_from(&self.proxy_result);
        proxies::arrange(self.language, shown, &self.view)
    }

    /// Asks the daemon for the node list on another thread, while the proxies page is the one shown and
    /// unless an earlier question is still out.
    fn list(&self, sender: &ComponentSender<Self>) {
        if !self.core_answers()
            || sections::ALL[self.current].id != sections::PROXIES
            || self.listing.swap(true, Ordering::SeqCst)
        {
            return;
        }
        self.list_subscriptions(sender);
        self.list_groups(sender);
        self.list_egress(sender);
        let link = Arc::clone(&self.link);
        let listing = Arc::clone(&self.listing);
        let input = sender.input_sender().clone();
        let query = self.query.clone();
        thread::spawn(move || {
            let answer = link
                .ask(Proxies::COMMAND, Proxies::args(&query), ASK_PATIENCE)
                .map(|answer| Proxies::read(&answer));
            listing.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Proxies(query, answer));
        });
    }

    /// Asks the daemon for the open connections on another thread, while their list is shown and unless an
    /// earlier question is still out.
    fn list_connections(&self, sender: &ComponentSender<Self>) {
        if !self.core_answers() || !self.watching || self.counting.swap(true, Ordering::SeqCst) {
            return;
        }
        let link = Arc::clone(&self.link);
        let counting = Arc::clone(&self.counting);
        let input = sender.input_sender().clone();
        let query = self.connection_query.clone();
        let era = self.era;
        thread::spawn(move || {
            let answer = link
                .ask(
                    connections::COMMAND,
                    connections::args(&query),
                    ASK_PATIENCE,
                )
                .map(|answer| connections::read(&answer));
            counting.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Listed(era, query, answer));
        });
    }

    /// Has the daemon close one connection, or all of them for `None`, on another thread.
    fn close_connections(&mut self, id: Option<u64>, sender: &ComponentSender<Self>) {
        match id {
            Some(id) => self.closing.push(id),
            None => self.closing_all = true,
        }
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        thread::spawn(move || {
            let (command, args) = match id {
                Some(id) => connections::close(id),
                None => (connections::CLOSE_ALL, json!({})),
            };
            // A connection that ended by itself meanwhile is as closed as one the daemon closed: the list
            // that is asked for next says what is open.
            let _ = link.ask(command, args, ASK_PATIENCE);
            let _ = input.send(Show::Closed(era, id));
        });
    }

    /// The list of open connections for what is known now; `None` while it is not shown, and while a daemon
    /// that answers has not said yet.
    fn connections_shown(&self) -> Option<connections::Shown> {
        // Without a daemon the list says what it says without an engine.
        let nothing = connections::List::default();
        let list = match &self.connections {
            Some(list) => list,
            None if !self.core_answers() => &nothing,
            None => return None,
        };
        self.watching.then(|| {
            connections::shown(
                self.language,
                list,
                &self.connection_query,
                &self.closing,
                self.closing_all,
            )
        })
    }

    /// Asks the daemon for the subscriptions on another thread, unless an earlier question is still out.
    fn list_subscriptions(&self, sender: &ComponentSender<Self>) {
        if self.subscribing.swap(true, Ordering::SeqCst) {
            return;
        }
        let link = Arc::clone(&self.link);
        let subscribing = Arc::clone(&self.subscribing);
        let input = sender.input_sender().clone();
        thread::spawn(move || {
            let answer = link
                .ask(subscriptions::COMMAND, json!({}), ASK_PATIENCE)
                .map(|answer| subscriptions::read(&answer));
            subscribing.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Subscriptions(answer));
        });
    }

    /// Asks the daemon whether it sends all traffic directly, on another thread, unless an earlier question is still out.
    fn list_egress(&self, sender: &ComponentSender<Self>) {
        if self.egressing.swap(true, Ordering::SeqCst) {
            return;
        }
        let link = Arc::clone(&self.link);
        let egressing = Arc::clone(&self.egressing);
        let input = sender.input_sender().clone();
        thread::spawn(move || {
            let answer = link
                .ask(proxies::SNAPSHOT, json!({}), ASK_PATIENCE)
                .map(|answer| proxies::read_direct_egress(&answer));
            egressing.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Egress(answer));
        });
    }

    /// Asks the daemon for the policy groups on another thread, unless an earlier question is still out.
    fn list_groups(&self, sender: &ComponentSender<Self>) {
        if self.grouping.swap(true, Ordering::SeqCst) {
            return;
        }
        let link = Arc::clone(&self.link);
        let grouping = Arc::clone(&self.grouping);
        let input = sender.input_sender().clone();
        thread::spawn(move || {
            let answer = link
                .ask(groups::COMMAND, json!({}), ASK_PATIENCE)
                .map(|answer| groups::read(&answer));
            grouping.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Groups(answer));
        });
    }

    /// Tells the daemon which member the user chose for a policy group, on another thread.
    fn choose(&mut self, choice: Choice, sender: &ComponentSender<Self>) {
        self.choosing.push(choice.group.clone());
        self.list_failure = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        thread::spawn(move || {
            let (command, args) = choice.ask();
            let answer = link.ask(command, args, PRESS_PATIENCE).map(|_| ());
            // What the row says after this, before a member can be chosen in it again.
            let after = link
                .ask(groups::COMMAND, json!({}), ASK_PATIENCE)
                .map(|answer| groups::read(&answer))
                .ok();
            let _ = input.send(Show::Chose(era, choice, answer, after));
        });
    }

    /// Asks the daemon for the details of one node, on another thread.
    fn details(&self, id: String, sender: &ComponentSender<Self>) {
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        thread::spawn(move || {
            let answer = link
                .ask(node::COMMAND, node::args(&id), ASK_PATIENCE)
                .map(|answer| node::read(&answer));
            let _ = input.send(Show::Node(era, answer));
        });
    }

    /// Has the daemon check what the user typed for the node that is shown and save it, on another thread.
    fn save_node(&mut self, draft: Draft, sender: &ComponentSender<Self>) {
        let Some(id) = self.node.as_ref().map(|node| node.id.clone()) else {
            return;
        };
        self.node_busy = true;
        self.node_problem = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        let language = self.language;
        thread::spawn(move || {
            let (command, args) = draft.check();
            let answer = link
                .ask(command, args, ASK_PATIENCE)
                .map(|answer| node::problem(language, &answer))
                .and_then(|problem| match problem {
                    Some(problem) => Ok(Some(problem)),
                    None => {
                        let (command, args) = draft.save(&id);
                        link.ask(command, args, PRESS_PATIENCE).map(|_| None)
                    }
                });
            // The node as it is after this, before it can be changed again.
            let after = link
                .ask(node::COMMAND, node::args(&id), ASK_PATIENCE)
                .map(|answer| node::read(&answer))
                .ok();
            let _ = input.send(Show::Saved(era, id, answer, after));
        });
    }

    /// Drops the checkup of a dialog that closed: its answer, when it comes, is not drawn.
    fn forget_checkup(&mut self) {
        self.checkups = self.checkups.wrapping_add(1);
        self.checkup = checkup::Shown::default();
    }

    /// Has the daemon run a checkup of the node that is shown, on another thread; `throughput` adds the
    /// download.
    fn check_node(&mut self, throughput: bool, sender: &ComponentSender<Self>) {
        let Some(id) = self.node.as_ref().map(|node| node.id.clone()) else {
            return;
        };
        if self.checkup.running {
            return;
        }
        self.checkups = self.checkups.wrapping_add(1);
        self.checkup.running = true;
        self.checkup.problem = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let number = self.checkups;
        let language = self.language;
        thread::spawn(move || {
            let answer = link
                .ask(
                    checkup::COMMAND,
                    checkup::args(&id, throughput),
                    CHECKUP_PATIENCE,
                )
                .map(|answer| checkup::read(language, &answer));
            let _ = input.send(Show::Checked(number, answer));
        });
    }

    /// Has the daemon remove the node that is shown, on another thread.
    fn remove_node(&mut self, sender: &ComponentSender<Self>) {
        let Some(id) = self.node.as_ref().map(|node| node.id.clone()) else {
            return;
        };
        self.node_busy = true;
        self.node_problem = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        thread::spawn(move || {
            let answer = link
                .ask(node::REMOVE, node::args(&id), PRESS_PATIENCE)
                .map(|_| ());
            let _ = input.send(Show::Removed(era, id, answer));
        });
    }

    /// Sends what the user asked of a subscription to the daemon, on another thread.
    fn change(&mut self, change: Change, sender: &ComponentSender<Self>) {
        self.changing.push(change.id().to_owned());
        self.list_failure = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        thread::spawn(move || {
            let (command, args) = change.ask();
            let answer = link.ask(command, args, PRESS_PATIENCE).map(|_| ());
            // What the row says after this, before it can be asked again.
            let after = link
                .ask(subscriptions::COMMAND, json!({}), ASK_PATIENCE)
                .map(|answer| subscriptions::read(&answer))
                .ok();
            let _ = input.send(Show::Changed(era, change, answer, after));
        });
    }

    /// Sends what the user asked for on the proxies page to the daemon, on another thread.
    fn act(&mut self, action: Action, sender: &ComponentSender<Self>) {
        self.busy.set(&action, true);
        self.list_failure = None;
        self.proxy_result = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        let language = self.language;
        thread::spawn(move || {
            let patience = match action {
                Action::Test(_) | Action::Fastest => TEST_PATIENCE,
                _ => PRESS_PATIENCE,
            };
            // A file to import is read here, as the user; the daemon opens no path a window names.
            let answer = action.request(language).and_then(|(command, args)| {
                link.ask(command, args, patience)
                    .map(|answer| action.said(language, &answer))
            });
            let _ = input.send(Show::Done(era, action, answer));
        });
    }

    /// Asks the daemon for the overview on another thread, unless an earlier question is still out.
    fn refresh(&self, sender: &ComponentSender<Self>) {
        if !self.core_answers() || self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let link = Arc::clone(&self.link);
        let refreshing = Arc::clone(&self.refreshing);
        let input = sender.input_sender().clone();
        let epoch = self.network_epoch;
        thread::spawn(move || {
            let answer = link
                .ask(Overview::COMMAND, json!({}), ASK_PATIENCE)
                .map(|answer| Overview::read(&answer));
            let network = answer.is_ok().then(|| {
                link.ask(net::Network::COMMAND, json!({}), ASK_PATIENCE)
                    .map(|answer| net::Network::read(&answer))
            });
            refreshing.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Overview(answer));
            if let Some(network) = network {
                let _ = input.send(Show::Network(epoch, network));
            }
        });
    }

    /// Sends the first change the user made while the page could not take it, if it can now.
    fn send_waiting_network(&mut self, sender: &ComponentSender<Self>) {
        if self.network_waiting.is_empty() {
            return;
        }
        let shown = self.network_shown();
        if !shown.routing_enabled {
            crate::net_trace!(
                "flush: {} waiting, not yet (busy={} pending={:?} answers={} known={})",
                self.network_waiting.len(),
                self.network_busy,
                self.pending != Pending::Nothing,
                self.core_answers(),
                self.network.is_some()
            );
            return;
        }
        let change = self.network_waiting.remove(0);
        crate::net_trace!("flush: sending {:?}", change);
        self.change_network(change, sender);
    }

    /// Sends a change of the routing mode or TUN mode to the daemon on another thread. A running engine
    /// restarts on a new routing mode, so it gets the time connecting gets.
    fn change_network(&mut self, change: NetworkChange, sender: &ComponentSender<Self>) {
        self.network_busy = true;
        self.network_epoch += 1;
        self.network_failure = None;
        crate::net_trace!("send {:?} (epoch {})", change, self.network_epoch);
        // What the user chose stands on the page until the daemon has answered.
        if let Some(network) = self.network.as_mut() {
            change.apply(network);
        }
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        thread::spawn(move || {
            let (command, args) = change.request();
            let answer = link.ask(command, args, PRESS_PATIENCE).map(|_| ());
            crate::net_trace!("answer to {:?}: {:?}", change, answer);
            let _ = input.send(Show::NetworkDone(answer));
        });
    }

    /// Sends the button's command to the daemon on another thread.
    fn press(&mut self, press: Press, sender: &ComponentSender<Self>) {
        self.pending = press.pending();
        self.failure = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        thread::spawn(move || {
            let answer = link
                .ask(press.command(), json!({}), PRESS_PATIENCE)
                .map(|_| ());
            let _ = input.send(Show::Pressed(answer));
        });
    }

    /// How the mesh page can reach the core.
    fn mesh_link(&self) -> MeshLink {
        match self.core {
            LinkState::Connecting => MeshLink::Connecting,
            LinkState::Connected { .. } => MeshLink::Connected,
            LinkState::Unavailable { .. } => MeshLink::Unavailable,
        }
    }

    /// The mesh page for what is known now.
    fn mesh_shown(&self) -> mesh::Shown {
        let mut shown = mesh::shown(
            self.language,
            self.mesh_link(),
            self.mesh.demo,
            self.mesh.answers.as_ref(),
            self.mesh.unavailable,
            &self.mesh.query,
            self.mesh.refusal.as_deref(),
        );
        if let (Some(wanted), Some(header)) = (self.mesh.joining, shown.header.as_mut()) {
            // The switch shows the state asked for, not the old answer, until the core has done it.
            mesh::press_header(self.language, header, wanted);
        }
        shown
    }

    /// Asks the daemon about the mesh on another thread, unless an earlier question is still out. The status
    /// is asked for at every tick (it decides whether the sidebar shows the entry); the rest of the round only
    /// while the mesh page is the one shown.
    fn refresh_mesh(&self, sender: &ComponentSender<Self>) {
        if !self.core_answers() || self.mesh.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let whole = sections::ALL[self.current].id == sections::MESH;
        let link = Arc::clone(&self.link);
        let asking = Arc::clone(&self.mesh.asking);
        let input = sender.input_sender().clone();
        let query = self.mesh.query.clone();
        let (demo, variant, language, era) =
            (self.mesh.demo, self.mesh.variant, self.language, self.era);
        thread::spawn(move || {
            let reply = ask_mesh(&link, demo, variant, language, &query, whole);
            asking.store(false, Ordering::SeqCst);
            let _ = input.send(Show::Mesh(era, query, reply));
        });
    }

    /// Joins or leaves the network the page shows, on another thread. Nothing is sent in demo mode.
    fn join_mesh(&mut self, wanted: bool, sender: &ComponentSender<Self>) {
        let network = self
            .mesh
            .answers
            .as_ref()
            .and_then(|answers| answers.status.network.as_ref())
            .map(|network| network.id.clone());
        let Some(network) = network else {
            return;
        };
        if self.mesh.demo {
            // The switch stays usable in demo mode; it turns back and the page says nothing was joined or left.
            self.mesh.refusal = Some("demo".to_owned());
            return;
        }
        if !self.core_answers() || self.mesh.joining.is_some() {
            return;
        }
        self.mesh.joining = Some(wanted);
        self.mesh.refusal = None;
        let link = Arc::clone(&self.link);
        let input = sender.input_sender().clone();
        let era = self.era;
        thread::spawn(move || {
            let code = match link.ask(
                mesh::Status::JOIN_COMMAND,
                mesh::Status::join_args(&network, wanted),
                PRESS_PATIENCE,
            ) {
                Ok(answer) => mesh::Status::refusal_code(&answer),
                Err(_) => Some("other".to_owned()),
            };
            let _ = input.send(Show::MeshJoined(era, code));
        });
    }

    /// The line at the foot of the sidebar. Why the daemon does not answer is for the log, not for here.
    fn core_text(&self) -> String {
        match &self.core {
            LinkState::Connecting => self.text("core.connecting").to_owned(),
            LinkState::Connected { core_version } => crate::core_compat::connected_text(
                self.language,
                crate::core_compat::APP_VERSION,
                core_version,
            ),
            LinkState::Unavailable { .. } => self.text("core.unavailable").to_owned(),
        }
    }
}

/// Whether an error of the link is the core refusing the question (a core built without a mesh), and not the link
/// failing or the answer being slow.
fn refused(problem: &str) -> bool {
    !["did not answer in time", "closed", "not connected"]
        .iter()
        .any(|transient| problem.contains(transient))
}

/// Asks the daemon about the mesh: its status (the demo snapshot replaces the answer to that one question, the
/// shared `view.mesh_*` questions are always the daemon's) and, for `whole`, what the page shows made of it.
fn ask_mesh(
    link: &CoreLink,
    demo: bool,
    variant: Option<&'static str>,
    language: Language,
    query: &MeshQuery,
    whole: bool,
) -> MeshReply {
    let paired = if whole && !demo {
        match link.ask(
            mesh::Status::WITH_CAPABILITIES_COMMAND,
            json!({}),
            ASK_PATIENCE,
        ) {
            Ok(answer) => Some(answer),
            Err(problem)
                if problem.strip_prefix("unknown command ")
                    == Some(mesh::Status::WITH_CAPABILITIES_COMMAND) =>
            {
                None
            }
            Err(problem) if refused(&problem) => return MeshReply::Unavailable,
            Err(_) => return MeshReply::Failed,
        }
    } else {
        None
    };
    let (snapshot, capabilities) = if demo {
        (
            mesh::demo::status(language, variant),
            json!({ "capabilities": {
                "mesh": true,
                "mesh_features": ["mesh_region_requests", "mesh_region_request_state"],
                "mesh_commands": [
                    "mesh_set_paths", "mesh_set_policy", "mesh_set_relay",
                    "mesh_set_host_mode", "mesh_advertise", "mesh_withdraw",
                ],
            } }),
        )
    } else if let Some(paired) = paired {
        (paired["status"].clone(), paired["capabilities"].clone())
    } else {
        match link.ask(mesh::Status::COMMAND, mesh::Status::args(), ASK_PATIENCE) {
            Ok(answer) => (answer, Value::Null),
            // A core built without a mesh refuses the command; a slow or lost answer is asked for again.
            Err(problem) if refused(&problem) => return MeshReply::Unavailable,
            Err(_) => return MeshReply::Failed,
        }
    };
    let status = mesh::Status::read(&snapshot);
    if !status.available {
        return MeshReply::Unavailable;
    }
    if !whole {
        // The sidebar's dot follows the notices also while the page is not shown.
        let Ok(entry) = link.ask(
            mesh::Entry::COMMAND,
            mesh::Entry::args(&status.raw),
            ASK_PATIENCE,
        ) else {
            return MeshReply::Failed;
        };
        let attention = mesh::Entry::read(&entry).attention;
        return MeshReply::Status(Box::new(status), attention);
    }
    let ask = |command: &str, args: serde_json::Value| link.ask(command, args, ASK_PATIENCE);
    let (Ok(entry), Ok(notices)) = (
        ask(mesh::Entry::COMMAND, mesh::Entry::args(&status.raw)),
        ask(mesh::Notice::COMMAND, mesh::Entry::args(&status.raw)),
    ) else {
        return MeshReply::Failed;
    };
    // The members the core did not answer are an error with a retry (as the subnets and the paths are), not the list
    // that was shown before.
    let members = ask(mesh::Members::COMMAND, query.args(&status.raw))
        .ok()
        .map(|answer| mesh::Members::read(&answer));
    let region = ask(
        MeshRegion::COMMAND,
        json!({ "status": &status.raw, "capabilities": &capabilities }),
    )
    .ok()
    .map(|answer| {
        let mut region = MeshRegion::read(&answer);
        // An older daemon also supplies the region view and may infer actions from status alone.
        if capabilities.is_null() {
            region.can_request = false;
            region.can_withdraw = false;
        }
        region
    });
    // The segments of the subnets and the paths are asked for in the same round; a core that does not answer them
    // fails those segments (an error with a retry) rather than the whole page.
    let subnets = ask(
        mesh::Subnets::COMMAND,
        mesh::Subnets::args(&status.raw, &query.search),
    )
    .ok()
    .map(|answer| mesh::Subnets::read(&answer));
    let paths = ask(mesh::Paths::COMMAND, mesh::Entry::args(&status.raw))
        .ok()
        .map(|answer| mesh::Paths::read(&answer));
    let failed = mesh::Failed {
        members: members.is_none(),
        subnets: subnets.is_none(),
        paths: paths.is_none(),
    };
    MeshReply::Round(Box::new(MeshAnswers {
        entry: mesh::Entry::read(&entry),
        members: members.unwrap_or_else(|| mesh::Members::read(&json!({}))),
        notices: mesh::Notice::read(&notices),
        subnets,
        paths,
        region,
        failed,
        status,
    }))
}

/// What the mesh page sends to the core. A request that changes the network is not sent in demo mode (the page is
/// told so, as the core's refusal); the others are asked on another thread, and the page is told what came of it on
/// this one. A change that was taken makes the window ask for the network as it is now.
fn mesh_sender(
    link: Arc<CoreLink>,
    state: &MeshState,
    sender: ComponentSender<Shell>,
) -> impl Fn(MeshRequest, Box<dyn FnOnce(Outcome)>) + 'static {
    let (demo, variant) = (state.demo, state.variant);
    move |request, answered| {
        if demo {
            let outcome = Outcome {
                code: request.changes.then(|| "demo_change".to_owned()),
                answer: if request.changes {
                    Value::Null
                } else {
                    mesh::demo::form_answer(request.command, variant)
                },
            };
            answered(outcome);
            return;
        }
        let changes = request.changes;
        if changes {
            sender.input(Show::MeshChanging);
        }
        let link = Arc::clone(&link);
        let task = gio::spawn_blocking(move || {
            match link.ask(request.command, request.args, PRESS_PATIENCE) {
                Ok(answer) => Outcome {
                    code: mesh::Status::refusal_code(&answer),
                    answer,
                },
                Err(_) => Outcome {
                    code: Some("other".to_owned()),
                    answer: Value::Null,
                },
            }
        });
        let sender = sender.clone();
        glib::spawn_future_local(async move {
            let outcome = task.await.unwrap_or_else(|_| Outcome {
                code: Some("other".to_owned()),
                answer: Value::Null,
            });
            let taken = outcome.code.is_none();
            answered(outcome);
            if changes {
                sender.input(Show::MeshChanged(taken));
            }
        });
    }
}

/// Starts looking for the daemon. The window answers what the daemon asks of this user's session (the
/// desktop's proxy settings); each change of the link comes back to the window as [`Show::Core`].
fn link(socket: Option<String>, sender: &ComponentSender<Shell>) -> CoreLink {
    let desktop = Desktop::from_env();
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("anixops-net"));
    // The login entry is an autostart file of this user's session, which the window writes for the daemon.
    let session = LocalSession::new(
        desktop,
        client_session::autostart::autostart_dir(),
        executable,
    );
    // What the daemon tells the window without being asked: a notification, handed to the window's own thread.
    let notices = sender.input_sender().clone();
    let confirmations = sender.input_sender().clone();
    let end = WindowEnd::new(desktop, Box::new(session), move |name, payload| {
        if name == "notice" {
            let field = |key: &str| {
                payload
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let _ = notices.send(Show::Notice(field("title"), field("body")));
        }
    })
    // An AI tool's action waits for the user's answer here: asked on the window's own thread, which this thread
    // (the one that reads the daemon's channel) waits for, for a little longer than the dialog does.
    .with_confirm(move |action| {
        let (reply, answer) = std::sync::mpsc::channel();
        confirmations
            .send(Show::Confirm(action, reply))
            .map_err(|_| "the window is gone".to_owned())?;
        match answer.recv_timeout(Duration::from_secs(
            u64::from(crate::agent_confirm::PATIENCE_SECONDS) + 5,
        )) {
            Ok(answer) => answer,
            Err(_) => Ok(crate::agent_confirm::no_answer()),
        }
    });
    let mut options = LinkOptions::new(env!("CARGO_PKG_VERSION"));
    if let Some(socket) = socket {
        options.endpoint = socket;
    }
    let input = sender.input_sender().clone();
    CoreLink::start(options, Arc::new(end), move |state| {
        // The window is gone when this fails, and the link with it.
        let _ = input.send(Show::Core(state.clone()));
    })
}

/// One row of the sidebar: the section's icon and name.
/// The mesh row also returns its dot of attention, hidden until a notice stands.
fn row(section: &Section, name: &str) -> (gtk::ListBoxRow, Option<gtk::Image>) {
    let icon = gtk::Image::from_icon_name(section.icon);
    // The 16 px symbolic icon of the macOS-like sidebar.
    icon.set_pixel_size(16);
    // The name beside it says what the row is; the icon adds nothing for a screen reader.
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&icon);
    // The name's glyphs are centred in the row, as the icon is.
    let centred = crate::optical::OpticalBox::new(&label, &label);
    // The mesh row's dot follows the name; every other row's name fills the row.
    centred.set_hexpand(section.id != sections::MESH);
    line.append(&centred);
    // The dot says that there is something to read on the page; the row's description says it in words, so that
    // it is not left to the colour.
    let dot = (section.id == sections::MESH).then(|| {
        let dot = gtk::Image::from_icon_name("media-record-symbolic");
        dot.set_pixel_size(8);
        dot.set_valign(gtk::Align::Center);
        dot.add_css_class("warning");
        dot.set_accessible_role(gtk::AccessibleRole::Presentation);
        dot.set_widget_name("nav-mesh-attention");
        dot.set_visible(false);
        line.append(&dot);
        dot
    });
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row.set_widget_name(&format!("nav-{}", section.id));
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    (row, dot)
}

/// The list a section's row is in, and the row's place in that list.
fn place(index: usize) -> (bool, i32) {
    let footer = sections::ALL[index].footer;
    let before = sections::ALL[..index]
        .iter()
        .filter(|section| sections::is_shown(section) && section.footer == footer)
        .count();
    (footer, before as i32)
}

/// The section behind a row of one of the two lists.
fn section_at(footer: bool, row: i32) -> Option<usize> {
    sections::ALL
        .iter()
        .enumerate()
        .filter(|(_, section)| sections::is_shown(section) && section.footer == footer)
        .nth(usize::try_from(row).ok()?)
        .map(|(index, _)| index)
}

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
            link: Arc::new(link(launch.socket, &sender)),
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
            // A screenshot of the demo mesh page is taken once the page has what it shows.
            waiting: Arc::new(AtomicBool::new(
                launch.screenshot.is_some() && launch.demo_mesh && launch.page == sections::MESH,
            )),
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
            let (row, dot) = row(section, model.text(section.title));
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
        if let Some(dialog) = launch.mesh_dialog {
            mesh.open_dialog_on_show(dialog);
        }
        let activity = ActivityPage::new(model.language, Arc::clone(&model.link));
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
        let title = adw::WindowTitle::new(model.text(sections::ALL[model.current].title), "");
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

        widgets.content.set_title(self.text(section.title));
        widgets.title.set_title(self.text(section.title));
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

/// Draws the window into `file` and then destroys it. A window that has no size yet is waited for, up
/// to `deadline`, and then given `SETTLE` again so the page it shows has laid out before it is drawn.
///
/// `waiting` is set while the page the picture is of still waits for what it shows (the mesh page's answers from
/// the daemon): the picture waits for it too, up to `deadline`, and then gives the page `SETTLE` to lay out.
fn shoot(
    window: adw::ApplicationWindow,
    file: PathBuf,
    meta: Meta,
    deadline: Instant,
    waiting: Arc<AtomicBool>,
) {
    if waiting.load(Ordering::SeqCst) && Instant::now() < deadline {
        glib::timeout_add_local_once(SIZE_POLL, move || {
            if waiting.load(Ordering::SeqCst) {
                shoot(window, file, meta, deadline, waiting);
            } else {
                glib::timeout_add_local_once(SETTLE, move || {
                    shoot(window, file, meta, deadline, waiting);
                });
            }
        });
        return;
    }
    if !has_size(&window) && Instant::now() < deadline {
        glib::timeout_add_local_once(SIZE_POLL, move || {
            if has_size(&window) {
                glib::timeout_add_local_once(SETTLE, move || {
                    shoot(window, file, meta, deadline, waiting);
                });
            } else {
                shoot(window, file, meta, deadline, waiting);
            }
        });
        return;
    }
    draw_after_paint(window, file, meta, deadline);
}

/// Says why there is no picture and makes the run fail.
fn shot_failed(file: &std::path::Path, problem: &str) {
    eprintln!(
        "anixops-net: no screenshot at {}: {problem}",
        file.display()
    );
    FAILED.store(true, Ordering::SeqCst);
}

/// Draws the picture from the window's frame clock, right after GTK has laid out and painted the window: a window
/// that is asked to paint again and is drawn into a file in the handler of that paint is always one that has its
/// allocation, which a picture taken at a timer's whim may not have. If no paint comes before `deadline` the
/// picture is not taken and the run fails with that reason.
fn draw_after_paint(window: adw::ApplicationWindow, file: PathBuf, meta: Meta, deadline: Instant) {
    let Some(clock) = window.frame_clock() else {
        shot_failed(&file, "the window has no frame clock");
        window.destroy();
        return;
    };
    let finished = std::rc::Rc::new(std::cell::Cell::new(false));
    let handler: std::rc::Rc<std::cell::RefCell<Option<glib::SignalHandlerId>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let id = clock.connect_after_paint({
        let (window, file) = (window.clone(), file.clone());
        let (finished, handler) = (finished.clone(), handler.clone());
        move |clock| {
            if finished.replace(true) {
                return;
            }
            if let Some(id) = handler.borrow_mut().take() {
                clock.disconnect(id);
            }
            if let Err(problem) = draw(&window, &file, meta) {
                shot_failed(&file, &problem);
            }
            // The picture is done and the application ends with it: a settings window that is destroyed under its
            // parent does not always end the run, so the run is ended here.
            if let Some(application) = gio::Application::default() {
                application.quit();
            }
            // Not `close`: with a dialog over the window, that closes the dialog and leaves the window
            // open.
            window.destroy();
        }
    });
    *handler.borrow_mut() = Some(id);
    // Nothing is waited for in a loop: one timer for the deadline, and the paint that is asked for now.
    let patience = deadline
        .saturating_duration_since(Instant::now())
        .max(PAINT_PATIENCE);
    glib::timeout_add_local_once(patience, {
        let (window, file) = (window.clone(), file.clone());
        move || {
            if finished.replace(true) {
                return;
            }
            if let Some(id) = handler.borrow_mut().take() {
                if let Some(clock) = window.frame_clock() {
                    clock.disconnect(id);
                }
            }
            shot_failed(&file, "the window was not painted before the deadline");
            window.destroy();
        }
    });
    window.queue_draw();
}

/// The window has a size and is on the screen: a window that is not mapped yet has nothing to draw, which a
/// picture taken then reports as 「the window drew nothing」.
fn has_size(window: &adw::ApplicationWindow) -> bool {
    window.width() > 0 && window.height() > 0 && window.is_mapped()
}

/// Draws the window as it is now into a PNG file, with the window's own renderer, and writes the layout of
/// its widgets next to it (`<name>.layout.json`).
fn draw(window: &adw::ApplicationWindow, file: &std::path::Path, meta: Meta) -> Result<(), String> {
    let (width, height) = (window.width(), window.height());
    if width <= 0 || height <= 0 {
        return Err("the window has no size yet".to_owned());
    }
    let snapshot = gtk::Snapshot::new();
    // One file pixel per device pixel: on a display scaled by two the picture has twice the pixels.
    let scale = window.scale_factor().max(1) as f32;
    snapshot.scale(scale, scale);
    // At the paintable's own size, which is the window with its decoration around the `width` x `height` of
    // its content: any other size scales the picture.
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let (full_width, full_height) =
        match (paintable.intrinsic_width(), paintable.intrinsic_height()) {
            (w, h) if w > 0 && h > 0 => (f64::from(w), f64::from(h)),
            _ => (f64::from(width), f64::from(height)),
        };
    paintable.snapshot(&snapshot, full_width, full_height);
    let node = snapshot.to_node().ok_or("the window drew nothing")?;
    let renderer = window.renderer().ok_or("the window has no renderer")?;
    let texture = renderer.render_texture(node, None);
    if let Some(folder) = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    texture
        .save_to_png(file)
        .map_err(|error| error.to_string())?;
    layout_dump::write(window, file, meta, (full_width, full_height))
}

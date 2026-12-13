//! The window's questions to the daemon and what it does with the answers.

use super::*;

impl Shell {
    pub(super) fn text(&self, id: &str) -> &'static str {
        client_strings::text(self.language, id)
    }

    pub(super) fn core_answers(&self) -> bool {
        matches!(self.core, LinkState::Connected { .. })
    }

    /// The overview page for what is known now.
    pub(super) fn overview_shown(&self) -> overview::Shown {
        overview::shown(
            self.language,
            self.core_answers(),
            self.overview.as_ref(),
            self.pending,
            self.failure.as_deref().or(self.trouble.as_deref()),
        )
    }

    /// The routing mode and TUN mode for what is known now.
    pub(super) fn network_shown(&self) -> net::Shown {
        net::shown(
            self.language,
            self.core_answers(),
            self.network.as_ref(),
            self.network_busy || self.pending != Pending::Nothing,
            self.network_failure.as_deref(),
        )
    }

    /// The proxies page for what is known now.
    pub(super) fn proxies_shown(&self) -> proxies::Shown {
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
    pub(super) fn list(&self, sender: &ComponentSender<Self>) {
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
    pub(super) fn list_connections(&self, sender: &ComponentSender<Self>) {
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
    pub(super) fn close_connections(&mut self, id: Option<u64>, sender: &ComponentSender<Self>) {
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
    pub(super) fn connections_shown(&self) -> Option<connections::Shown> {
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
    pub(super) fn choose(&mut self, choice: Choice, sender: &ComponentSender<Self>) {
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
    pub(super) fn details(&self, id: String, sender: &ComponentSender<Self>) {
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
    pub(super) fn save_node(&mut self, draft: Draft, sender: &ComponentSender<Self>) {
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
    pub(super) fn forget_checkup(&mut self) {
        self.checkups = self.checkups.wrapping_add(1);
        self.checkup = checkup::Shown::default();
    }

    /// Has the daemon run a checkup of the node that is shown, on another thread; `throughput` adds the
    /// download.
    pub(super) fn check_node(&mut self, throughput: bool, sender: &ComponentSender<Self>) {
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
    pub(super) fn remove_node(&mut self, sender: &ComponentSender<Self>) {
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
    pub(super) fn change(&mut self, change: Change, sender: &ComponentSender<Self>) {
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
    pub(super) fn act(&mut self, action: Action, sender: &ComponentSender<Self>) {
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
    pub(super) fn refresh(&self, sender: &ComponentSender<Self>) {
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
    pub(super) fn send_waiting_network(&mut self, sender: &ComponentSender<Self>) {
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
    pub(super) fn change_network(&mut self, change: NetworkChange, sender: &ComponentSender<Self>) {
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
    pub(super) fn press(&mut self, press: Press, sender: &ComponentSender<Self>) {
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
    pub(super) fn mesh_shown(&self) -> mesh::Shown {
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
    pub(super) fn refresh_mesh(&self, sender: &ComponentSender<Self>) {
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
    pub(super) fn join_mesh(&mut self, wanted: bool, sender: &ComponentSender<Self>) {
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
    pub(super) fn core_text(&self) -> String {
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

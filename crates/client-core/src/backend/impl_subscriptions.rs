use super::*;

impl Backend {
    /// Saves a newly fetched source. `content` is the URL's body, the file, or the pasted links.
    pub fn import(&mut self, location: &str, content: &str) -> Result<OperationResult, String> {
        let nodes = engine::parse_nodes(content)?;
        let supported = nodes
            .iter()
            .filter(|node| engine::is_supported(node))
            .count();
        if supported == 0 {
            return Err(refusal::coded(
                NO_SUPPORTED_NODES,
                "none of the nodes can run on the embedded engine yet",
            ));
        }
        // Share links pasted again join the ones pasted before: one "pasted links", not one per paste.
        let earlier = (location == PASTED_LOCATION)
            .then(|| self.pasted_links())
            .flatten();
        if let Some((id, before)) = earlier {
            let Some(joined) = join_links(&before, content) else {
                // Every link is there already. The pasted links become the subscription in use, as after
                // any import.
                self.state.select_source(&id);
                let saved = self.save();
                self.reload_nodes();
                saved?;
                return done("links.imported_before", "These links were imported before");
            };
            let count = engine::parse_nodes(&joined)?.len();
            if let Err(error) = self.store.write_source(&id, &joined) {
                return Err(format!("the subscription could not be saved: {error}"));
            }
            let time = now();
            self.state.select_source(&id);
            if let Some(source) = self.state.sources.iter_mut().find(|source| source.id == id) {
                source.node_count = Some(count);
                let old = client_sync::record_id(client_sync::kind::PASTED_SOURCE, &[&before]);
                source.replaces.insert(0, old);
                source
                    .replaces
                    .truncate(client_sync_host::mapping::REPLACES_LIMIT);
                source.last_success = Some(time);
                source.last_attempt = Some(time);
                source.last_error = None;
                source.failures = 0;
            }
        } else {
            let id = self.state.add_source(location, now());
            if let Some(source) = self.state.sources.iter_mut().find(|source| source.id == id) {
                source.node_count = Some(nodes.len());
            }
            if let Err(error) = self.store.write_source(&id, content) {
                self.state.remove_source(&id);
                return Err(format!("the subscription could not be saved: {error}"));
            }
        }
        self.state.selected_node = None;
        self.state.group_choices.clear();
        let saved = self.save();
        self.reload_nodes();
        saved?;
        let message = format!("Imported {supported} of {} nodes", nodes.len());
        self.log(LogLevel::Info, &message);
        Ok(OperationResult::coded("nodes.imported", message)
            .with("supported", supported)
            .with("total", nodes.len()))
    }

    /// The share links pasted before, if the user did not give them a name of their own: their id and
    /// what was pasted.
    fn pasted_links(&self) -> Option<(String, String)> {
        let source = self.state.sources.iter().find(|source| is_pasted(source))?;
        let content = self.store.read_source(&source.id).ok()?;
        Some((source.id.clone(), content))
    }

    /// The selected source's URL when it can be fetched again.
    pub fn refreshable_location(&self) -> Option<(String, String)> {
        self.state
            .selected_source()
            .filter(|source| source.refreshable())
            .map(|source| (source.id.clone(), source.location.clone()))
    }

    /// Records a refresh of source `id`: the new content, or why it failed. A source removed while it was being
    /// downloaded stays removed: nothing of it is written again and the refresh is not reported as an update.
    /// The new content is on disk before the node edits made to the old one are dropped, so a failed refresh
    /// leaves the old content and its edits together.
    pub fn finish_refresh(
        &mut self,
        id: &str,
        fetched: Result<String, String>,
    ) -> Result<OperationResult, String> {
        let Some(source) = self.state.sources.iter().find(|source| source.id == id) else {
            return Err(refusal::coded(
                "error.subscription_removed",
                "the subscription was removed while it was updating",
            ));
        };
        let downloaded = source.last_success.is_some();
        let time = now();
        let parsed =
            fetched.and_then(|content| engine::parse_nodes(&content).map(|nodes| (content, nodes)));
        // A source sync added has no content yet: its first download keeps the node edits synced with it.
        let had_content = downloaded || self.store.read_source(id).is_ok();
        let result = match parsed {
            // An update brings back what the provider serves (`node_edits`), once its content is saved.
            Ok((content, nodes)) => self
                .store_refreshed(id, &content, had_content)
                .map(|()| nodes.len()),
            Err(error) => Err(error),
        };
        self.record_attempt(id, time, &result);
        // The state is saved before the line is logged, so a log that fails cannot lose the update.
        let saved = self.save();
        self.reload_nodes();
        let name = self.source_name(id);
        match &result {
            Ok(count) => self.log(
                LogLevel::Info,
                &format!("subscription {name} updated: {count} nodes"),
            ),
            Err(error) => self.log(
                LogLevel::Error,
                &format!("subscription {name} update failed: {error}"),
            ),
        }
        saved?;
        result.map(|count| {
            OperationResult::coded(
                "subscription.updated_count",
                format!("Subscription updated: {count} nodes"),
            )
            .with("count", count)
        })
    }

    /// Saves the downloaded content of source `id`, then supersedes the node edits made to the old one.
    fn store_refreshed(&self, id: &str, content: &str, had_content: bool) -> Result<(), String> {
        self.store
            .write_source(id, content)
            .map_err(|error| format!("the subscription could not be saved: {error}"))?;
        if !had_content {
            return Ok(());
        }
        self.supersede_node_edits(id).map_err(|error| {
            format!("the subscription was saved but its node edits could not be dropped: {error}")
        })
    }

    /// Notes on source `id` how its update at `time` went.
    fn record_attempt(&mut self, id: &str, time: u64, result: &Result<usize, String>) {
        let Some(source) = self.state.sources.iter_mut().find(|source| source.id == id) else {
            return;
        };
        source.last_attempt = Some(time);
        match result {
            Ok(count) => {
                source.last_success = Some(time);
                source.last_error = None;
                source.node_count = Some(*count);
                source.failures = 0;
            }
            Err(error) => {
                source.last_error = Some(app_log::redact(error));
                source.failures = source.failures.saturating_add(1);
            }
        }
    }

    pub fn select_subscription(&mut self, id: &str) -> Result<OperationResult, String> {
        if !self.state.select_source(id) {
            return Err(refusal::coded(
                SUBSCRIPTION_MISSING,
                "the subscription was not found",
            ));
        }
        self.state.selected_node = None;
        self.state.group_choices.clear();
        let saved = self.save();
        self.reload_nodes();
        saved?;
        done(
            "subscription.selected_reconnect",
            "Subscription selected; reconnect to use it",
        )
    }

    pub fn remove_subscription(&mut self, id: &str) -> Result<OperationResult, String> {
        let was_selected = self
            .state
            .selected_source()
            .is_some_and(|source| source.id == id);
        if !self.state.remove_source(id) {
            return Err(refusal::coded(
                SUBSCRIPTION_MISSING,
                "the subscription was not found",
            ));
        }
        if was_selected {
            self.state.group_choices.clear();
        }
        self.store.remove_source(id);
        let _ = self.remove_node_edits(id);
        let saved = self.save();
        self.reload_nodes();
        saved?;
        done("subscription.removed", "Subscription removed")
    }
}

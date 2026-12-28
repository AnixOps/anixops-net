use super::*;
use node_edits::NodeForm;
use std::io;

impl Backend {
    pub fn switch_node(&mut self, node_id: &str) -> Result<OperationResult, String> {
        let Some(node) = self
            .nodes
            .iter()
            .find(|node| node.id == node_id && engine::is_supported(node))
            .cloned()
        else {
            return self.switch_to_other_source(node_id);
        };
        // In a routed profile a node switch picks the node in the main select group.
        if let Some(profile) = self.routed() {
            let group = profile::switch_group_for_node(&profile, &node.id).ok_or(
                "the policy groups choose this subscription's nodes; switch them on the Rules page",
            )?;
            return self.select_group_member(&group, &node.id);
        }
        self.state.selected_node = Some(node.id.clone());
        self.save()?;
        self.restart_if_running()?;
        Ok(
            OperationResult::coded("node.switched_to", format!("Switched to {}", node.name))
                .with("node", &node.name),
        )
    }

    /// Switches to a node of another source: through its linked policy group when the selected source's rules
    /// include it, else by selecting that source and its node.
    fn switch_to_other_source(&mut self, id: &str) -> Result<OperationResult, String> {
        let (other, node) = self.other_node(id).ok_or_else(node_missing)?;
        let (source_id, node_id, name, group_id) = (
            other.id.clone(),
            node.id.clone(),
            node.name.clone(),
            other.group_id(),
        );
        if let Some(mut profile) = self.routed() {
            if profile::set_group_default(&mut profile, &group_id, id).is_ok() {
                let mut choices = vec![(group_id.clone(), id.to_string())];
                if let Some(main) = profile::switch_group_for_node(&profile, &group_id) {
                    profile::set_group_default(&mut profile, &main, &group_id)?;
                    choices.push((main, group_id));
                }
                self.state.group_choices.extend(choices);
                self.save()?;
                self.restart_if_running()?;
                return Ok(OperationResult::coded(
                    "node.switched_to",
                    format!("Switched to {name}"),
                )
                .with("node", &name));
            }
        }
        self.state.select_source(&source_id);
        self.state.selected_node = None;
        self.state.group_choices.clear();
        let saved = self.save();
        self.reload_nodes();
        saved?;
        // A routed subscription whose main group cannot pick the node still runs, on its own choices.
        self.switch_node(&node_id).or_else(|_| {
            self.restart_if_running()?;
            Ok(OperationResult::coded(
                "subscription.switched_groups_choose",
                format!(
                    "Switched to the subscription with {name}; its policy groups choose the node"
                ),
            )
            .with("name", &name))
        })
    }

    /// The nodes to build node `id`'s delay test from, its id among them and its name, for tests run
    /// outside the lock.
    pub fn delay_target(&self, id: &str) -> Option<(Vec<NodeDescriptor>, String, String)> {
        if let Some(node) = self.nodes.iter().find(|node| node.id == id) {
            return Some((self.nodes.clone(), node.id.clone(), node.name.clone()));
        }
        let (other, node) = self.other_node(id)?;
        Some((other.nodes.clone(), node.id.clone(), node.name.clone()))
    }

    /// The share link of a node of the selected source or of another source.
    pub fn share_link(&self, id: &str) -> Result<String, String> {
        let node = self
            .nodes
            .iter()
            .find(|node| node.id == id)
            .or_else(|| self.other_node(id).map(|(_, node)| node))
            .ok_or_else(node_missing)?;
        engine::share_link(node)
    }

    /// What a window shows about one node of the selected source or of another source.
    pub fn node_details(&self, id: &str) -> Result<NodeDetails, String> {
        let own = self.nodes.iter().find(|node| node.id == id);
        let node = own
            .or_else(|| self.other_node(id).map(|(_, node)| node))
            .ok_or_else(node_missing)?;
        let keep = match own {
            None => Some("other"),
            Some(_) => match self.node_form(id)?.keep_reason {
                None => None,
                Some(node_edits::KEEP_LAST) => Some("last"),
                Some(_) => Some("used"),
            },
        };
        let link = engine::share_link(node).ok();
        Ok(NodeDetails {
            id: id.to_string(),
            name: node.name.clone(),
            protocol: engine::protocol_name(&node.protocol),
            server: node.endpoint.host.clone(),
            port: node.endpoint.port,
            editable: own.is_some(),
            keep,
            qr: link
                .as_deref()
                .and_then(|link| desktop_mitm::phone::qr_rows(link).ok()),
            link,
        })
    }

    /// The saved node edits of source `id`.
    pub(super) fn node_edits_path(&self, id: &str) -> PathBuf {
        self.store
            .dir()
            .join("node-edits")
            .join(format!("{id}.json"))
    }

    pub(super) fn remove_node_edits(&self, id: &str) -> io::Result<()> {
        NodeEdits::default().save(&self.node_edits_path(id))
    }

    /// The saved edits of source `id`; an error when the file is there and cannot be read.
    pub(super) fn saved_node_edits(&self, id: &str) -> io::Result<NodeEdits> {
        match std::fs::read_to_string(self.node_edits_path(id)) {
            Ok(text) => serde_json::from_str(&text).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(NodeEdits::default()),
            Err(error) => Err(error),
        }
    }

    /// Takes the edits of source `id` out of effect after an update. With a sync base they are parked, not
    /// deleted: deleting would be synced as a deletion and remove them on every device.
    pub(super) fn supersede_node_edits(&self, id: &str) -> io::Result<()> {
        let saved = self.saved_node_edits(id);
        // A damaged file must not stop every later update: it is kept aside.
        let damaged = [io::ErrorKind::Other, io::ErrorKind::InvalidData];
        if saved.as_ref().is_err_and(|e| damaged.contains(&e.kind())) {
            return self.set_aside_node_edits(id, now());
        }
        if !sync::has_base(&self.store)? {
            return self.remove_node_edits(id);
        }
        let mut edits = saved?;
        edits.park();
        edits.save(&self.node_edits_path(id))
    }

    /// The edit form of a node of the selected source.
    pub fn node_form(&self, id: &str) -> Result<NodeForm, String> {
        let profile = self
            .routed_profile
            .as_deref()
            .and_then(|profile| serde_json::from_str::<Value>(profile).ok());
        node_edits::form(&self.nodes, profile.as_ref(), id).ok_or_else(|| {
            refusal::coded(
                "error.node_not_editable",
                "only nodes of the selected subscription can be edited",
            )
        })
    }

    /// Gives a node of the selected source a new name, server and port until the subscription is updated.
    /// A running engine restarts on it.
    pub fn edit_node(
        &mut self,
        id: &str,
        name: &str,
        server: &str,
        port: &str,
    ) -> Result<OperationResult, String> {
        let change = node_edits::check(name, server, port)?;
        self.node_form(id)?;
        self.change_node_edits(|edits| edits.change(id, change))?;
        if self.restart_if_running()? {
            return done(
                "node.edit_saved_restarted",
                "Node saved; the engine restarted with it",
            );
        }
        done("node.edit_saved", "Node saved")
    }

    /// Removes a node of the selected source until the subscription is updated. A running engine restarts on it.
    pub fn remove_node(&mut self, id: &str) -> Result<OperationResult, String> {
        if let Some(reason) = self.node_form(id)?.keep_reason {
            return Err(reason.to_string());
        }
        self.change_node_edits(|edits| edits.remove(id))?;
        if self.state.selected_node.as_deref() == Some(id) {
            self.state.selected_node = None;
            self.save()?;
        }
        if self.restart_if_running()? {
            return done(
                "node.removed_restarted",
                "Node removed; the engine restarted without it",
            );
        }
        done("node.removed", "Node removed")
    }

    fn change_node_edits(&mut self, change: impl FnOnce(&mut NodeEdits)) -> Result<(), String> {
        let source = self
            .state
            .selected_source()
            .ok_or_else(|| refusal::coded("error.no_subscription", "no subscription is selected"))?
            .id
            .clone();
        // A damaged file is not overwritten: what it holds would be gone, and synced as deleted.
        let mut edits = self
            .saved_node_edits(&source)
            .map_err(|error| format!("the saved node edits cannot be read: {error}"))?;
        let path = self.node_edits_path(&source);
        change(&mut edits);
        edits
            .save(&path)
            .map_err(|error| format!("the node edit could not be saved: {error}"))?;
        self.reload_nodes();
        Ok(())
    }

    /// The listed nodes, for a batch delay test run outside the lock; `None` for an id no source has.
    pub fn delay_nodes(&self, ids: &[String]) -> Vec<(String, Option<NodeDescriptor>)> {
        ids.iter()
            .map(|id| {
                let node = self
                    .nodes
                    .iter()
                    .find(|node| node.id == *id)
                    .or_else(|| self.other_node(id).map(|(_, node)| node))
                    .cloned();
                (id.clone(), node)
            })
            .collect()
    }

    /// The current nodes, for delay tests run outside the lock.
    pub fn node_list(&self) -> Vec<NodeDescriptor> {
        self.nodes.clone()
    }

    pub fn node_name(&self, node_id: &str) -> Option<String> {
        self.nodes
            .iter()
            .find(|node| node.id == node_id)
            .or_else(|| self.other_node(node_id).map(|(_, node)| node))
            .map(|node| node.name.clone())
    }
}

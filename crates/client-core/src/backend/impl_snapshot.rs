use super::*;

impl Backend {
    fn proxy_fact(&self) -> StatusFact {
        let address = self.engine.address().map(|address| address.to_string());
        if !self.state.preferences.system_proxy {
            return StatusFact::new("Not used", address, "neutral");
        }
        match (self.session.proxy_settings(), &self.state.proxy_backup) {
            (None, _) => StatusFact::new(
                "Unavailable",
                Some(address.map_or_else(
                    || {
                        "this desktop is not supported; set applications to the local proxy by hand"
                            .to_string()
                    },
                    |address| format!("set applications to {address} by hand"),
                )),
                "warning",
            ),
            (Some(settings), Some(_)) => {
                StatusFact::new("Enabled", Some(settings.to_string()), "success")
            }
            (Some(settings), None) => {
                StatusFact::new("Disabled", Some(settings.to_string()), "neutral")
            }
        }
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        let running = self.engine.is_running();
        let crashed = !running && self.engine.node_id().is_some();
        let connection = if running {
            "Connected"
        } else if crashed {
            "Core error"
        } else if self.last_error.is_some() {
            "Connection failed"
        } else {
            "Not connected"
        };
        let source = self.state.selected_source();
        RuntimeSnapshot {
            platform: PLATFORM,
            connection: connection.to_string(),
            connection_label: connection.to_string(),
            core: if running {
                StatusFact::new(
                    "Running",
                    self.engine.address().map(|address| address.to_string()),
                    "success",
                )
            } else {
                StatusFact::new("Stopped", None, if crashed { "danger" } else { "neutral" })
            },
            proxy: self.proxy_fact(),
            selected_node: self.current_node_id(),
            subscription: source.map(|source| source.location.clone()),
            subscription_last_updated: source
                .and_then(|source| source.last_success)
                .map(format_time),
            subscription_last_attempt: source
                .and_then(|source| source.last_attempt)
                .map(format_time),
            subscription_next_attempt: None,
            subscription_refresh_result: String::new(),
            subscription_added_node_count: 0,
            subscription_removed_node_count: 0,
            subscription_changed_node_count: 0,
            subscription_refresh_error_code: None,
            subscription_error: source.and_then(|source| source.last_error.clone()),
            last_error: self.last_error.clone(),
            configuration_error: self.configuration_error.clone(),
            start_after_login: self.login_entry_wanted(),
            auto_connect: self.state.preferences.auto_connect,
            auto_recover_core: self.state.preferences.auto_recover_core,
            auto_subscription_refresh: self.state.preferences.auto_update_subscriptions,
            auto_select_fastest_node: self.state.preferences.auto_select_fastest,
            script_runtime_configured: false,
            https_decryption_enabled: self.state.preferences.https_decryption,
            dark_theme: false,
            routing_mode: self.state.routing_mode.as_str(),
            dns_preset: self.state.dns_preset.as_str(),
            block_quic: self.state.block_quic,
            direct_egress: self.state.direct_egress,
            tun_mode_enabled: self.state.tun_mode,
            embedded_engine: true,
        }
    }

    /// The selected source's nodes, then every other source's, each with its subscription's name.
    pub fn nodes(&self) -> Vec<NodeSummary> {
        let selected = self.current_node_id();
        let own_source = self.state.selected_source();
        let group = own_source.map(|source| {
            subscription_meta::display_name(source.name.as_deref(), &source.location)
        });
        let own_id = own_source.map(|source| source.id.clone());
        let own_pasted = own_source.is_some_and(is_pasted);
        let summary = |id: String,
                       node: &NodeDescriptor,
                       group: &Option<String>,
                       source: &Option<String>,
                       pasted: bool,
                       editable: bool| NodeSummary {
            selected: selected.as_deref() == Some(id.as_str()),
            id,
            label: node.name.clone(),
            protocol: engine::protocol_name(&node.protocol),
            group: group.clone(),
            editable,
            source: source.clone(),
            pasted,
        };
        let own = self
            .nodes
            .iter()
            .filter(|node| engine::is_supported(node))
            .map(|node| summary(node.id.clone(), node, &group, &own_id, own_pasted, true));
        let others = self.others.iter().flat_map(|other| {
            let group = Some(other.name.clone());
            let source = Some(other.id.clone());
            let pasted = self
                .state
                .sources
                .iter()
                .find(|source| source.id == other.id)
                .is_some_and(is_pasted);
            other
                .nodes
                .iter()
                .map(|node| {
                    summary(
                        other.outbound_id(&node.id),
                        node,
                        &group,
                        &source,
                        pasted,
                        false,
                    )
                })
                .collect::<Vec<_>>()
        });
        own.chain(others).collect()
    }

    /// The routed profile's policy groups, members labelled with node names.
    pub fn groups(&self) -> Vec<GroupSummary> {
        let Some(profile) = self.routed() else {
            return Vec::new();
        };
        profile::groups(&profile)
            .into_iter()
            .map(|group| GroupSummary {
                tag: group.id,
                group_type: match group.kind.as_str() {
                    "select" => "selector".to_string(),
                    "url-test" => "urltest".to_string(),
                    other => other.to_string(),
                },
                selected: group.choice,
                outbound_labels: group
                    .members
                    .iter()
                    .map(|member| self.node_name(member).unwrap_or_else(|| member.clone()))
                    .collect(),
                outbounds: group.members,
            })
            .collect()
    }

    /// Picks `member` for the select group `group`; a running engine restarts on it.
    pub fn select_group_member(
        &mut self,
        group: &str,
        member: &str,
    ) -> Result<OperationResult, String> {
        let mut profile = self.routed().ok_or_else(|| {
            refusal::coded(
                "error.no_policy_groups",
                "the current subscription has no policy groups",
            )
        })?;
        profile::set_group_default(&mut profile, group, member)?;
        self.state
            .group_choices
            .insert(group.to_string(), member.to_string());
        self.save()?;
        let label = self.node_name(member).unwrap_or_else(|| member.to_string());
        if self.restart_if_running()? {
            Ok(OperationResult::coded(
                "group.member_reconnected",
                format!("Policy group {group} now uses {label}; reconnected"),
            )
            .with("group", group)
            .with("member", label))
        } else {
            Ok(OperationResult::coded(
                "group.member_set",
                format!("Policy group {group} now uses {label}"),
            )
            .with("group", group)
            .with("member", label))
        }
    }

    /// Where a replayed request goes in (the running engine's local proxy) and the HTTPS decryption root it has
    /// to trust while decryption is on.
    /// Where a replayed request goes: the local proxy on the desktop; on Android, whose own traffic stays out of
    /// the VPN, the engine's replay proxy (127.0.0.1, fresh port and credentials each start), started on first use.
    pub fn replay_target(&self) -> Result<desktop_mitm::replay::Target, String> {
        if !self.engine.is_running() {
            return Err(
                "connect first: replayed requests go through the running engine".to_string(),
            );
        }
        let decrypt = self.state.preferences.https_decryption;
        let root = if decrypt {
            std::fs::read_to_string(&self.mitm_root().certificate_path).ok()
        } else {
            None
        };
        if cfg!(target_os = "android") {
            let running = self.engine.replay_proxy(None)?;
            let answer =
                if running.get("running").and_then(serde_json::Value::as_bool) == Some(true) {
                    running
                } else {
                    self.engine.replay_proxy(Some(decrypt))?
                };
            return desktop_mitm::replay::Target::from_replay_proxy(&answer, root);
        }
        let proxy = self.engine.address().ok_or_else(|| {
            refusal::coded(
                "error.connect_first_replay",
                "connect first: replayed requests go through the running engine",
            )
        })?;
        Ok(desktop_mitm::replay::Target {
            proxy,
            credentials: None,
            root_pem: root,
        })
    }
}

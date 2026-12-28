//! The gate for AI tools on Windows and Linux (docs/mcp-desktop.md §3.2, §4): what `anixops-mcp` may ask the core
//! over its channel, as `client_mcp::agent` names it.
//!
//! The program at the other end is not trusted: any program of a signed-in user can connect and call itself an
//! AI tool. So every request is checked here, not there. Nothing is answered while the user has not turned
//! reading on, except the settings themselves; an engine request must fit `policy.json`
//! (`client_mcp::policy::engine_request`), which forces redaction and dry runs, and the user's content level
//! (`client_mcp::policy::allowed_at`), which also bounds what of the answer is passed on
//! (`client_mcp::policy::engine_answer`); and only the requests of `client_mcp::agent` exist, never a window's
//! commands. The settings are only changed by a window.
//!
//! An action (`agent.act`) needs the user's switch for actions as well, and the user's confirmation in a window
//! (`Platform::confirm_action`, `session.confirm_action`), unless the user allowed actions of its kind for 15
//! minutes. Without a window there is no one to ask, and the action is refused. The confirmation is asked with
//! the backend unlocked, so the window and the core go on working while the user decides.
//!
//! The requests of a paired computer (`phone`, docs/mcp-mobile.md) pass the same gate; their confirmations,
//! grants and log entries name that computer.

use std::collections::{HashMap, VecDeque};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use client_mcp::agent::{self as wire, ActArgs, Answer, Confirmation, EngineArgs, LogsArgs};
use client_mcp::link::Fingerprint;
use client_mcp::{
    policy, Action, ContentLevel, LogLevel, LogLine, Mode, ACCESS_OFF, ACT_OFF, DENIED,
    NOT_CONNECTED, NO_ANSWER,
};
use serde::Serialize;
use serde_json::Value;

use super::phone::Computer;
use super::{engine, json, lock, node_delays, Client, RoutingMode, DELAY_URL};

/// The most log lines one request returns (`get_logs` asks for at most this many).
const MAX_LOG_LINES: usize = 500;

/// The most entries the access log keeps; older ones are dropped.
pub const ACCESS_LOG_LIMIT: usize = 200;

/// What the core keeps about AI tools while it runs: grants and the access log.
#[derive(Default)]
pub struct AgentMemory {
    /// Until when each kind of action (`Action::kind`) is allowed without asking, apart for this computer's
    /// AI tools (`None`) and each paired computer.
    grants: HashMap<(Option<Fingerprint>, &'static str), Instant>,
    log: VecDeque<AccessEntry>,
    /// Bumped whenever grants are ended: a confirmation asked before that grants nothing.
    ended: u64,
}

/// How an action came to be allowed. Nothing is granted or logged as allowed until the checks after the
/// confirmation passed ([`Client::settle`]).
enum Consent {
    /// Under a 15-minute grant, without asking.
    Granted,
    /// The user allowed it now; `ended` is [`AgentMemory::ended`] from before the question.
    Asked { for_kind: bool, ended: u64 },
}

/// One request of an AI tool and what came of it, for the window's access log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccessEntry {
    /// Unix time in milliseconds.
    pub at_ms: u64,
    /// The request: `status`, `nodes`, `logs`, an engine command, or an action's kind.
    pub call: String,
    pub outcome: Outcome,
    /// The paired computer that asked; absent for a tool on this device.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
    /// That computer's id (its certificate's fingerprint), which its name alone does not tell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Answered, or the action was taken after the user allowed it.
    Allowed,
    /// The action was taken under a 15-minute grant, without asking.
    Granted,
    /// The user refused the action.
    Denied,
    /// The user did not answer in time.
    NoAnswer,
    /// The user's settings do not allow it, the gate refused it, or no window could ask the user.
    Refused,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

impl Client {
    /// Answers one request of an AI tool: `call` is one of `client_mcp::agent::CALLS`, `args` its arguments.
    pub fn agent(&self, call: &str, args: Value) -> Result<Value, String> {
        self.agent_for(None, call, args)
    }

    /// [`Client::agent`] for a tool on this device (`from` unset) or on a paired computer.
    pub(super) fn agent_for(
        &self,
        from: Option<&Computer>,
        call: &str,
        args: Value,
    ) -> Result<Value, String> {
        let access = self.backend().agent_access();
        if call == wire::ACCESS {
            return json(access);
        }
        if call == wire::REFUSED {
            return self.tool_refused(from, &access, args);
        }
        if !wire::CALLS.contains(&call) {
            return Err(format!("{call} is not a request of an AI tool"));
        }
        let name = log_name(call, &args);
        if !access.read {
            self.record(from, name, Outcome::Refused);
            return Err(ACCESS_OFF.to_string());
        }
        if call == wire::ACT {
            return self.act(from, args, name);
        }
        let answer = self.read(call, args, access.content);
        self.record(
            from,
            name,
            match &answer {
                Err(message) if refused(message) => Outcome::Refused,
                _ => Outcome::Allowed,
            },
        );
        answer
    }

    /// The tool program refused a call itself (`agent.refused`): the core checks the settings and records the
    /// request once, as `Refused`, when they do refuse it. A request the program did not need to refuse, or a
    /// name that is no tool, is not recorded, so a program cannot fill the log with what it likes.
    fn tool_refused(
        &self,
        from: Option<&Computer>,
        access: &client_mcp::Access,
        args: Value,
    ) -> Result<Value, String> {
        let wire::RefusedArgs { tool } = agent_args(args)?;
        if !client_mcp::tools::NAMES.contains(&tool.as_str()) {
            return Err(BAD_ARGUMENTS.to_string());
        }
        let acts = client_mcp::tools::ACTIONS.contains(&tool.as_str());
        if !access.read || (acts && !access.act) {
            self.record(from, tool, Outcome::Refused);
        }
        Ok(serde_json::json!({}))
    }

    /// The access log, oldest first (window command `agent_access_log`).
    pub fn agent_access_log(&self) -> Vec<AccessEntry> {
        lock(&self.agent).log.iter().cloned().collect()
    }

    pub fn clear_agent_access_log(&self) {
        lock(&self.agent).log.clear();
    }

    /// Ends every 15-minute grant: the user turned actions off.
    pub fn end_agent_grants(&self) {
        let mut memory = lock(&self.agent);
        memory.grants.clear();
        memory.ended += 1;
    }

    /// Ends the grants of one paired computer, or of all of them (`None`).
    pub(super) fn end_computer_grants(&self, computer: Option<Fingerprint>) {
        let mut memory = lock(&self.agent);
        memory
            .grants
            .retain(|(from, _), _| from.is_none() || computer.is_some() && *from != computer);
        memory.ended += 1;
    }

    fn record(&self, from: Option<&Computer>, call: String, outcome: Outcome) {
        let mut memory = lock(&self.agent);
        memory.log.push_back(AccessEntry {
            at_ms: now_ms(),
            call,
            outcome,
            computer: from.map(|computer| computer.name.clone()),
            computer_id: from.map(|computer| computer.id.to_string()),
        });
        while memory.log.len() > ACCESS_LOG_LIMIT {
            memory.log.pop_front();
        }
    }

    /// An action: the switch, the action itself, the user's confirmation, and then the same code as the
    /// window's command.
    fn act(&self, from: Option<&Computer>, args: Value, name: String) -> Result<Value, String> {
        if !self.backend().agent_access().act {
            self.record(from, name, Outcome::Refused);
            return Err(ACT_OFF.to_string());
        }
        let action = match agent_args::<ActArgs>(args) {
            Ok(ActArgs { action }) => action,
            Err(error) => {
                self.record(from, name, Outcome::Refused);
                return Err(error);
            }
        };
        // A node that does not exist is an error before the user is asked about it.
        if let Action::SelectNode { node, group } = &action {
            if node.trim().is_empty() {
                self.record(from, name, Outcome::Refused);
                return Err(BAD_ARGUMENTS.to_string());
            }
            if let Err(error) = self.backend().agent_find_node(node, group.as_deref()) {
                self.record(from, name, Outcome::Refused);
                return Err(error);
            }
        }
        // What needs the engine is refused before the user is asked about it.
        let needs_engine = matches!(
            action,
            Action::SetCapture { .. } | Action::ClearCapture | Action::CloseConnection { .. }
        );
        if needs_engine && !self.backend().engine_running() {
            return Err(NOT_CONNECTED.to_string());
        }
        let consent = self.confirm(from, &action, name.clone())?;
        // The user may have turned access off, removed the computer or disconnected while the confirmation
        // was open: the action is then not taken, nothing is granted and the log says it was refused.
        let _acting = from.map(|_| self.phone_acting());
        if let Err(error) = self.still_allowed(from) {
            self.record(from, name, Outcome::Refused);
            return Err(error);
        }
        self.settle(from, &action, name, consent);
        self.take(&action)
            .map(|()| Value::Object(serde_json::Map::new()))
            .map_err(|error| format!("AnixOps Net could not take the action: {error}"))
    }

    /// Whether an action of `from` may still be taken.
    fn still_allowed(&self, from: Option<&Computer>) -> Result<(), String> {
        let access = self.backend().agent_access();
        if !access.read {
            return Err(ACCESS_OFF.to_string());
        }
        if !access.act {
            return Err(ACT_OFF.to_string());
        }
        match from {
            Some(computer) => self.phone_check(computer.id).map(drop),
            None => Ok(()),
        }
    }

    /// Records an action that is about to be taken, and gives the grant the user asked for, unless grants
    /// were ended since the question.
    fn settle(&self, from: Option<&Computer>, action: &Action, name: String, consent: Consent) {
        let outcome = match consent {
            Consent::Granted => Outcome::Granted,
            Consent::Asked { for_kind, ended } => {
                if for_kind {
                    let grant = (from.map(|computer| computer.id), action.kind());
                    let mut memory = lock(&self.agent);
                    if memory.ended == ended {
                        memory.grants.insert(grant, Instant::now() + wire::GRANT);
                    }
                }
                Outcome::Allowed
            }
        };
        self.record(from, name, outcome);
    }

    /// The user's confirmation of an action, unless a 15-minute grant of its kind holds for who asks. A
    /// refusal is recorded here, what is allowed by [`Client::settle`].
    fn confirm(
        &self,
        from: Option<&Computer>,
        action: &Action,
        name: String,
    ) -> Result<Consent, String> {
        let grant = (from.map(|computer| computer.id), action.kind());
        let ended = {
            let memory = lock(&self.agent);
            if memory
                .grants
                .get(&grant)
                .is_some_and(|until| Instant::now() < *until)
            {
                return Ok(Consent::Granted);
            }
            memory.ended
        };
        match self.ask_to_confirm(from, action) {
            Err(error) => {
                self.record(from, name, Outcome::Refused);
                Err(format!(
                    "AnixOps Net could not ask the user to confirm this action: {error}. It was not taken."
                ))
            }
            Ok(confirmation) => match confirmation.answer {
                Answer::Denied => {
                    self.record(from, name, Outcome::Denied);
                    Err(DENIED.to_string())
                }
                Answer::NoAnswer => {
                    self.record(from, name, Outcome::NoAnswer);
                    Err(NO_ANSWER.to_string())
                }
                Answer::Allowed => Ok(Consent::Asked {
                    for_kind: confirmation.for_kind,
                    ended,
                }),
            },
        }
    }

    fn ask_to_confirm(
        &self,
        from: Option<&Computer>,
        action: &Action,
    ) -> Result<Confirmation, String> {
        match from {
            None => self.platform.confirm_action(action),
            Some(computer) => self.platform.confirm_computer_action(
                &computer.id.to_string(),
                &computer.name,
                action,
            ),
        }
    }

    /// The action, as the window's command of the same name does it.
    fn take(&self, action: &Action) -> Result<(), String> {
        match action {
            Action::Connect => self.connect_through_tunnel().map(drop),
            Action::Disconnect => {
                let result = self.backend().disconnect();
                self.close_tunnel();
                result.map(drop)
            }
            Action::SetMode { mode } => {
                let mode = match mode {
                    Mode::Rule => RoutingMode::Rule,
                    Mode::Global => RoutingMode::Global,
                    Mode::Direct => RoutingMode::Direct,
                };
                self.backend().set_routing_mode(mode).map(drop)
            }
            Action::SelectNode { node, group } => {
                let mut backend = self.backend();
                let id = backend.agent_find_node(node, group.as_deref())?;
                backend.switch_node(&id).map(drop)
            }
            Action::TestNodeDelays => {
                // The tests run with the backend unlocked, as the window's test does.
                let nodes = {
                    let backend = self.backend();
                    let ids: Vec<String> =
                        backend.nodes().into_iter().map(|node| node.id).collect();
                    backend.delay_nodes(&ids)
                };
                let results = node_delays(engine::node_delays(&nodes, DELAY_URL));
                self.remember_delays(&results);
                Ok(())
            }
            Action::SetCapture { enabled } => self
                .runtime_control(&serde_json::json!({ "cmd": "set_capture", "enabled": enabled }))
                .map(drop),
            Action::ClearCapture => self
                .runtime_control(&serde_json::json!({ "cmd": "clear_capture" }))
                .map(drop),
            Action::CloseConnection { id } => self
                .backend()
                .runtime_control(&serde_json::json!({ "cmd": "close_connection", "id": id }))
                .map(drop),
        }
    }

    /// A request that only reads.
    fn read(&self, call: &str, args: Value, content: ContentLevel) -> Result<Value, String> {
        match call {
            wire::STATUS => json(self.backend().agent_status()),
            wire::NODES => {
                let delays = lock(&self.delays).clone();
                json(self.backend().agent_nodes(&delays))
            }
            wire::LOGS => {
                let LogsArgs { limit } = agent_args(args)?;
                let entries = self.backend().logs(false)?;
                let skip = entries.len().saturating_sub(limit.min(MAX_LOG_LINES));
                let lines: Vec<LogLine> = entries
                    .into_iter()
                    .skip(skip)
                    .map(|entry| LogLine {
                        at_ms: entry.time_ms,
                        level: match entry.level {
                            app_log::Level::Error => LogLevel::Error,
                            app_log::Level::Warn => LogLevel::Warn,
                            app_log::Level::Info => LogLevel::Info,
                        },
                        message: entry.message,
                    })
                    .collect();
                json(lines)
            }
            wire::ENGINE => {
                let EngineArgs { request } = agent_args(args)?;
                let request =
                    policy::engine_request(&request).map_err(|refusal| refusal.message())?;
                policy::allowed_at(&request, content).map_err(|refusal| refusal.message())?;
                let backend = self.backend();
                if !backend.engine_running() {
                    return Err(NOT_CONNECTED.to_string());
                }
                let mut answer = backend.agent_engine_request(&request)?;
                let command = request["cmd"].as_str().unwrap_or_default();
                if command == "connections" {
                    without_connection_details(&mut answer);
                }
                policy::engine_answer(command, &mut answer, content);
                Ok(answer)
            }
            _ => Err(format!("{call} is not a request of an AI tool")),
        }
    }
}

/// What `set_connection_details` adds to a connection row, for the windows' own pages: the program's path and id,
/// the source and remote addresses and the route decision. No AI tool is given any of it.
const CONNECTION_DETAILS: [&str; 6] = [
    "process_path",
    "pid",
    "source",
    "remote_ip",
    "remote_geo",
    "route_trace",
];

/// Takes [`CONNECTION_DETAILS`] out of every row of a `connections` answer.
fn without_connection_details(answer: &mut Value) {
    for list in ["active", "closed"] {
        let rows = answer.get_mut(list).and_then(Value::as_array_mut);
        for row in rows.into_iter().flatten() {
            if let Some(row) = row.as_object_mut() {
                for field in CONNECTION_DETAILS {
                    row.remove(field);
                }
            }
        }
    }
}

/// Whether a read was refused by the gate (a request the policy does not allow, or malformed), not by the engine.
fn refused(message: &str) -> bool {
    message.ends_with("is not available to AI tools.")
        || message == policy::Refusal::Malformed.message()
        || message == BAD_ARGUMENTS
}

const BAD_ARGUMENTS: &str = "The request's arguments are not valid.";

/// The request as the access log shows it.
fn log_name(call: &str, args: &Value) -> String {
    let named = |value: Option<&Value>, fallback: &str| {
        value
            .and_then(Value::as_str)
            .map_or(fallback.to_string(), |name| name.chars().take(40).collect())
    };
    match call {
        wire::ENGINE => named(args.pointer("/request/cmd"), "engine"),
        wire::ACT => named(args.pointer("/action/action"), "act"),
        _ => call.trim_start_matches("agent.").to_string(),
    }
}

fn agent_args<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|_| BAD_ARGUMENTS.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ai_tool_gets_no_connection_details() {
        let row = serde_json::json!({
            "id": 1, "host": "example.com", "process": "browser",
            "process_path": "/usr/bin/browser", "pid": 7, "source": "192.168.1.9:1",
            "remote_ip": "203.0.113.7", "remote_geo": { "country": "CN" },
            "route_trace": { "checked": [] },
        });
        let mut answer = serde_json::json!({ "active": [row.clone()], "closed": [row] });
        without_connection_details(&mut answer);
        let kept = serde_json::json!({ "id": 1, "host": "example.com", "process": "browser" });
        assert_eq!(
            answer,
            serde_json::json!({ "active": [kept.clone()], "closed": [kept] })
        );
    }
}

//! The command line of `anixops`: the same commands, options and aliases as the macOS tool (docs/macos-cli.md).

use std::time::Duration;

use serde_json::{json, Value};

use crate::wire;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Rule,
    Global,
    Direct,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Global => "global",
            Self::Direct => "direct",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.to_lowercase().as_str() {
            "rule" => Some(Self::Rule),
            "global" => Some(Self::Global),
            "direct" => Some(Self::Direct),
            _ => None,
        }
    }
}

/// A request to the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Status,
    Connect,
    Disconnect,
    /// No mode only reads it.
    Mode(Option<Mode>),
    Nodes {
        group: Option<String>,
    },
    Select {
        node: String,
        group: Option<String>,
    },
    Test {
        group: Option<String>,
    },
    Import {
        text: String,
    },
}

impl Request {
    /// The name on the channel (`wire::CALLS`).
    pub fn call(&self) -> &'static str {
        match self {
            Self::Status => wire::STATUS,
            Self::Connect => wire::CONNECT,
            Self::Disconnect => wire::DISCONNECT,
            Self::Mode(_) => wire::MODE,
            Self::Nodes { .. } => wire::NODES,
            Self::Select { .. } => wire::SELECT,
            Self::Test { .. } => wire::TEST,
            Self::Import { .. } => wire::IMPORT,
        }
    }

    pub fn args(&self) -> Value {
        match self {
            Self::Status | Self::Connect | Self::Disconnect => json!({}),
            Self::Mode(mode) => json!(wire::ModeArgs {
                mode: mode.map(|mode| mode.as_str().to_string())
            }),
            Self::Nodes { group } | Self::Test { group } => json!(wire::GroupArgs {
                group: group.clone()
            }),
            Self::Select { node, group } => json!(wire::SelectArgs {
                node: node.clone(),
                group: group.clone()
            }),
            Self::Import { text } => json!(wire::ImportArgs { text: text.clone() }),
        }
    }

    /// How long to wait for the core: a delay test of every node or a subscription download takes a while.
    pub fn default_timeout(&self) -> Duration {
        Duration::from_secs(match self {
            Self::Test { .. } => 180,
            Self::Connect | Self::Disconnect | Self::Select { .. } | Self::Mode(_) => 45,
            Self::Import { .. } => 90,
            Self::Status | Self::Nodes { .. } => 10,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSource {
    /// A link given on the command line.
    Text(String),
    File(String),
    StandardInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
    Request(Request),
    /// `import`: the tool reads the source, then sends the import request with its text.
    Import(ImportSource),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    pub action: Action,
    pub json: bool,
    pub quiet: bool,
    /// Overrides the per-command default.
    pub timeout: Option<Duration>,
    /// The core's socket or pipe instead of the installed one, for tests.
    pub socket: Option<String>,
}

impl Invocation {
    fn new(action: Action) -> Self {
        Self {
            action,
            json: false,
            quiet: false,
            timeout: None,
            socket: None,
        }
    }

    /// How long to wait for the core.
    pub fn effective_timeout(&self) -> Duration {
        if let Some(timeout) = self.timeout {
            return timeout;
        }
        match &self.action {
            Action::Request(request) => request.default_timeout(),
            Action::Import(_) => Duration::from_secs(90),
            Action::Help | Action::Version => Duration::ZERO,
        }
    }
}

/// What is wrong with the command line; the tool words it in the user's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    NeedsValue(String),
    TimeoutRange,
    UnknownOption(String),
    MissingCommand,
    UnknownCommand(String),
    /// The command and the argument it does not take.
    NoArguments(String, String),
    NoGroup(String),
    VersionArguments,
    ModeUsage,
    ModeValue,
    SelectUsage,
    ImportUsage,
}

/// Parses the arguments after the program's name.
pub fn parse(arguments: &[String]) -> Result<Invocation, UsageError> {
    let mut json = false;
    let mut quiet = false;
    let mut timeout = None;
    let mut socket = None;
    let mut group = None;
    let mut positional: Vec<&str> = Vec::new();
    let mut literal = false;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if literal || argument == "-" || !argument.starts_with('-') {
            positional.push(argument);
            continue;
        }
        let mut value = |flag: &str| -> Result<String, UsageError> {
            let next = arguments
                .get(index)
                .ok_or_else(|| UsageError::NeedsValue(flag.to_string()))?;
            index += 1;
            Ok(next.clone())
        };
        match argument {
            "--" => literal = true,
            "--json" => json = true,
            "-q" | "--quiet" => quiet = true,
            "-h" | "--help" => return Ok(Invocation::new(Action::Help)),
            "-V" | "--version" => return Ok(Invocation::new(Action::Version)),
            "--group" | "-g" => group = Some(value(argument)?),
            "--timeout" => {
                let seconds: f64 = value(argument)?
                    .parse()
                    .map_err(|_| UsageError::TimeoutRange)?;
                if !(seconds > 0.0 && seconds <= 3600.0) {
                    return Err(UsageError::TimeoutRange);
                }
                timeout = Some(Duration::from_secs_f64(seconds));
            }
            "--socket" => socket = Some(value(argument)?),
            other => return Err(UsageError::UnknownOption(other.to_string())),
        }
    }

    let Some(&name) = positional.first() else {
        return Err(UsageError::MissingCommand);
    };
    let rest = &positional[1..];
    let no_arguments = |request: Request, takes_group: bool| -> Result<Request, UsageError> {
        if let Some(extra) = rest.first() {
            return Err(UsageError::NoArguments(
                name.to_string(),
                (*extra).to_string(),
            ));
        }
        if group.is_some() && !takes_group {
            return Err(UsageError::NoGroup(name.to_string()));
        }
        Ok(request)
    };
    let action = match name {
        "help" => Action::Help,
        "version" => {
            if !rest.is_empty() {
                return Err(UsageError::VersionArguments);
            }
            Action::Version
        }
        "status" => Action::Request(no_arguments(Request::Status, false)?),
        "connect" | "up" => Action::Request(no_arguments(Request::Connect, false)?),
        "disconnect" | "down" => Action::Request(no_arguments(Request::Disconnect, false)?),
        "nodes" | "ls" => Action::Request(no_arguments(
            Request::Nodes {
                group: group.clone(),
            },
            true,
        )?),
        "test" => Action::Request(no_arguments(
            Request::Test {
                group: group.clone(),
            },
            true,
        )?),
        "mode" => {
            if rest.len() > 1 || group.is_some() {
                return Err(UsageError::ModeUsage);
            }
            match rest.first() {
                None => Action::Request(Request::Mode(None)),
                Some(text) => Action::Request(Request::Mode(Some(
                    Mode::parse(text).ok_or(UsageError::ModeValue)?,
                ))),
            }
        }
        "select" | "use" => {
            if rest.len() != 1 || rest[0].is_empty() {
                return Err(UsageError::SelectUsage);
            }
            Action::Request(Request::Select {
                node: rest[0].to_string(),
                group: group.clone(),
            })
        }
        "import" => {
            if rest.len() != 1 || group.is_some() {
                return Err(UsageError::ImportUsage);
            }
            let source = rest[0];
            if source == "-" {
                Action::Import(ImportSource::StandardInput)
            } else if source.contains("://") {
                Action::Import(ImportSource::Text(source.to_string()))
            } else {
                Action::Import(ImportSource::File(source.to_string()))
            }
        }
        other => return Err(UsageError::UnknownCommand(other.to_string())),
    };
    Ok(Invocation {
        action,
        json,
        quiet,
        timeout,
        socket,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Result<Invocation, UsageError> {
        parse(&arguments.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    fn request(arguments: &[&str]) -> Request {
        match parsed(arguments).unwrap().action {
            Action::Request(request) => request,
            other => panic!("not a request: {other:?}"),
        }
    }

    #[test]
    fn commands_and_aliases() {
        assert_eq!(request(&["status"]), Request::Status);
        assert_eq!(request(&["connect"]), Request::Connect);
        assert_eq!(request(&["up"]), Request::Connect);
        assert_eq!(request(&["disconnect"]), Request::Disconnect);
        assert_eq!(request(&["down"]), Request::Disconnect);
        assert_eq!(request(&["nodes"]), Request::Nodes { group: None });
        assert_eq!(request(&["ls"]), Request::Nodes { group: None });
        assert_eq!(request(&["test"]), Request::Test { group: None });
        assert_eq!(request(&["mode"]), Request::Mode(None));
        assert_eq!(
            request(&["mode", "GLOBAL"]),
            Request::Mode(Some(Mode::Global))
        );
        assert_eq!(parsed(&["version"]).unwrap().action, Action::Version);
        assert_eq!(parsed(&["--version"]).unwrap().action, Action::Version);
        assert_eq!(parsed(&["help"]).unwrap().action, Action::Help);
        assert_eq!(parsed(&["status", "-h"]).unwrap().action, Action::Help);
    }

    #[test]
    fn select_takes_one_node_and_an_optional_group() {
        assert_eq!(
            request(&["select", "HK 01", "--group", "Provider"]),
            Request::Select {
                node: "HK 01".into(),
                group: Some("Provider".into())
            }
        );
        assert_eq!(
            request(&["use", "-g", "P", "x"]),
            Request::Select {
                node: "x".into(),
                group: Some("P".into())
            }
        );
        // A node name that starts with a dash goes after `--`.
        assert_eq!(
            request(&["select", "--", "-fast"]),
            Request::Select {
                node: "-fast".into(),
                group: None
            }
        );
        assert_eq!(parsed(&["select"]), Err(UsageError::SelectUsage));
        assert_eq!(parsed(&["select", "a", "b"]), Err(UsageError::SelectUsage));
        assert_eq!(parsed(&["select", ""]), Err(UsageError::SelectUsage));
    }

    #[test]
    fn options() {
        let invocation = parsed(&[
            "status",
            "--json",
            "-q",
            "--timeout",
            "2.5",
            "--socket",
            "/x",
        ])
        .unwrap();
        assert!(invocation.json && invocation.quiet);
        assert_eq!(invocation.timeout, Some(Duration::from_millis(2500)));
        assert_eq!(invocation.socket.as_deref(), Some("/x"));
        assert_eq!(invocation.effective_timeout(), Duration::from_millis(2500));
        // Options may come before the command.
        assert_eq!(
            parsed(&["--json", "nodes", "--group", "G"]).unwrap().action,
            Action::Request(Request::Nodes {
                group: Some("G".into())
            })
        );
    }

    #[test]
    fn default_timeouts_follow_the_command() {
        let secs = |arguments: &[&str]| parsed(arguments).unwrap().effective_timeout().as_secs();
        assert_eq!(secs(&["status"]), 10);
        assert_eq!(secs(&["nodes"]), 10);
        assert_eq!(secs(&["connect"]), 45);
        assert_eq!(secs(&["select", "a"]), 45);
        assert_eq!(secs(&["mode", "rule"]), 45);
        assert_eq!(secs(&["import", "https://x"]), 90);
        assert_eq!(secs(&["test"]), 180);
    }

    #[test]
    fn import_sources() {
        assert_eq!(
            parsed(&["import", "-"]).unwrap().action,
            Action::Import(ImportSource::StandardInput)
        );
        assert_eq!(
            parsed(&["import", "https://example.com/sub"])
                .unwrap()
                .action,
            Action::Import(ImportSource::Text("https://example.com/sub".into()))
        );
        assert_eq!(
            parsed(&["import", "nodes.txt"]).unwrap().action,
            Action::Import(ImportSource::File("nodes.txt".into()))
        );
        assert_eq!(parsed(&["import"]), Err(UsageError::ImportUsage));
        assert_eq!(
            parsed(&["import", "a", "--group", "g"]),
            Err(UsageError::ImportUsage)
        );
    }

    #[test]
    fn mistakes() {
        assert_eq!(parsed(&[]), Err(UsageError::MissingCommand));
        assert_eq!(
            parsed(&["frobnicate"]),
            Err(UsageError::UnknownCommand("frobnicate".into()))
        );
        assert_eq!(
            parsed(&["status", "--nope"]),
            Err(UsageError::UnknownOption("--nope".into()))
        );
        assert_eq!(
            parsed(&["status", "x"]),
            Err(UsageError::NoArguments("status".into(), "x".into()))
        );
        assert_eq!(
            parsed(&["status", "--group", "g"]),
            Err(UsageError::NoGroup("status".into()))
        );
        assert_eq!(
            parsed(&["status", "--timeout"]),
            Err(UsageError::NeedsValue("--timeout".into()))
        );
        for bad in ["0", "-1", "3601", "abc", "nan"] {
            assert_eq!(
                parsed(&["status", "--timeout", bad]),
                Err(UsageError::TimeoutRange),
                "{bad}"
            );
        }
        assert_eq!(parsed(&["mode", "fast"]), Err(UsageError::ModeValue));
        assert_eq!(parsed(&["mode", "a", "b"]), Err(UsageError::ModeUsage));
        assert_eq!(parsed(&["version", "x"]), Err(UsageError::VersionArguments));
    }

    #[test]
    fn a_request_names_a_call_of_the_allowlist() {
        let requests = [
            Request::Status,
            Request::Connect,
            Request::Disconnect,
            Request::Mode(None),
            Request::Nodes { group: None },
            Request::Select {
                node: "a".into(),
                group: None,
            },
            Request::Test { group: None },
            Request::Import { text: "x".into() },
        ];
        let calls: Vec<&str> = requests.iter().map(Request::call).collect();
        assert_eq!(calls, wire::CALLS);
        assert_eq!(
            Request::Mode(Some(Mode::Direct)).args(),
            json!({ "mode": "direct" })
        );
        assert_eq!(Request::Status.args(), json!({}));
    }
}

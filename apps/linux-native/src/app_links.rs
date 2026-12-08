//! `anixops://` links, without GTK: what the system hands the window and what the window then asks of the core.
//!
//! The actions are the ones every client has (`crates/client-view/src/app_link.rs`, docs/debug-mode.md): `connect`,
//! `disconnect`, `toggle`, `mode?set=rule|global|direct`, `select?node=<name>[&group=<subscription>]`,
//! `select?policy=<group>&node=<member>` and `import?url=<link>`. The core reads the link (`view.parse_app_link`),
//! finds the node or the policy member (`view.find_link_node`, `view.find_link_member`) and does the rest through
//! the commands the pages use, so a link does exactly what the button of the same name does. An import is never saved
//! by the link: the window asks the user first ([`Outcome::Import`]).
//!
//! The program the system starts for a link gives it to the core (`receive_app_links`); the window that is open
//! takes it from there (`take_app_links`) every second.

use serde_json::{json, Value};

/// What a link came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Carried out.
    Done,
    /// The subscription or node link to import, once the user agrees.
    Import(String),
    /// Not carried out, and why.
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The link is not one of the actions (or lacks what the action needs).
    Invalid(String),
    /// The node or the policy member the link names is not there.
    Missing(String),
    /// The core refused.
    Core(String),
}

/// The core's command that takes the links the interface has not read.
pub const TAKE: &str = "take_app_links";
/// The core's command that keeps links for the window.
pub const RECEIVE: &str = "receive_app_links";

/// The links among the arguments of the program (what the system hands it: `anixops-net anixops://connect`).
pub fn links_of<I, S>(arguments: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    arguments
        .into_iter()
        .map(|argument| argument.as_ref().to_owned())
        .filter(|argument| argument.to_ascii_lowercase().starts_with("anixops:"))
        .collect()
}

/// The links in the core's answer to [`TAKE`].
pub fn read(answer: &Value) -> Vec<String> {
    answer
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|link| link.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Does what `url` asks, by `ask` (the core's commands, one at a time).
pub fn execute(ask: &mut dyn FnMut(&str, Value) -> Result<Value, String>, url: &str) -> Outcome {
    let parsed = match ask("view.parse_app_link", json!({ "link": url })) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::Failed(Failure::Core(problem)),
    };
    if let Some(reason) = parsed.get("error").and_then(Value::as_str) {
        let detail = parsed.get("detail").and_then(Value::as_str);
        return Outcome::Failed(Failure::Invalid(match detail {
            Some(detail) => format!("{reason}: {detail}"),
            None => reason.to_owned(),
        }));
    }
    let field = |name: &str| {
        parsed
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let done = |answer: Result<Value, String>| match answer {
        Ok(_) => Outcome::Done,
        Err(problem) => Outcome::Failed(Failure::Core(problem)),
    };
    match parsed.get("action").and_then(Value::as_str) {
        Some("connect") => done(ask("connect", json!({}))),
        Some("disconnect") => done(ask("disconnect", json!({}))),
        Some("toggle") => match ask("runtime_snapshot", json!({})) {
            Ok(snapshot) => {
                let connected =
                    snapshot.get("connection").and_then(Value::as_str) == Some("Connected");
                done(ask(
                    if connected { "disconnect" } else { "connect" },
                    json!({}),
                ))
            }
            Err(problem) => Outcome::Failed(Failure::Core(problem)),
        },
        Some("mode") => done(ask("set_routing_mode", json!({ "mode": field("mode") }))),
        Some("select") => {
            let nodes = match ask("list_nodes", json!({})) {
                Ok(nodes) => nodes,
                Err(problem) => return Outcome::Failed(Failure::Core(problem)),
            };
            let mut question = json!({ "nodes": nodes, "name": field("node") });
            if let Some(group) = parsed.get("group") {
                question["group"] = group.clone();
            }
            let found = match ask("view.find_link_node", question) {
                Ok(found) => found,
                Err(problem) => return Outcome::Failed(Failure::Core(problem)),
            };
            match found.get("id").and_then(Value::as_str) {
                Some(id) => done(ask("switch_node", json!({ "nodeId": id }))),
                None => Outcome::Failed(Failure::Missing(field("node"))),
            }
        }
        Some("select_member") => {
            let groups = match ask("list_native_groups", json!({})) {
                Ok(groups) => groups,
                Err(problem) => return Outcome::Failed(Failure::Core(problem)),
            };
            let found = match ask(
                "view.find_link_member",
                json!({ "groups": groups, "policy": field("policy"), "member": field("member") }),
            ) {
                Ok(found) => found,
                Err(problem) => return Outcome::Failed(Failure::Core(problem)),
            };
            match (
                found.get("tag").and_then(Value::as_str),
                found.get("outbound").and_then(Value::as_str),
            ) {
                (Some(tag), Some(outbound)) => done(ask(
                    "select_native_group_outbound",
                    json!({ "groupTag": tag, "outboundTag": outbound }),
                )),
                _ => Outcome::Failed(Failure::Missing(field("member"))),
            }
        }
        Some("import") => Outcome::Import(field("url")),
        _ => Outcome::Failed(Failure::Invalid("unknown_action".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A core that answers from a list and remembers what it was asked.
    fn core(
        nodes: Value,
        connection: &'static str,
    ) -> impl Fn(&str, Value) -> Result<Value, String> {
        move |command: &str, args: Value| -> Result<Value, String> {
            Ok(match command {
                "view.parse_app_link" => {
                    let link = args["link"].as_str().unwrap().to_owned();
                    match link.as_str() {
                        "anixops://connect" => json!({ "action": "connect" }),
                        "anixops://toggle" => json!({ "action": "toggle" }),
                        "anixops://mode?set=global" => {
                            json!({ "action": "mode", "mode": "global" })
                        }
                        "anixops://select?node=Tokyo" => {
                            json!({ "action": "select", "node": "Tokyo" })
                        }
                        "anixops://select?node=Kyoto" => {
                            json!({ "action": "select", "node": "Kyoto" })
                        }
                        "anixops://select?policy=Auto&node=Osaka" => {
                            json!({ "action": "select_member", "policy": "Auto", "member": "Osaka" })
                        }
                        "anixops://import?url=https%3A%2F%2Fa.example%2Fsub" => {
                            json!({ "action": "import", "url": "https://a.example/sub" })
                        }
                        "anixops://mode?set=fast" => {
                            json!({ "error": "unknown_mode", "detail": "fast" })
                        }
                        other => json!({ "error": "not_app_link", "detail": other }),
                    }
                }
                "runtime_snapshot" => json!({ "connection": connection }),
                "list_nodes" => nodes.clone(),
                "view.find_link_node" => args["nodes"]
                    .as_array()
                    .and_then(|list| list.iter().find(|node| node["label"] == args["name"]))
                    .cloned()
                    .unwrap_or(Value::Null),
                "list_native_groups" => json!([{ "tag": "Auto", "outbounds": ["Osaka"] }]),
                "view.find_link_member" => json!({ "tag": "Auto", "outbound": "Osaka" }),
                _ => json!({}),
            })
        }
    }

    fn run(url: &str, nodes: Value, connection: &'static str) -> (Outcome, Vec<(String, Value)>) {
        let answer = core(nodes, connection);
        let mut asked = Vec::new();
        let outcome = execute(
            &mut |command, args| {
                asked.push((command.to_owned(), args.clone()));
                answer(command, args)
            },
            url,
        );
        (outcome, asked)
    }

    fn commands(asked: &[(String, Value)]) -> Vec<&str> {
        asked
            .iter()
            .map(|(command, _)| command.as_str())
            .filter(|command| !command.starts_with("view."))
            .collect()
    }

    #[test]
    fn links_are_picked_out_of_the_arguments() {
        assert_eq!(
            links_of([
                "--page",
                "rules",
                "anixops://connect",
                "ANIXOPS://toggle",
                "https://x"
            ]),
            ["anixops://connect", "ANIXOPS://toggle"]
        );
        assert_eq!(read(&json!(["anixops://connect"])), ["anixops://connect"]);
        assert!(read(&json!(null)).is_empty());
    }

    #[test]
    fn connect_and_toggle_do_what_the_button_does() {
        let (outcome, asked) = run("anixops://connect", json!([]), "Not connected");
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(commands(&asked), ["connect"]);
        let (_, asked) = run("anixops://toggle", json!([]), "Not connected");
        assert_eq!(commands(&asked), ["runtime_snapshot", "connect"]);
        let (_, asked) = run("anixops://toggle", json!([]), "Connected");
        assert_eq!(commands(&asked), ["runtime_snapshot", "disconnect"]);
    }

    #[test]
    fn the_routing_mode_and_the_nodes_are_set_by_the_commands_of_the_pages() {
        let (outcome, asked) = run("anixops://mode?set=global", json!([]), "Connected");
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(
            asked[1],
            ("set_routing_mode".to_owned(), json!({ "mode": "global" }))
        );

        let nodes = json!([{ "id": "n1", "label": "Tokyo" }, { "id": "n2", "label": "Osaka" }]);
        let (outcome, asked) = run("anixops://select?node=Tokyo", nodes.clone(), "Connected");
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(
            asked.last().unwrap(),
            &("switch_node".to_owned(), json!({ "nodeId": "n1" }))
        );
        let (outcome, _) = run("anixops://select?node=Kyoto", nodes, "Connected");
        assert_eq!(
            outcome,
            Outcome::Failed(Failure::Missing("Kyoto".to_owned()))
        );

        let (outcome, asked) = run(
            "anixops://select?policy=Auto&node=Osaka",
            json!([]),
            "Connected",
        );
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(
            asked.last().unwrap(),
            &(
                "select_native_group_outbound".to_owned(),
                json!({ "groupTag": "Auto", "outboundTag": "Osaka" })
            )
        );
    }

    #[test]
    fn an_import_waits_for_the_user_and_a_bad_link_says_why() {
        let (outcome, asked) = run(
            "anixops://import?url=https%3A%2F%2Fa.example%2Fsub",
            json!([]),
            "Connected",
        );
        assert_eq!(outcome, Outcome::Import("https://a.example/sub".to_owned()));
        assert!(
            commands(&asked).is_empty(),
            "nothing is sent to the core before the user agrees"
        );
        let (outcome, _) = run("anixops://mode?set=fast", json!([]), "Connected");
        assert_eq!(
            outcome,
            Outcome::Failed(Failure::Invalid("unknown_mode: fast".to_owned()))
        );
    }
}

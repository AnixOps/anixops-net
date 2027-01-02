//! What every window decides the same way, written once.
//!
//! The windows are written in different languages (C#, Rust, Kotlin, and TypeScript while the web interface
//! lasts). Logic with behaviour of its own (how an `anixops://` link is read, how quick filters join a typed
//! filter, how the request and node lists are ordered, what the overview page makes of the core's state and of the engine's connections)
//! would otherwise be written and tested once per language and drift apart. It lives here instead, and a
//! window reaches it as commands whose names start with `view.`, through the same door as the core's
//! commands ([`invoke`]).
//!
//! The commands take and give JSON. Rows (requests, nodes) are passed through as they came, so fields this
//! crate does not know stay on them. Nothing here is written for one language's eyes: what a window shows
//! (a refusal's sentence, a number's format, the sort order of names in the user's language) is the
//! window's own, made from the ids and values given here.
//!
//! `fixtures/cases.json` lists every command with arguments and the expected answer. The tests here run
//! it, and a window in another language can run the same file against its end of the channel.

pub mod app_link;
pub mod capture;
pub mod checkup;
pub mod connections;
pub mod decrypt;
pub mod groups;
pub mod interface_addresses;
pub mod logs;
pub mod mesh;
pub mod mesh_adapter;
pub mod mesh_address;
pub mod mesh_connection;
pub mod mesh_direct;
pub mod mesh_form;
pub mod mesh_relay;
pub mod nodes;
pub mod overview;
pub mod path_latency;
pub mod proxies;
pub mod subscriptions;
pub mod sync;
pub mod traffic;

use serde_json::{json, Value};

/// The prefix of this crate's commands.
pub const PREFIX: &str = "view.";

fn text<'a>(args: &'a Value, name: &str) -> &'a str {
    args.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn rows<'a>(args: &'a Value, name: &str) -> &'a [Value] {
    args.get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Answers a `view.` command; `None` when `command` is not one of this crate's.
pub fn invoke(command: &str, args: &Value) -> Option<Result<Value, String>> {
    let name = command.strip_prefix(PREFIX)?;
    let answer = match name {
        "parse_app_link" => app_link::parse(text(args, "link")),
        "find_link_node" => app_link::find_node(
            rows(args, "nodes"),
            text(args, "name"),
            args.get("group").and_then(Value::as_str),
        )
        .cloned()
        .unwrap_or(Value::Null),
        "find_link_member" => app_link::find_member(
            rows(args, "groups"),
            text(args, "policy"),
            text(args, "member"),
        ),
        "combine_filter" => {
            let quick: Vec<&str> = rows(args, "quick")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            json!(capture::combine_filter(&quick, text(args, "typed")))
        }
        "next_since" => json!(capture::next_since(
            rows(args, "rows"),
            args.get("lastSeq").and_then(Value::as_u64).unwrap_or(0),
        )),
        "next_rev" => json!(capture::next_rev(
            args.get("current").and_then(Value::as_u64),
            args.get("answer").unwrap_or(&Value::Null),
            args.get("page").and_then(Value::as_u64).unwrap_or(0) as usize,
        )),
        "merge_requests" => Value::Array(capture::merge(
            rows(args, "rows"),
            args.get("answer").unwrap_or(&Value::Null),
        )),
        "sort_requests" => {
            let Some(by) = capture::Column::from_id(text(args, "by")) else {
                return Some(Err(format!(
                    "the request list has no column {}",
                    text(args, "by")
                )));
            };
            let descending = args
                .get("descending")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Value::Array(capture::sort(rows(args, "rows"), by, descending))
        }
        "request_rows" => {
            let Some(by) = capture::Column::from_id(text(args, "by")) else {
                return Some(Err(format!(
                    "the request list has no column {}",
                    text(args, "by")
                )));
            };
            let descending = args
                .get("descending")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Value::Array(capture::rows(rows(args, "rows"), by, descending))
        }
        "describe_request" => {
            let request = args.get("request").unwrap_or(&Value::Null);
            json!({
                "path": capture::path(request),
                "tone": capture::status_tone(request),
            })
        }
        "filter_nodes" => Value::Array(nodes::filter(
            rows(args, "nodes"),
            text(args, "query"),
            text(args, "protocol"),
        )),
        "group_nodes" => nodes::group(rows(args, "nodes")),
        "sort_nodes" => {
            let Some(order) = nodes::Order::from_id(text(args, "sort")) else {
                return Some(Err(format!(
                    "the node list has no order {}",
                    text(args, "sort")
                )));
            };
            Value::Array(nodes::sort(
                rows(args, "nodes"),
                order,
                args.get("delays").unwrap_or(&Value::Null),
            ))
        }
        "delay_tone" => json!(nodes::delay_tone(args.get("delay").unwrap_or(&Value::Null))),
        "proxies" => proxies::proxies(
            rows(args, "nodes"),
            args.get("delays").unwrap_or(&Value::Null),
            text(args, "query"),
        ),
        "subscriptions" => subscriptions::subscriptions(
            rows(args, "subscriptions"),
            args.get("now").and_then(Value::as_u64).unwrap_or(0),
        ),
        "groups" => groups::groups(rows(args, "groups")),
        "connections" => connections::connections(
            args.get("list").unwrap_or(&Value::Null),
            rows(args, "nodes"),
            text(args, "query"),
        ),
        "path_latency" => path_latency::path_latency(
            args.get("answer").unwrap_or(&Value::Null),
            args.get("nodeDelay").and_then(Value::as_u64),
            args.get("direct").and_then(Value::as_bool).unwrap_or(false),
        ),
        "overview" => overview::overview(
            args.get("snapshot").unwrap_or(&Value::Null),
            rows(args, "nodes"),
            args.get("traffic").unwrap_or(&Value::Null),
        ),
        "logs" => logs::logs(
            rows(args, "entries"),
            text(args, "level"),
            text(args, "module"),
            text(args, "query"),
        ),
        "traffic_stats" => traffic::traffic_stats(
            rows(args, "hours"),
            text(args, "period"),
            args.get("now").and_then(Value::as_i64).unwrap_or(0),
            args.get("offset").and_then(Value::as_i64).unwrap_or(0),
        ),
        "decrypt_hosts" => decrypt::decrypt_hosts(
            text(args, "host"),
            rows(args, "hosts"),
            rows(args, "excluded"),
        ),
        "decrypt_setup" => decrypt::decrypt_setup(args),
        // 样例在 `sync.rs` 的测试里，不在 `cases.json`。
        "sync_page" => sync::sync_page(
            args.get("status").unwrap_or(&Value::Null),
            args.get("failure").and_then(Value::as_str),
        ),
        "checkup" => checkup::checkup(args.get("answer").unwrap_or(&Value::Null)),
        "mesh_adapter" => mesh_adapter::display(&args["status"]),
        "mesh_entry" => mesh::entry(args.get("status").unwrap_or(&Value::Null)),
        "mesh_members" => mesh::members(
            args.get("status").unwrap_or(&Value::Null),
            text(args, "groupBy"),
            text(args, "filter"),
            text(args, "sort"),
            text(args, "query"),
            &mesh::merged_devices(rows(args, "devices"), rows(args, "scanned")),
        ),
        "mesh_subnets" => mesh::subnets(
            args.get("status").unwrap_or(&Value::Null),
            text(args, "query"),
        ),
        "mesh_form" => mesh_form::review(args),
        "mesh_peer_lines" => json!(mesh_form::peer_lines(&args["peers"])),
        "address_plan" => mesh_address::address_plan(args),
        "address_acquiring" => mesh_address::acquiring(args.get("status").unwrap_or(&Value::Null)),
        // 样例在 `fixtures/interface_addresses.json`（由 `interface_addresses` 的测试读取），不在 `cases.json`。
        "interface_addresses" => interface_addresses::interface_addresses(args),
        "mesh_paths" => mesh::paths(args.get("status").unwrap_or(&Value::Null)),
        "mesh_bidirectional" => mesh::bidirectional::view(
            args.get("status").unwrap_or(&Value::Null),
            args.get("capabilities"),
            args.get("target").and_then(Value::as_str),
        ),
        // 样例在 `fixtures/mesh_native.json`（由 `mesh::native` 的测试读取），不在 `cases.json`。
        "mesh_native" => mesh::native::view(args),
        "mesh_notices" => mesh::notices(args.get("status").unwrap_or(&Value::Null)),
        "mesh_region" => mesh_relay::narrow_region(
            mesh::region_with_capabilities(
                args.get("status").unwrap_or(&Value::Null),
                args.get("capabilities"),
            ),
            args.get("status").unwrap_or(&Value::Null),
            args.get("platform").and_then(Value::as_str),
        ),
        "mesh_latency_tone" => json!(mesh::latency_tone(
            args.get("latencyMs").and_then(Value::as_u64),
            args.get("unreachable")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        )),
        // 这两条的样例在 `fixtures/mesh_direct.json`（由 `mesh_direct` 的测试读取），不在 `cases.json`。
        "mesh_direct" => mesh_direct::mesh_direct(
            args.get("member").unwrap_or(&Value::Null),
            args.get("status").unwrap_or(&Value::Null),
        ),
        "mesh_mark_saved" => mesh_direct::mark_saved(
            args.get("status").unwrap_or(&Value::Null),
            &args
                .get("savedNames")
                .and_then(Value::as_array)
                .map(|names| names.iter().filter_map(Value::as_str).collect::<Vec<_>>())
                .unwrap_or_default(),
        ),
        _ => return Some(Err(format!("unknown command {command}"))),
    };
    Some(Ok(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sample_gets_the_answer_it_lists() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/cases.json")).unwrap();
        assert!(cases.len() > 40, "the samples are missing");
        for case in &cases {
            let command = case["command"].as_str().unwrap();
            let answer = invoke(command, &case["args"])
                .unwrap_or_else(|| panic!("{command} is not a view command"));
            match case.get("refused") {
                Some(_) => assert!(answer.is_err(), "{case}"),
                None => assert_eq!(answer.as_ref(), Ok(&case["answer"]), "{case}"),
            }
        }
    }

    #[test]
    fn every_command_has_a_sample() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/cases.json")).unwrap();
        for name in [
            "parse_app_link",
            "find_link_node",
            "find_link_member",
            "combine_filter",
            "next_since",
            "next_rev",
            "merge_requests",
            "sort_requests",
            "request_rows",
            "describe_request",
            "filter_nodes",
            "group_nodes",
            "sort_nodes",
            "delay_tone",
            "overview",
            "proxies",
            "subscriptions",
            "groups",
            "connections",
            "path_latency",
            "logs",
            "traffic_stats",
            "decrypt_hosts",
            "decrypt_setup",
            "checkup",
            "mesh_adapter",
            "mesh_entry",
            "mesh_members",
            "mesh_subnets",
            "mesh_form",
            "mesh_peer_lines",
            "address_plan",
            "address_acquiring",
            "mesh_paths",
            "mesh_notices",
            "mesh_region",
            "mesh_latency_tone",
        ] {
            let command = format!("{PREFIX}{name}");
            assert!(
                cases.iter().any(|case| case["command"] == command.as_str()),
                "{command} has no sample"
            );
        }
    }

    #[test]
    fn other_commands_are_left_to_the_core() {
        assert_eq!(invoke("connect", &json!({})), None);
        assert!(invoke("view.reboot", &json!({})).unwrap().is_err());
    }
}

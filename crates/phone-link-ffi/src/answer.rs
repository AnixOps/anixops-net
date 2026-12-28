//! What of a computer's request reaches the app, and what of the app's answer reaches the computer. Everything
//! the gate of `client-core` does from the request and the answer alone is done here, so the app cannot forget it:
//! only well formed arguments are handed over, an engine request passes `client_mcp::policy` before the app sees
//! it, and its answer passes the policy again (connection details, URLs, the content level).

use client_mcp::agent::{self as wire, ActArgs, EngineArgs, LogsArgs, RefusedArgs};
use client_mcp::{
    policy, Access, Action, ContentLevel, LogLine, NodeGroup, Status, ACCESS_OFF, ACT_OFF, DENIED,
    NOT_CONNECTED, NO_ANSWER,
};
use serde_json::{json, Value};

const BAD_ARGUMENTS: &str = "The request's arguments are not valid.";
const BAD_ANSWER: &str = "AnixOps Net on the phone could not build the answer.";
/// The most log lines one request returns, as the desktop gate limits them.
const MAX_LOG_LINES: usize = 500;

/// How the app's answer to a request is made into the computer's.
#[derive(Debug)]
pub(crate) enum Kind {
    Access,
    Status,
    Nodes,
    Logs(usize),
    /// The engine request as the app was given it.
    Engine(Value),
    Act,
    /// `agent.refused`: recorded by the app, answered with nothing.
    Refused,
}

fn bad_arguments<E>(_: E) -> String {
    BAD_ARGUMENTS.to_string()
}

fn bad_answer<E>(_: E) -> String {
    BAD_ANSWER.to_string()
}

/// The arguments the app is given for `call`, or why the request is refused without asking it.
pub(crate) fn request(
    call: &str,
    args: Value,
    content: ContentLevel,
) -> Result<(Value, Kind), String> {
    match call {
        wire::ACCESS => Ok((json!({}), Kind::Access)),
        wire::STATUS => Ok((json!({}), Kind::Status)),
        wire::NODES => Ok((json!({}), Kind::Nodes)),
        wire::LOGS => {
            let LogsArgs { limit } = serde_json::from_value(args).map_err(bad_arguments)?;
            let limit = limit.min(MAX_LOG_LINES);
            Ok((json!(LogsArgs { limit }), Kind::Logs(limit)))
        }
        wire::ENGINE => {
            let EngineArgs { request } = serde_json::from_value(args).map_err(bad_arguments)?;
            let gated = policy::engine_request(&request).map_err(|refusal| refusal.message())?;
            policy::allowed_at(&gated, content).map_err(|refusal| refusal.message())?;
            Ok((json!({ "request": gated.clone() }), Kind::Engine(gated)))
        }
        wire::ACT => {
            let args: ActArgs = serde_json::from_value(args).map_err(bad_arguments)?;
            if matches!(&args.action, Action::SelectNode { node, .. } if node.trim().is_empty()) {
                return Err(BAD_ARGUMENTS.to_string());
            }
            Ok((json!(args), Kind::Act))
        }
        wire::REFUSED => {
            let args: RefusedArgs = serde_json::from_value(args).map_err(bad_arguments)?;
            if !client_mcp::tools::NAMES.contains(&args.tool.as_str()) {
                return Err(BAD_ARGUMENTS.to_string());
            }
            Ok((json!(args), Kind::Refused))
        }
        _ => Err(format!("{call} is not a request of an AI tool")),
    }
}

/// The name of a request as an access log shows it: an engine command, an action's kind, or the call.
pub(crate) fn log_name(call: &str, args: &Value) -> String {
    let pointer = match call {
        wire::ENGINE => "/request/cmd",
        wire::ACT => "/action/action",
        _ => "",
    };
    args.pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_else(|| call.trim_start_matches("agent."))
        .chars()
        .take(40)
        .collect()
}

/// What the computer is answered for the app's `value`. Fails closed: an answer that is not of the shape the
/// request has (an envelope around it, say) is refused, never passed on unfiltered.
pub(crate) fn answer(kind: &Kind, value: Value, content: ContentLevel) -> Result<Value, String> {
    match kind {
        Kind::Access => {
            let mut value = value;
            // The content level is the one set on the handle, which is the one applied to the answers.
            value
                .as_object_mut()
                .ok_or_else(|| BAD_ANSWER.to_string())?
                .insert("content".to_string(), json!(content));
            let access: Access = serde_json::from_value(value).map_err(bad_answer)?;
            Ok(json!(access))
        }
        // Read into the types a tool may be given and written again: a field they do not name is dropped.
        Kind::Status => {
            let status: Status = serde_json::from_value(value).map_err(bad_answer)?;
            Ok(json!(status))
        }
        Kind::Nodes => {
            let groups: Vec<NodeGroup> = serde_json::from_value(value).map_err(bad_answer)?;
            Ok(json!(groups))
        }
        Kind::Logs(limit) => {
            let mut lines: Vec<LogLine> = serde_json::from_value(value).map_err(bad_answer)?;
            lines.drain(..lines.len().saturating_sub(*limit));
            Ok(json!(lines))
        }
        Kind::Engine(request) => engine_answer(request, value, content),
        Kind::Act | Kind::Refused => Ok(json!({})),
    }
}

fn engine_answer(
    request: &Value,
    mut value: Value,
    content: ContentLevel,
) -> Result<Value, String> {
    // The level may have been lowered since the request arrived.
    policy::allowed_at(request, content).map_err(|refusal| refusal.message())?;
    let command = request["cmd"].as_str().unwrap_or_default();
    let object = value.as_object().ok_or_else(|| BAD_ANSWER.to_string())?;
    let shaped = match command {
        "connections" => object.contains_key("active"),
        "capture_requests" => object.contains_key("requests") || object.contains_key("error"),
        "capture_exchange" => object.contains_key("exchange") || object.contains_key("error"),
        _ => true,
    };
    if !shaped {
        return Err(BAD_ANSWER.to_string());
    }
    policy::engine_answer(command, &mut value, content);
    Ok(value)
}

/// The sentence for an error the app replies with: a code names one of the sentences the computer tells apart,
/// anything else is passed on as it is.
pub(crate) fn error_sentence(error: &str) -> String {
    match error {
        "access_off" => ACCESS_OFF,
        "act_off" => ACT_OFF,
        "denied" => DENIED,
        "no_answer" => NO_ANSWER,
        "not_connected" => NOT_CONNECTED,
        other => other,
    }
    .to_string()
}

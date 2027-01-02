//! The commands of the test environments (`desktop_dns::environments`, `backend::impl_environments`).

use super::handlers::Handler;
use super::*;

#[derive(Deserialize)]
struct Create {
    name: String,
    #[serde(default = "direct_by_default")]
    direct: bool,
}

fn direct_by_default() -> bool {
    true
}

#[derive(Deserialize)]
struct Rename {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Direct {
    id: String,
    direct: bool,
}

#[derive(Deserialize)]
struct AddEntry {
    id: String,
    draft: desktop_dns::redirects::Draft,
    #[serde(default)]
    replacing: Option<String>,
}

#[derive(Deserialize)]
struct Entries {
    id: String,
    entries: Vec<desktop_dns::redirects::Entry>,
}

#[derive(Deserialize)]
struct Activate {
    id: Option<String>,
}

#[derive(Deserialize)]
struct Redirecting {
    /// `None` makes a new environment called `name`.
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    name: String,
    draft: desktop_dns::redirects::Draft,
}

#[derive(Deserialize)]
struct Connection {
    host: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    network: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    host: String,
    port: u16,
    #[serde(default = "direct_by_default")]
    direct: bool,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// The handler of an environment command, `None` for any other name.
pub(super) fn handler(name: &str) -> Option<Handler> {
    let handler: Handler = match name {
        "redirect_environments" => |client, _| json(client.backend().redirect_environments()),
        "create_redirect_environment" => |client, args| {
            let Create { name, direct } = parse(args)?;
            json(
                client
                    .backend()
                    .create_redirect_environment(&name, direct)?,
            )
        },
        "rename_redirect_environment" => |client, args| {
            let Rename { id, name } = parse(args)?;
            json(client.backend().rename_redirect_environment(&id, &name)?)
        },
        "delete_redirect_environment" => |client, args| {
            let Id { id } = parse(args)?;
            json(client.backend().delete_redirect_environment(&id)?)
        },
        "set_redirect_environment_direct" => |client, args| {
            let Direct { id, direct } = parse(args)?;
            json(
                client
                    .backend()
                    .set_redirect_environment_direct(&id, direct)?,
            )
        },
        "add_redirect_environment_entry" => |client, args| {
            let AddEntry {
                id,
                draft,
                replacing,
            } = parse(args)?;
            json(client.backend().add_redirect_environment_entry(
                &id,
                &draft,
                replacing.as_deref(),
            )?)
        },
        "save_redirect_environment_entries" => |client, args| {
            let Entries { id, entries } = parse(args)?;
            json(
                client
                    .backend()
                    .save_redirect_environment_entries(&id, entries)?,
            )
        },
        "activate_redirect_environment" => |client, args| {
            let Activate { id } = parse(args)?;
            json(
                client
                    .backend()
                    .activate_redirect_environment(id.as_deref())?,
            )
        },
        "redirect_connection" => |client, args| {
            let Redirecting {
                environment,
                name,
                draft,
            } = parse(args)?;
            json(
                client
                    .backend()
                    .redirect_connection(environment.as_deref(), &name, &draft)?,
            )
        },
        "redirect_draft_from_connection" => |_, args| {
            let Connection {
                host,
                port,
                network,
            } = parse(args)?;
            json(desktop_dns::environments::draft_from_connection(
                &host, port, &network,
            )?)
        },
        "redirect_environment_status" => {
            |client, _| Ok(client.backend().redirect_environment_status())
        }
        // The probe blocks for up to its timeout, so neither the backend nor the switch lock is held across it.
        "probe_redirect_target" => |client, args| {
            let Probe {
                host,
                port,
                direct,
                timeout_ms,
            } = parse(args)?;
            let request = probe_request(&host, port, direct, timeout_ms)?;
            let engine = {
                let _settled = lock(&client.tun_switch);
                client.backend().engine_handle()
            };
            let answer = engine.and_then(|engine| engine.ask(request.to_string().as_bytes()));
            Ok(probe_answer(answer))
        },
        _ => return None,
    };
    Some(handler)
}

/// The kernel's `probe_target`, with `host` checked here so that a refusal from the engine can only mean that it
/// has no such command.
fn probe_request(
    host: &str,
    port: u16,
    direct: bool,
    timeout_ms: Option<u64>,
) -> Result<Value, String> {
    let host = host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    if host.parse::<std::net::IpAddr>().is_err()
        && (host.contains(':') || desktop_dns::redirects::target(host).is_err())
    {
        return Err(format!("\"{host}\" is not an address or a domain"));
    }
    if port == 0 {
        return Err("the port must be 1-65535".to_string());
    }
    let mut request = serde_json::json!({
        "cmd": "probe_target", "host": host, "port": port, "direct": direct
    });
    if let Some(timeout_ms) = timeout_ms {
        request["timeout_ms"] = timeout_ms.into();
    }
    Ok(request)
}

/// What the window is told: `answer` is `None` without a running engine, `Some(None)` when it refused the command.
fn probe_answer(answer: Option<Option<Value>>) -> Value {
    let running = answer.is_some();
    let result = answer.flatten().filter(|answer| answer["ok"].is_boolean());
    let supported = result.is_some();
    let result = result.unwrap_or(Value::Null);
    serde_json::json!({
        "running": running,
        "supported": supported,
        "ok": result["ok"].as_bool().unwrap_or(false),
        "elapsedMs": result["elapsed_ms"],
        "error": result["error"],
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_probe_is_checked_and_its_answer_told() {
        assert_eq!(
            probe_request("[::1]", 443, true, None).unwrap()["host"],
            "::1"
        );
        assert!(probe_request("bad host", 443, true, None).is_err());
        assert!(probe_request("a.example:80", 443, true, None).is_err());
        assert!(probe_request("a.example", 0, true, None).is_err());
        assert_eq!(probe_answer(None)["running"], false);
        let refused = probe_answer(Some(None));
        assert_eq!(
            (&refused["running"], &refused["supported"]),
            (&json!(true), &json!(false))
        );
        let told = probe_answer(Some(Some(
            json!({ "ok": true, "elapsed_ms": 12, "error": null }),
        )));
        assert_eq!(
            told,
            json!({ "running": true, "supported": true, "ok": true, "elapsedMs": 12, "error": null })
        );
    }
}

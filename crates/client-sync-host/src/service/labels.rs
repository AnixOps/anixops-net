//! Names a person can read for the records `sync_status` lists (lost to a deletion, waiting for a confirmation,
//! rejected rules). An address is cut to its host, since subscription and module addresses carry tokens in the
//! path and query, and pasted links are never named by their content.

use std::collections::{BTreeMap, BTreeSet};

use client_sync::{kind, Document};
use desktop_dns::rules::POLICIES;
use serde::Serialize;
use serde_json::Value;

use crate::mapping::Snapshot;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Label {
    kind: String,
    /// `None`: a window says what kind of item it is.
    name: Option<String>,
    /// The subscription of a node edit.
    source: Option<String>,
}

/// The kind and payload of `id`: the replica's live record, else the local item (the replica's tombstone of an
/// item lost to a deletion holds nothing).
fn find<'a>(id: &str, local: &'a Snapshot, replica: &'a Document) -> Option<(&'a str, &'a Value)> {
    let synced = replica.get(id).filter(|record| !record.deleted);
    synced
        .map(|record| (record.kind.as_str(), &record.payload))
        .or_else(|| local.items.get(id).map(|item| (item.kind, &item.payload)))
}

/// The labels of `ids`; one that neither side holds is left out.
pub(super) fn labels(
    ids: &BTreeSet<String>,
    local: &Snapshot,
    replica: &Document,
) -> BTreeMap<String, Label> {
    let label = |id: &String| {
        let (of, payload) = find(id, local, replica)?;
        let source = (of == kind::NODE_EDIT)
            .then(|| field(payload, "source"))
            .flatten()
            .and_then(|source| find(source, local, replica))
            .and_then(|(of, payload)| name(of, payload));
        let label = Label {
            kind: of.to_string(),
            name: name(of, payload),
            source,
        };
        Some((id.clone(), label))
    };
    ids.iter().filter_map(label).collect()
}

fn field<'a>(payload: &'a Value, name: &str) -> Option<&'a str> {
    let value = payload.get(name).and_then(Value::as_str);
    value.filter(|value| !value.is_empty())
}

/// For a setting, its record name, which a window words.
fn name(of: &str, payload: &Value) -> Option<String> {
    let named = || field(payload, "name").map(redact);
    match of {
        kind::SETTING => field(payload, "name").map(str::to_string),
        kind::SOURCE => named().or_else(|| field(payload, "url").and_then(host)),
        kind::PASTED_SOURCE => named(),
        kind::NODE_EDIT => named().or_else(|| {
            let server = field(payload, "server")?;
            Some(redact(&format!("{server}:{}", payload.get("port")?)))
        }),
        kind::RULE => field(payload, "line").map(rule),
        kind::PLUGIN => field(payload, "url").and_then(host),
        _ => None,
    }
}

/// The host (and port) of an address, without user information.
fn host(address: &str) -> Option<String> {
    let rest = address.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let host = authority.rsplit('@').next()?;
    (!host.is_empty()).then(|| host.to_string())
}

/// A rule line with its addresses cut. An address may hold commas, so after one only the policy and its option
/// are kept.
fn rule(line: &str) -> String {
    let mut address = false;
    let parts = line.split(',').filter_map(|part| {
        let known = |name: &&str| part.trim().eq_ignore_ascii_case(name);
        let kept = ["no-resolve", "REJECT-IMG"]
            .iter()
            .chain(&POLICIES)
            .any(known);
        if address && !kept {
            return None;
        }
        address |= part.contains("://");
        Some(redact(part))
    });
    parts.collect::<Vec<_>>().join(",")
}

/// `text` with every address in it cut: a web address to its host, any other link (which may be the credentials
/// themselves) to its scheme.
fn redact(text: &str) -> String {
    let cut = |word: &str| {
        let Some(at) = word.find("://") else {
            return word.to_string();
        };
        let lead = word[..at].trim_end_matches(|c: char| c.is_ascii_alphanumeric());
        let (before, address) = word.split_at(lead.len());
        let scheme = &address[..at - before.len()];
        let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
        match host(address).filter(|_| web) {
            Some(host) => format!("{before}{host}"),
            None => format!("{before}{scheme}://…"),
        }
    };
    let words: Vec<String> = text.split_whitespace().map(cut).collect();
    words.join(" ")
}

/// The saved server address as the status gives it: without user information, query or fragment. The transport
/// refuses an address with any of them; this covers an account file changed by hand.
pub(super) fn shown_address(address: &str) -> String {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = address.split_once("://") else {
        if address.contains('@') {
            return String::new();
        }
        return address.to_string();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}{path}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::mapping::Item;

    #[test]
    fn no_name_carries_a_token() {
        let address = "https://user:secret@sub.example:8443/s/secret-token?token=secret#secret";
        let source = Item::source(address, None, None);
        let items = [
            Item::node_edit(&source.id(), "n1", "", "node.example", 443),
            Item::node_removal(&source.id(), "n2"),
            Item::plugin("https://m.example/secret/ads.sgmodule?key=secret"),
            Item::plugin("https://m.example/api/secret"),
            Item::pasted_source("ss://secret@node.example:443", None, &[]),
            Item::source("https://other.example/x", Some(address), None),
            Item::rule(
                "k",
                "RULE-SET,https://r.example/secret.list?t=secret,REJECT",
                1,
                false,
            ),
            Item::rule(
                "u",
                "URL-REGEX,https://u.example/a{1,secret}/x,secret,DIRECT",
                2,
                false,
            ),
            source,
        ];
        let mut local = Snapshot::default();
        items.into_iter().for_each(|item| local.add(item));
        let ids: BTreeSet<String> = local.items.keys().cloned().collect();
        let labels = labels(&ids, &local, &Document::new());
        assert_eq!(labels.len(), ids.len());
        let shown = json!(labels).to_string();
        assert!(!shown.contains("secret"), "{shown}");
        for name in [
            "sub.example:8443",
            "node.example:443",
            "m.example",
            "RULE-SET,r.example,REJECT",
            "URL-REGEX,u.example,DIRECT",
        ] {
            assert!(shown.contains(&format!("\"{name}\"")), "{name} in {shown}");
        }
    }

    #[test]
    fn links_in_text_are_cut() {
        assert_eq!(
            redact("订阅https://a.example/t?k=1 备用"),
            "订阅a.example 备用"
        );
        assert_eq!(redact("vmess://eyJzZWNyZXQ"), "vmess://…");
        assert_eq!(redact("DOMAIN-SUFFIX"), "DOMAIN-SUFFIX");
    }

    #[test]
    fn the_server_address_is_shown_without_credentials_or_query() {
        assert_eq!(
            shown_address("https://me:pw@dav.example/a@b/?t=1#x"),
            "https://dav.example/a@b/"
        );
        assert_eq!(shown_address("https://dav.example"), "https://dav.example");
        assert_eq!(shown_address("me:pw@dav.example"), "");
    }
}

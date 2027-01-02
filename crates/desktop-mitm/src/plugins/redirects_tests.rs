use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use super::*;
use crate::plugins::{details, import_text, list, remove, set_enabled};

const PLUGIN: &str = concat!(
    "#!name = Mapping\n",
    "[Redirect]\n",
    "IP-CIDR,203.0.113.10/32,10.8.0.5:7000\n",
    "DOMAIN-SUFFIX,game.example.com,10.8.0.5\n",
);

fn nothing(_: &str, _: usize) -> Result<Vec<u8>, String> {
    Err("no downloads".to_string())
}

fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "anixops-plugin-redirects-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&directory);
    directory
}

fn rules(directory: &std::path::Path, id: &str) -> Vec<String> {
    details(directory, id)
        .unwrap()
        .redirects
        .into_iter()
        .map(|line| line.rule)
        .collect()
}

fn applied(directory: &std::path::Path, envelope: &str) -> Value {
    serde_json::from_str(&apply(envelope, directory).unwrap()).unwrap()
}

#[test]
fn only_approved_lines_of_an_enabled_plugin_reach_the_envelope() {
    let directory = scratch("approval");
    let id = import_text(&directory, "", PLUGIN, nothing).unwrap().id;
    let envelope = r#"{"schema_version":1}"#;
    set_enabled(&directory, &id, true).unwrap();
    // Enabled without approval: the rest of the plugin runs, its redirects do not.
    assert_eq!(apply(envelope, &directory).unwrap(), envelope);
    assert!(!list(&directory).unwrap()[0].redirects_approved);
    assert!(approve(
        &directory,
        &id,
        &["IP-CIDR,192.0.2.1/32,10.8.0.5".to_string()]
    )
    .is_err());
    approve(&directory, &id, &rules(&directory, &id)).unwrap();
    let summary = list(&directory).unwrap().remove(0);
    assert_eq!(
        (summary.redirect_count, summary.redirects_approved),
        (2, true)
    );
    assert_eq!(
        applied(&directory, envelope)["plugin_redirects"],
        json!([{ "plugin": "Mapping", "lines": rules(&directory, &id) }])
    );
    set_enabled(&directory, &id, false).unwrap();
    assert_eq!(apply(envelope, &directory).unwrap(), envelope);
    // Turning it on again keeps the approval of the same list.
    set_enabled(&directory, &id, true).unwrap();
    assert!(applied(&directory, envelope)["plugin_redirects"].is_array());
    remove(&directory, &id).unwrap();
    assert_eq!(apply(envelope, &directory).unwrap(), envelope);
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn a_changed_list_needs_approval_again() {
    let directory = scratch("changed");
    let id = import_text(&directory, "", PLUGIN, nothing).unwrap().id;
    approve(&directory, &id, &rules(&directory, &id)).unwrap();
    // The same lines in a new text keep the approval.
    import_text(&directory, "", &format!("{PLUGIN}# note\n"), nothing).unwrap();
    assert!(list(&directory).unwrap()[0].redirects_approved);
    import_text(
        &directory,
        "",
        &PLUGIN.replace("10.8.0.5:7000", "192.0.2.9:7000"),
        nothing,
    )
    .unwrap();
    let summary = list(&directory).unwrap().remove(0);
    assert!(!summary.redirects_approved);
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn the_user_s_lines_come_first_within_the_limit() {
    let directory = scratch("limit");
    let id = import_text(&directory, "", PLUGIN, nothing).unwrap().id;
    set_enabled(&directory, &id, true).unwrap();
    approve(&directory, &id, &rules(&directory, &id)).unwrap();
    let user: Vec<String> = (0..255)
        .map(|port| format!("DST-PORT,{},:80", port + 1))
        .collect();
    let envelope = json!({ "redirects": user }).to_string();
    let lines = applied(&directory, &envelope)["plugin_redirects"][0]["lines"].clone();
    assert_eq!(lines.as_array().unwrap().len(), 1);
    let listed = listed(&directory, 255);
    assert_eq!(
        listed
            .iter()
            .map(|line| line.over_limit)
            .collect::<Vec<_>>(),
        [false, true]
    );
    let full = json!({ "redirects": vec!["DST-PORT,1,:80"; 256] }).to_string();
    assert_eq!(apply(&full, &directory).unwrap(), full);
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn labels_stay_within_the_engine_s_limit() {
    assert_eq!(label("  "), "Plugin");
    let long = "中".repeat(100);
    let cut = label(&long);
    assert!(cut.len() <= 128 && long.starts_with(&cut) && cut.chars().count() == 42);
}

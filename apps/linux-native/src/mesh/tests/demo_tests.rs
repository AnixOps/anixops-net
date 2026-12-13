//! Tests of the demo answers and of the page of this device.

use super::*;

/// A round of answers for the demo network, with what the test needs changed.
fn demo_answers(variant: Option<&str>, region: Option<crate::mesh_own::Region>) -> Answers {
    Answers {
        status: Status::read(&demo::status(Language::English, variant)),
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region,
        failed: Failed::default(),
    }
}

fn demo_page(language: Language, answers: &Answers) -> Shown {
    shown(
        language,
        Link::Connected,
        true,
        Some(answers),
        false,
        &Query::default(),
        None,
    )
}

#[test]
fn members_the_core_did_not_answer_are_an_error_not_old_data() {
    for language in Language::ALL {
        let mut answers = demo_answers(None, None);
        answers.failed.members = true;
        let members = demo_page(language, &answers).members.unwrap();
        let text = members.failure.expect("an error");
        assert_eq!(text, Words(language).get("mesh.error.members"));
        assert!(!text.is_empty() && !text.contains('{'));
        // Neither rows nor the sentence of an empty list stand beside it, and it is not the loading state.
        assert!(members.groups.is_empty() && members.empty.is_none() && !members.loading);
    }
    // An answered question has no error.
    let answers = demo_answers(None, None);
    assert_eq!(
        demo_page(Language::English, &answers)
            .members
            .unwrap()
            .failure,
        None
    );
    // The error does not hide the rest of the page.
    let mut failed = demo_answers(None, None);
    failed.failed.members = true;
    let page = demo_page(Language::English, &failed);
    assert!(page.header.is_some() && page.own.is_some());
}

#[test]
fn the_paths_are_editable_only_when_the_engine_runs_the_command() {
    let can_edit = |region: Option<crate::mesh_own::Region>| {
        let mut answers = demo_answers(Some("paths"), region);
        answers.paths = Some(Paths::read(
            &json!({"policy": "latency", "links": [], "custom": []}),
        ));
        demo_page(Language::English, &answers)
            .paths
            .expect("the paths")
            .can_edit
    };
    // No answer about the region, or one without the flag (kernel 0.4): read-only.
    assert!(!can_edit(None));
    assert!(!can_edit(Some(crate::mesh_own::Region::read(
        &json!({"code": "eu"})
    ))));
    assert!(!can_edit(Some(crate::mesh_own::Region::read(
        &json!({"canEditPaths": false})
    ))));
    assert!(can_edit(Some(crate::mesh_own::Region::read(
        &json!({"canEditPaths": true})
    ))));
}

#[test]
fn the_page_of_this_device_is_built_from_the_snapshot_and_the_region() {
    let region = crate::mesh_own::Region::read(&json!({
        "code": "eu",
        "request": {"region": "ap", "state": "pending"},
        "targets": [{"code": "ap", "latencyMs": 80}],
        "canRequest": true,
        "canWithdraw": true,
        "canSetRelay": true,
        "canSetHostMode": true,
        "canAdvertise": true,
    }));
    let answers = demo_answers(Some("pending"), Some(region));
    let page = demo_page(Language::English, &answers);
    let own = page.own.expect("the device");
    assert_eq!(own.identity.len(), 3);
    let region = own.region.expect("the region");
    assert!(region.status.is_some() && region.can_withdraw && !region.can_request);
    assert!(own.roles.is_some() && own.advertising.is_some() && !own.running.is_empty());
    // The dialogs have the network, the targets and the settings.
    let forms = page.forms.expect("the forms");
    assert_eq!(forms.network_id, "office");
    assert_eq!(forms.targets.len(), 1);
    assert_eq!(
        forms.settings.and_then(|settings| settings.dns_enabled),
        Some(true)
    );
    // The notices of the region belong to the device's page, not to the banners.
    assert!(page
        .notices
        .iter()
        .all(|notice| !notice.text.contains("Awaiting")));
}

#[test]
fn a_page_without_a_network_or_a_device_has_no_page_of_this_device() {
    let none = Answers {
        status: Status::read(&json!({"available": true})),
        entry: Entry::read(&json!({})),
        members: Members::read(&json!({})),
        notices: Vec::new(),
        subnets: None,
        paths: None,
        region: None,
        failed: Failed::default(),
    };
    let page = demo_page(Language::English, &none);
    assert!(page.own.is_none() && page.forms.is_none());
    // A network the snapshot gives no device for: the dialogs work, the page of the device is not drawn.
    let mut status = demo::status(Language::English, None);
    status.as_object_mut().unwrap().remove("self");
    let mut answers = demo_answers(None, None);
    answers.status = Status::read(&status);
    let page = demo_page(Language::English, &answers);
    assert!(page.own.is_none() && page.forms.is_some());
}

#[test]
fn a_region_the_core_did_not_answer_leaves_the_region_without_actions() {
    let answers = demo_answers(None, None);
    let own = demo_page(Language::English, &answers).own.unwrap();
    let region = own.region.unwrap();
    assert!(!region.can_request && !region.can_withdraw && region.status.is_none());
    assert!(demo_page(Language::English, &answers)
        .forms
        .unwrap()
        .targets
        .is_empty());
}

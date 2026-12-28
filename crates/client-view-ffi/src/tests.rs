use super::*;
use std::ffi::{c_char, CStr, CString};
use std::ptr;

/// Calls the C function and reads its envelope, the way the Apple app does.
fn call(command: &str, args: Option<&str>) -> Result<Value, String> {
    let command = CString::new(command).unwrap();
    let args = args.map(|text| CString::new(text).unwrap());
    // SAFETY: Both strings are NUL-terminated and outlive the call; the answer is released once.
    let text = unsafe {
        let raw = anixops_view_invoke(
            command.as_ptr(),
            args.as_ref().map_or(ptr::null(), |text| text.as_ptr()),
        );
        assert!(!raw.is_null());
        let text = CStr::from_ptr(raw).to_str().unwrap().to_string();
        anixops_view_free(raw);
        text
    };
    read_envelope(&text)
}

fn read_envelope(text: &str) -> Result<Value, String> {
    let mut value: Value = serde_json::from_str(text).unwrap();
    let object = value.as_object_mut().unwrap();
    assert_eq!(object.len(), 1, "one key only: {text}");
    match (object.remove("ok"), object.remove("error")) {
        (Some(ok), None) => Ok(ok),
        (None, Some(error)) => Err(error.as_str().unwrap().to_string()),
        _ => panic!("not an envelope: {text}"),
    }
}

fn cases() -> Vec<Value> {
    serde_json::from_str(include_str!("../../client-view/fixtures/cases.json")).unwrap()
}

#[test]
fn every_sample_gets_the_same_answer_through_the_c_interface() {
    let cases = cases();
    assert!(cases.len() > 40, "the samples are missing");
    for case in &cases {
        let command = case["command"].as_str().unwrap();
        let args = case["args"].to_string();
        let answer = call(command, Some(&args));
        match case.get("refused") {
            Some(_) => assert!(answer.is_err(), "{case}"),
            None => assert_eq!(answer.as_ref(), Ok(&case["answer"]), "{case}"),
        }
        // The same call through Rust gives the same result, so the C path adds nothing of its own.
        let direct = client_view::invoke(command, &case["args"]).unwrap();
        assert_eq!(answer, direct, "{case}");
    }
}

#[test]
fn the_abi_version_is_one() {
    assert_eq!(anixops_view_abi_version(), 1);
}

#[test]
fn empty_arguments_mean_none() {
    let with_none = call("view.combine_filter", None);
    assert_eq!(with_none, call("view.combine_filter", Some("")));
    assert_eq!(with_none, call("view.combine_filter", Some("null")));
    assert_eq!(with_none, call("view.combine_filter", Some("  {} ")));
    assert!(with_none.is_ok());
}

#[test]
fn bad_input_is_an_error_envelope() {
    assert_eq!(call("", None), Err("command is empty".to_string()));
    assert_eq!(
        call("view.nothing_like_it", Some("{}")),
        Err("unknown command view.nothing_like_it".to_string())
    );
    assert_eq!(
        call("mesh.members", Some("{}")),
        Err("unknown command mesh.members".to_string())
    );
    assert_eq!(
        call("view.combine_filter", Some("{")),
        Err("arguments are not valid JSON".to_string())
    );
    assert_eq!(
        call("view.combine_filter", Some("[1]")),
        Err("arguments are not a JSON object".to_string())
    );
}

#[test]
fn a_null_command_is_an_error_envelope() {
    // SAFETY: A null command is allowed; the answer is released once.
    let text = unsafe {
        let raw = anixops_view_invoke(ptr::null(), ptr::null());
        let text = CStr::from_ptr(raw).to_str().unwrap().to_string();
        anixops_view_free(raw);
        text
    };
    assert_eq!(read_envelope(&text), Err("command is empty".to_string()));
}

#[test]
fn text_that_is_not_utf8_is_an_error_envelope() {
    let bad = CString::new(vec![0xff, 0xfe, b'x']).unwrap();
    let good = CString::new("view.combine_filter").unwrap();
    // SAFETY: The strings are NUL-terminated and outlive the calls; each answer is released once.
    let (first, second) = unsafe {
        let one = anixops_view_invoke(bad.as_ptr(), ptr::null());
        let two = anixops_view_invoke(good.as_ptr(), bad.as_ptr());
        let read = |raw: *mut c_char| {
            let text = CStr::from_ptr(raw).to_str().unwrap().to_string();
            anixops_view_free(raw);
            text
        };
        (read(one), read(two))
    };
    assert_eq!(
        read_envelope(&first),
        Err("text is not valid UTF-8".to_string())
    );
    assert_eq!(
        read_envelope(&second),
        Err("text is not valid UTF-8".to_string())
    );
}

#[test]
fn freeing_null_is_allowed() {
    // SAFETY: Null is accepted.
    unsafe { anixops_view_free(ptr::null_mut()) };
}

#[test]
fn a_panic_becomes_an_error_envelope() {
    assert_eq!(
        call("view.__panic", Some("{}")),
        Err("internal error".to_string())
    );
    // The library is still usable afterwards.
    assert!(call("view.combine_filter", None).is_ok());
}

#[test]
fn the_envelope_has_the_shape_of_the_android_bridge() {
    assert_eq!(invoke_text("view.combine_filter", ""), {
        let direct = client_view::invoke("view.combine_filter", &json!({})).unwrap();
        json!({ "ok": direct.unwrap() }).to_string()
    });
    assert_eq!(
        invoke_text("view.nothing_like_it", ""),
        json!({ "error": "unknown command view.nothing_like_it" }).to_string()
    );
}

#[test]
fn the_header_declares_every_exported_function() {
    let header = include_str!("../include/anixops_view.h");
    for declaration in [
        "uint32_t anixops_view_abi_version(void);",
        "char *anixops_view_invoke(const char *command, const char *args_json);",
        "void anixops_view_free(char *answer);",
        "uint8_t anixops_mesh_connection(const char *requested, const char *const *joined, size_t count);",
    ] {
        assert!(header.contains(declaration), "missing {declaration}");
    }
    assert!(header.contains("The version of this interface."));
}

#[test]
fn the_connection_decision_is_exported_from_this_library() {
    let name = CString::new("home").unwrap();
    let joined = [name.as_ptr()];
    // SAFETY: The array and the NUL-terminated name outlive the calls.
    let (named, automatic, denied) = unsafe {
        (
            anixops_mesh_connection(name.as_ptr(), joined.as_ptr(), 1),
            anixops_mesh_connection(ptr::null(), joined.as_ptr(), 1),
            anixops_mesh_connection(ptr::null(), joined.as_ptr(), 0),
        )
    };
    assert_eq!((named, automatic, denied), (2, 1, 0));
}

#[test]
fn a_scan_that_may_not_start_is_reported_and_sends_nothing() {
    let dir = std::env::temp_dir().join(format!("view-ffi-scan-{}", std::process::id()));
    let status = json!({
        "network": { "id": "office", "state": "not_joined" },
        "members": [{ "id": "gw", "subnets": ["192.168.1.0/24"] }],
    });
    let args = json!({ "dir": dir, "status": status, "subnet": "192.168.1.0/24" }).to_string();
    assert_eq!(call("scan.start", Some(&args)), Ok(json!({ "ok": true })));
    let answer = call("scan.answer", Some(&args)).unwrap();
    assert_eq!(answer["scans"]["192.168.1.0/24"]["error"], "not_connected");
    assert_eq!(answer["scannable"], json!([]));
    assert_eq!(answer["devices"], json!([]));
    assert_eq!(call("scan.status", None), Ok(json!({ "ok": true })));
    assert_eq!(call("scan.start", None), Err("dir is missing".to_string()));
}

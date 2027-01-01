//! The Apple apps' door into configuration sync (`client_sync_host::service`,
//! `docs/architecture/cloud-sync-apple.md`): a small C interface, see `include/anixops_sync.h`.
//!
//! The app pulls: it asks for the next request (a snapshot of its configuration, a change to it, a secret of the
//! keychain) and replies; this library never calls into it from its threads. The engine, the sync data's files and
//! their encryption are here.
//!
//! Strings in are NUL-terminated UTF-8, strings out are an envelope `{"ok": answer}` or `{"error": "reason"}`
//! released with `anixops_sync_free`. A panic is turned into an error instead of crossing the C boundary, so this
//! crate must not be built with `panic = "abort"`.
//!
//! No app links this yet, and only the three switches are mapped to records (`records`).

mod exchange;
mod files;
mod host;
mod records;
mod session;

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use files::{Files, KEY_LEN};

/// The version of the C interface; see `anixops_sync_abi_version`.
pub const ABI_VERSION: u32 = 1;

/// Sent when even building an envelope failed.
const INTERNAL_ERROR: &str = r#"{"error":"internal error"}"#;

/// Runs `call` and hands its envelope to the caller.
fn answered(call: impl FnOnce() -> Result<Value, String>) -> *mut c_char {
    let text = catch_unwind(AssertUnwindSafe(|| {
        match call() {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    }))
    .unwrap_or_else(|_| INTERNAL_ERROR.to_string());
    // Serialized JSON escapes control characters, so there is no interior NUL.
    CString::new(text).unwrap_or_default().into_raw()
}

/// # Safety
///
/// A non-null `text` must point to a NUL-terminated string that stays unchanged while it is used.
unsafe fn string<'a>(text: *const c_char) -> Result<&'a str, String> {
    if text.is_null() {
        return Err("a required text is missing".to_string());
    }
    // SAFETY: The caller supplies NUL-terminated strings.
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .map_err(|_| "text is not valid UTF-8".to_string())
}

/// The data folder and the local file key of `config_json`. No error quotes it.
fn configuration(text: &str) -> Result<(PathBuf, Files), String> {
    let bad = || "the configuration cannot be read".to_string();
    let mut config: Value = serde_json::from_str(text).map_err(|_| bad())?;
    let dir = config.get("dir").and_then(Value::as_str).ok_or_else(bad)?;
    let dir = PathBuf::from(dir);
    if !dir.is_absolute() {
        return Err("the data folder is not an absolute path".to_string());
    }
    // Taken out of the parsed text, so that this copy is wiped.
    let Some(Value::String(encoded)) = config.get_mut("fileKey").map(Value::take) else {
        return Err(bad());
    };
    let encoded = Zeroizing::new(encoded);
    let decoded = STANDARD.decode(encoded.as_bytes()).map_err(|_| bad())?;
    let decoded = Zeroizing::new(decoded);
    if decoded.len() != KEY_LEN {
        return Err(bad());
    }
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    key.copy_from_slice(&decoded);
    let files = Files::new(dir.clone(), key);
    Ok((dir, files))
}

/// `{"ok": value}` or `{"error": "reason"}`, and nothing else.
fn reply_of(text: &str) -> Result<Result<Value, ()>, String> {
    let bad = || "not a reply".to_string();
    let mut reply: Value = serde_json::from_str(text).map_err(|_| bad())?;
    let object = reply.as_object_mut().filter(|object| object.len() == 1);
    let object = object.ok_or_else(bad)?;
    match (object.remove("ok"), object.get("error")) {
        (Some(value), _) => Ok(Ok(value)),
        (None, Some(Value::String(_))) => Ok(Err(())),
        _ => Err(bad()),
    }
}

/// The version of the C interface.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_sync_abi_version() -> u32 {
    ABI_VERSION
}

/// Starts sync on a data folder, see the header.
///
/// # Safety
///
/// A non-null `config_json` must be a NUL-terminated string that stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_sync_open(config_json: *const c_char) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let (dir, files) = configuration(unsafe { string(config_json) }?)?;
        let handle = session::open(dir, files, None)?;
        Ok(json!({ "handle": handle }))
    })
}

/// Runs a `sync_*` command, see the header.
///
/// # Safety
///
/// Non-null arguments must be NUL-terminated strings that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_sync_command(
    handle: u64,
    name: *const c_char,
    args_json: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let (name, args) = unsafe { (string(name)?, string(args_json)?) };
        // Serde's message can quote a value, and these hold passwords.
        let args = serde_json::from_str(args).map_err(|_| "sync.arguments".to_string())?;
        session::get(handle)?.command(name, args)
    })
}

/// Waits for the next request to the app, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_sync_next_request(handle: u64, timeout_ms: u32) -> *mut c_char {
    answered(|| {
        let session = session::get(handle)?;
        let patience = Duration::from_millis(u64::from(timeout_ms));
        let request = session.host.exchange.next(patience)?;
        Ok(request.unwrap_or(Value::Null))
    })
}

/// Replies to a request, see the header.
///
/// # Safety
///
/// A non-null `reply_json` must be a NUL-terminated string that stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_sync_reply(
    handle: u64,
    request: u64,
    reply_json: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let reply = reply_of(unsafe { string(reply_json) }?)?;
        session::get(handle)?.host.exchange.reply(request, reply)?;
        Ok(Value::Null)
    })
}

/// Says that the app's synced configuration changed, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_sync_local_changed(handle: u64) -> *mut c_char {
    answered(|| {
        session::get(handle)?.host.local_changed();
        Ok(Value::Null)
    })
}

/// Ends a session, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_sync_stop(handle: u64) -> *mut c_char {
    answered(|| {
        session::stop(handle);
        Ok(Value::Null)
    })
}

/// Releases a string this library returned; null is accepted.
///
/// # Safety
///
/// A non-null `text` must come from a function of this library and must not be released twice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_sync_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: The pointer came from `CString::into_raw` in `answered`.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests;

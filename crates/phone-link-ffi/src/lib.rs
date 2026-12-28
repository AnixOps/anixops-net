//! The iOS app's door into the phone's side of the MCP link (`client_mcp::link`, docs/mcp-mobile.md): a small C
//! interface, see `include/anixops_phone.h`.
//!
//! The app pulls: it asks for the next request and replies; this library never calls into it from its threads.
//! Strings in are NUL-terminated UTF-8, strings out are an envelope `{"ok": answer}` or `{"error": "reason"}`
//! (as `client-view-ffi`) released with `anixops_phone_free`. A panic is turned into an error instead of
//! crossing the C boundary, so this crate must not be built with `panic = "abort"`.
//!
//! What the app is left to do is what only it can: the user's switches, the confirmation of an action, the
//! access log, and answering from the running client. What a computer may ask and be told is decided here
//! (`answer`).

mod answer;
mod server;

use std::ffi::{c_char, CStr, CString};
use std::net::IpAddr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use client_mcp::link::{self, Fingerprint, Identity, PairCode, PhoneInfo};
use client_mcp::phones::one_line_name;
use client_mcp::ContentLevel;
use serde_json::{json, Value};

use server::{Server, Timeouts};

/// The version of the C interface; see `anixops_phone_abi_version`.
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

/// # Safety
///
/// As [`string`].
unsafe fn object(text: *const c_char) -> Result<Value, String> {
    // SAFETY: Passed on from the caller.
    serde_json::from_str::<Value>(unsafe { string(text) }?)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| "not a JSON object".to_string())
}

fn field<'a>(object: &'a Value, name: &str) -> Result<&'a str, String> {
    object
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{name} is missing"))
}

/// # Safety
///
/// As [`string`].
unsafe fn identity(text: *const c_char) -> Result<Identity, String> {
    // SAFETY: Passed on from the caller.
    let saved = unsafe { object(text) }?;
    let read = |name: &str| {
        STANDARD
            .decode(field(&saved, name)?)
            .map_err(|_| "the phone's identity cannot be read".to_string())
    };
    Ok(Identity::from_der(read("certificate")?, read("key")?))
}

fn fingerprint(text: &str) -> Result<Fingerprint, String> {
    text.parse()
        .map_err(|error: std::io::Error| error.to_string())
}

/// # Safety
///
/// As [`string`].
unsafe fn fingerprints(text: *const c_char) -> Result<Vec<Fingerprint>, String> {
    // SAFETY: Passed on from the caller.
    let ids: Vec<String> = serde_json::from_str(unsafe { string(text) }?)
        .map_err(|_| "not a JSON list of computer ids".to_string())?;
    ids.iter().map(|id| fingerprint(id)).collect()
}

fn pair(identity: &Identity, request: &Value) -> Result<Value, String> {
    identity.check().map_err(|error| error.to_string())?;
    let code: PairCode = field(request, "code")?
        .parse()
        .map_err(|error: std::io::Error| error.to_string())?;
    let port = request
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0)
        .ok_or("port is missing")?;
    let addresses = match request.get("addresses") {
        None => Vec::new(),
        Some(list) => serde_json::from_value::<Vec<IpAddr>>(list.clone())
            .map_err(|_| "addresses is not a list of addresses".to_string())?,
    };
    let phone = PhoneInfo {
        name: one_line_name(field(request, "name")?),
        port,
        addresses,
    };
    let computer = link::join(&code, identity, &phone)
        .map_err(|error| format!("the computer could not be paired: {error}"))?;
    Ok(json!({
        "id": computer.fingerprint.to_string(),
        "name": one_line_name(&computer.name),
    }))
}

fn started(
    identity: Identity,
    port: u16,
    paired: Vec<Fingerprint>,
    timeouts: Timeouts,
) -> Result<Value, String> {
    let server = Server::start(identity, port, paired, timeouts)?;
    let port = server.port();
    Ok(json!({ "handle": server::keep(server), "port": port }))
}

/// The version of the C interface.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_phone_abi_version() -> u32 {
    ABI_VERSION
}

/// A new identity of this phone, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_phone_identity_generate() -> *mut c_char {
    answered(|| {
        let identity = Identity::generate().map_err(|error| error.to_string())?;
        Ok(json!({
            "certificate": STANDARD.encode(identity.certificate_der()),
            "key": STANDARD.encode(identity.key_der()),
            "id": identity.fingerprint().to_string(),
        }))
    })
}

/// Pairs with the computer of a pairing code, see the header.
///
/// # Safety
///
/// Non-null arguments must be NUL-terminated strings that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_join(
    identity_json: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    // SAFETY: Passed on from the caller.
    answered(|| unsafe { pair(&identity(identity_json)?, &object(request_json)?) })
}

/// Starts listening, see the header.
///
/// # Safety
///
/// Non-null arguments must be NUL-terminated strings that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_start(
    identity_json: *const c_char,
    port: u16,
    paired_json: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let (identity, paired) = unsafe { (identity(identity_json)?, fingerprints(paired_json)?) };
        started(identity, port, paired, Timeouts::default())
    })
}

/// Waits for the next request, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_phone_next_request(handle: u64, timeout_ms: u32) -> *mut c_char {
    answered(|| {
        let request =
            server::server(handle)?.next_request(Duration::from_millis(u64::from(timeout_ms)))?;
        Ok(request.unwrap_or(Value::Null))
    })
}

/// Whether an action may be taken now, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_phone_begin_action(handle: u64, request: u64) -> bool {
    catch_unwind(|| server::server(handle).is_ok_and(|server| server.begin_action(request)))
        .unwrap_or(false)
}

/// Replies to a request, see the header.
///
/// # Safety
///
/// A non-null `reply_json` must be a NUL-terminated string that stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_reply(
    handle: u64,
    request: u64,
    reply_json: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let mut reply = unsafe { object(reply_json) }?;
        let reply = match reply.as_object_mut() {
            Some(object) if object.len() == 1 => match (object.remove("ok"), object.get("error")) {
                (Some(value), _) => Ok(value),
                (None, Some(Value::String(error))) => Err(error.clone()),
                _ => return Err("not a reply".to_string()),
            },
            _ => return Err("not a reply".to_string()),
        };
        server::server(handle)?.reply(request, reply)?;
        Ok(Value::Null)
    })
}

/// Sets how much of captured requests computers may see, see the header.
///
/// # Safety
///
/// A non-null `level` must be a NUL-terminated string that stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_set_content(
    handle: u64,
    level: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let level = unsafe { string(level) }?;
        let content: ContentLevel = serde_json::from_value(json!(level))
            .map_err(|_| "the level is summary, headers or bodies".to_string())?;
        server::server(handle)?.set_content(content);
        Ok(Value::Null)
    })
}

/// Replaces the list of paired computers, see the header.
///
/// # Safety
///
/// A non-null `paired_json` must be a NUL-terminated string that stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_set_paired(
    handle: u64,
    paired_json: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let paired = unsafe { fingerprints(paired_json) }?;
        server::server(handle)?.set_paired(paired);
        Ok(Value::Null)
    })
}

/// Closes a computer's links, see the header.
///
/// # Safety
///
/// A non-null `computer` must be a NUL-terminated string that stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_disconnect(
    handle: u64,
    computer: *const c_char,
) -> *mut c_char {
    answered(|| {
        // SAFETY: Passed on from the caller.
        let computer = fingerprint(unsafe { string(computer) }?)?;
        server::server(handle)?.disconnect(computer);
        Ok(Value::Null)
    })
}

/// Stops listening, see the header.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_phone_stop(handle: u64) -> *mut c_char {
    answered(|| {
        if let Some(server) = server::remove(handle) {
            server.stop();
        }
        Ok(Value::Null)
    })
}

/// Releases a string this library returned; null is accepted.
///
/// # Safety
///
/// A non-null `text` must come from a function of this library and must not be released twice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_phone_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: The pointer came from `CString::into_raw` in `answered`.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests;

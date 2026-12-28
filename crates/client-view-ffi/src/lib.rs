//! The Apple apps' door into `client-view`: a C interface with three functions.
//!
//! The contract is the one the Windows and Android windows already use: a command name that starts
//! with `view.`, its arguments as a JSON object, and an answer that is the envelope `{"ok": answer}`
//! or `{"error": "reason"}` (the same shape as `apps/android-native/rust`). The commands and their
//! samples live in `client-view`; this crate adds none, so a new `view.` command needs no change
//! here. The one addition is `scan.` (the subnet scan, module `scan`), which needs this process's
//! sockets.
//!
//! The `view.` commands keep nothing between calls, and nothing is logged: the arguments carry
//! device names and addresses. A panic is turned into an error envelope instead of crossing the C
//! boundary, so this crate must not be built with `panic = "abort"`.

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

use serde_json::{json, Value};

mod scan;

/// The network connection decision, exported from this library as well (see `include/anixops_view.h`).
pub use client_view::mesh_connection::anixops_mesh_connection;

/// The version of the C interface; see `anixops_view_abi_version`.
pub const ABI_VERSION: u32 = 1;

/// Sent when even building an envelope failed.
const INTERNAL_ERROR: &str = r#"{"error":"internal error"}"#;

fn envelope(result: Result<Value, String>) -> String {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": error }),
    }
    .to_string()
}

/// Answers one command with an envelope. `args` empty or `null` mean no arguments.
pub fn invoke_text(command: &str, args: &str) -> String {
    let outcome = catch_unwind(AssertUnwindSafe(|| answer(command, args)));
    envelope(outcome.unwrap_or_else(|_| Err("internal error".to_string())))
}

fn answer(command: &str, args: &str) -> Result<Value, String> {
    if command.is_empty() {
        return Err("command is empty".to_string());
    }
    let args = match args.trim() {
        "" | "null" => json!({}),
        text => match serde_json::from_str::<Value>(text) {
            Ok(value) if value.is_object() => value,
            Ok(_) => return Err("arguments are not a JSON object".to_string()),
            Err(_) => return Err("arguments are not valid JSON".to_string()),
        },
    };
    #[cfg(test)]
    if command == "view.__panic" {
        panic!("test panic");
    }
    scan::invoke(command, &args)
        .or_else(|| client_view::invoke(command, &args))
        .unwrap_or_else(|| Err(format!("unknown command {command}")))
}

/// The version of the C interface.
#[unsafe(no_mangle)]
pub extern "C" fn anixops_view_abi_version() -> u32 {
    ABI_VERSION
}

/// Answers one shared-layer command, see `include/anixops_view.h`.
///
/// # Safety
///
/// A non-null `command` and `args_json` must point to NUL-terminated strings that stay readable and
/// unchanged for the duration of the call. The returned pointer must be released with
/// [`anixops_view_free`] and not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_view_invoke(
    command: *const c_char,
    args_json: *const c_char,
) -> *mut c_char {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let read = |text: *const c_char| -> Result<String, String> {
            if text.is_null() {
                return Ok(String::new());
            }
            // SAFETY: The caller supplies NUL-terminated strings.
            unsafe { CStr::from_ptr(text) }
                .to_str()
                .map(str::to_string)
                .map_err(|_| "text is not valid UTF-8".to_string())
        };
        match (read(command), read(args_json)) {
            (Ok(command), Ok(args)) => invoke_text(&command, &args),
            (Err(error), _) | (_, Err(error)) => envelope(Err(error)),
        }
    }));
    let text = outcome.unwrap_or_else(|_| INTERNAL_ERROR.to_string());
    // Serialized JSON escapes control characters, so an interior NUL cannot occur; the fallback is for safety.
    CString::new(text)
        .unwrap_or_else(|_| CString::new(INTERNAL_ERROR).expect("the fallback has no NUL"))
        .into_raw()
}

/// Releases an answer of [`anixops_view_invoke`]; null is accepted.
///
/// # Safety
///
/// A non-null `answer` must come from [`anixops_view_invoke`] and must not be released twice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_view_free(answer: *mut c_char) {
    if !answer.is_null() {
        // SAFETY: The pointer came from `CString::into_raw` in `anixops_view_invoke`.
        drop(unsafe { CString::from_raw(answer) });
    }
}

#[cfg(test)]
mod tests;

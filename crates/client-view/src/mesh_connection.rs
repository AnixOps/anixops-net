//! Eligibility for starting the tunnel when a mesh network is joined.
//!
//! This module also builds on its own for the Apple C interface.

use core::{
    ffi::{c_char, CStr},
    mem::size_of,
    slice,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MeshConnection {
    Denied = 0,
    Automatic = 1,
    Explicit = 2,
}

/// Allows a named request only while that name is joined. An automatic request needs any joined name.
pub fn mesh_connection<'a>(
    requested: Option<&[u8]>,
    joined: impl IntoIterator<Item = &'a [u8]>,
) -> MeshConnection {
    let mut names = joined.into_iter().filter(|name| !name.is_empty());
    match requested {
        Some(name) if names.any(|joined_name| joined_name == name) => MeshConnection::Explicit,
        None if names.next().is_some() => MeshConnection::Automatic,
        _ => MeshConnection::Denied,
    }
}

/// Returns the connection decision defined in `include/mesh_connection.h`.
///
/// # Safety
///
/// For a nonzero count within slice limits, a non-null, aligned `joined` must point to
/// `count` contiguous initialized pointers. Each non-null name and `requested` must point
/// to a readable NUL-terminated string. The array and strings must remain unchanged for
/// the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anixops_mesh_connection(
    requested: *const c_char,
    joined: *const *const c_char,
    count: usize,
) -> u8 {
    if count == 0
        || joined.is_null()
        || !joined.is_aligned()
        || count > isize::MAX as usize / size_of::<*const c_char>()
    {
        return MeshConnection::Denied as u8;
    }
    // SAFETY: The caller supplies the storage and NUL terminators. Null pointers aren't read.
    let requested = if requested.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(requested) }.to_bytes())
    };
    // SAFETY: The capacity checks above and the caller's array contract allow this slice.
    let joined = unsafe { slice::from_raw_parts(joined, count) };
    let names = joined
        .iter()
        .copied()
        .filter(|name| !name.is_null())
        .map(|name| {
            // SAFETY: The array's non-null entries point to NUL-terminated strings.
            unsafe { CStr::from_ptr(name) }.to_bytes()
        });
    mesh_connection(requested, names) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::{ffi::CString, ptr};

    #[test]
    fn policy_and_c_interface_match_the_examples() {
        let cases: Value =
            serde_json::from_str(include_str!("../fixtures/mesh_connection.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let requested = case["requested"].as_str();
            let joined: Vec<_> = case["joined"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap())
                .collect();
            let expected = case["result"].as_u64().unwrap();
            let decision = mesh_connection(
                requested.map(str::as_bytes),
                joined.iter().map(|name| name.as_bytes()),
            );
            assert_eq!(decision as u64, expected, "{case}");

            let requested = requested.map(|name| CString::new(name).unwrap());
            let joined: Vec<_> = joined
                .into_iter()
                .map(|name| CString::new(name).unwrap())
                .collect();
            let names: Vec<_> = joined.iter().map(|name| name.as_ptr()).collect();
            // SAFETY: The array and NUL-terminated strings outlive the call.
            let decision = unsafe {
                anixops_mesh_connection(
                    requested.as_ref().map_or(ptr::null(), |name| name.as_ptr()),
                    names.as_ptr(),
                    names.len(),
                )
            };
            assert_eq!(u64::from(decision), expected, "{case}");
        }
    }

    #[test]
    fn c_interface_does_not_allow_missing_network_names() {
        let missing = [ptr::null()];
        // SAFETY: Null inputs and the oversized count are rejected before the array is read.
        unsafe {
            let missing_array = anixops_mesh_connection(ptr::null(), ptr::null(), 1);
            let bad_size = anixops_mesh_connection(ptr::null(), missing.as_ptr(), usize::MAX);
            let null_name = anixops_mesh_connection(ptr::null(), missing.as_ptr(), missing.len());
            assert_eq!(missing_array, 0);
            assert_eq!(bad_size, 0);
            assert_eq!(null_name, 0);
        }
    }
}

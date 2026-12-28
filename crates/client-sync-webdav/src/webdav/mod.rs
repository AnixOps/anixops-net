//! [`Storage`] over WebDAV (RFC 4918), with what Nutstore, Nextcloud and Synology need: listings with
//! `Depth: 1`, trailing slashes on directories, `405` for a directory that exists, and weak or missing entity
//! tags.

mod propfind;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io::Read;
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder, RequestBuilder, Response};
use reqwest::header::{CONTENT_TYPE, ETAG, IF_MATCH, IF_NONE_MATCH};
use reqwest::{redirect, Method, Url};
use zeroize::Zeroizing;

use crate::{Condition, Entry, Fetched, RemotePath, Storage, StorageError};

/// A listing of a few hundred entries is far below this.
const MAX_LISTING_BYTES: usize = 2 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// A whole request, a device file on a slow link included.
const TIMEOUT: Duration = Duration::from_secs(180);
const PROPFIND_BODY: &str = concat!(
    r#"<?xml version="1.0" encoding="utf-8"?>"#,
    r#"<d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>"#
);

/// The account on the WebDAV server, usually an application password.
#[derive(Clone)]
pub struct Credentials {
    username: String,
    password: Zeroizing<String>,
}

impl Credentials {
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Credentials {
            username: username.into(),
            password: Zeroizing::new(password.into()),
        }
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials(..)")
    }
}

/// A folder on a WebDAV server. Only https, and redirects are never followed, so the credentials go to the
/// given server only.
pub struct WebDav {
    client: Client,
    /// The user's folder, ending in `/`.
    base: Url,
    credentials: Credentials,
}

impl fmt::Debug for WebDav {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebDav(..)")
    }
}

/// The folder's address: no user information, query or fragment, and a path ending in `/`.
fn folder(address: &str, https_only: bool) -> Result<Url, StorageError> {
    let mut url = Url::parse(address.trim()).map_err(|_| StorageError::Address)?;
    let scheme_allowed = url.scheme() == "https" || (!https_only && url.scheme() == "http");
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !scheme_allowed || !plain || url.host_str().is_none() {
        return Err(StorageError::Address);
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

fn builder() -> ClientBuilder {
    Client::builder()
        .redirect(redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TIMEOUT)
        .user_agent(concat!("AnixOpsNet/", env!("CARGO_PKG_VERSION")))
}

/// The error's own text holds the address, so only its sort is kept.
fn transport(error: &reqwest::Error) -> StorageError {
    if error.is_timeout() {
        StorageError::Timeout
    } else {
        StorageError::Network
    }
}

fn failure(status: u16) -> StorageError {
    match status {
        300..=399 => StorageError::Redirect,
        401 | 403 => StorageError::Auth,
        404 => StorageError::NotFound,
        409 => StorageError::Conflict,
        412 => StorageError::Precondition,
        other => StorageError::Status(other),
    }
}

fn read_bounded(response: Response, max: usize) -> Result<Vec<u8>, StorageError> {
    let limit = u64::try_from(max).unwrap_or(u64::MAX);
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(StorageError::TooLarge);
    }
    let mut bytes = Vec::new();
    response
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| StorageError::Network)?;
    if bytes.len() > max {
        return Err(StorageError::TooLarge);
    }
    Ok(bytes)
}

impl WebDav {
    /// `address` is an existing folder, such as the one the provider shows for WebDAV clients.
    pub fn new(address: &str, credentials: Credentials) -> Result<Self, StorageError> {
        let base = folder(address, true)?;
        let client = builder()
            .https_only(true)
            .build()
            .map_err(|_| StorageError::Network)?;
        Ok(WebDav {
            client,
            base,
            credentials,
        })
    }

    /// For the tests' server on the loopback address, without TLS.
    #[cfg(test)]
    fn plaintext(address: &str, credentials: Credentials) -> Result<Self, StorageError> {
        let base = folder(address, false)?;
        let client = builder()
            .no_proxy()
            .build()
            .map_err(|_| StorageError::Network)?;
        Ok(WebDav {
            client,
            base,
            credentials,
        })
    }

    fn url(&self, path: &RemotePath) -> Result<Url, StorageError> {
        let mut url = self.base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|()| StorageError::Address)?;
            segments.pop_if_empty().extend(path.segments());
            if path.is_directory() {
                segments.push("");
            }
        }
        Ok(url)
    }

    fn request(&self, method: &[u8], path: &RemotePath) -> Result<RequestBuilder, StorageError> {
        let method = Method::from_bytes(method).map_err(|_| StorageError::Address)?;
        let Credentials { username, password } = &self.credentials;
        Ok(self
            .client
            .request(method, self.url(path)?)
            .basic_auth(username, Some(password.as_str())))
    }
}

fn send(request: RequestBuilder) -> Result<Response, StorageError> {
    request.send().map_err(|error| transport(&error))
}

impl Storage for WebDav {
    fn list(&self, dir: &RemotePath, max: usize) -> Result<Vec<Entry>, StorageError> {
        let request = self
            .request(b"PROPFIND", dir)?
            .header("Depth", "1")
            .header(CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(PROPFIND_BODY);
        let response = send(request)?;
        match response.status().as_u16() {
            207 => {}
            // Anything else that "succeeds" is not a listing.
            200..=299 => return Err(StorageError::BadResponse),
            other => return Err(failure(other)),
        }
        let body = read_bounded(response, MAX_LISTING_BYTES)?;
        let name = dir.segments().last().ok_or(StorageError::Address)?;
        propfind::entries(&body, name, max)
    }

    fn get(&self, file: &RemotePath, max_bytes: usize) -> Result<Fetched, StorageError> {
        let response = send(self.request(b"GET", file)?)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(failure(status));
        }
        // A weak tag never matches in `If-Match`.
        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.starts_with('"'))
            .map(str::to_string);
        Ok(Fetched {
            bytes: read_bounded(response, max_bytes)?,
            etag,
        })
    }

    fn put(
        &self,
        file: &RemotePath,
        bytes: &[u8],
        condition: Condition<'_>,
    ) -> Result<(), StorageError> {
        let request = self
            .request(b"PUT", file)?
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(bytes.to_vec());
        let request = match condition {
            Condition::Always => request,
            Condition::IfAbsent => request.header(IF_NONE_MATCH, "*"),
            Condition::IfMatch(tag) => request.header(IF_MATCH, tag),
        };
        match send(request)?.status().as_u16() {
            200 | 201 | 204 => Ok(()),
            other => Err(failure(other)),
        }
    }

    fn mkdir(&self, dir: &RemotePath) -> Result<(), StorageError> {
        match send(self.request(b"MKCOL", dir)?)?.status().as_u16() {
            // 405: it exists.
            200 | 201 | 204 | 405 => Ok(()),
            other => Err(failure(other)),
        }
    }
}

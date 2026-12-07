//! The manual check for a newer version (设置 › 通用 › 关于, Windows and Linux).
//!
//! The check reads the download page's `latest.json` (and, for a pre-release build, `latest-beta.json`), compares
//! the version with the running one and answers with where to download the newer version. It never downloads or
//! runs anything: the window opens the download page in the browser. Nothing here runs by itself; the command
//! `check_update` is sent only when the user presses the button (docs/network-behavior.md "Windows 与 Linux 手动检查更新").
//!
//! Every address the answer carries is on the allowlist ([`allowed_link`]): the project's GitHub releases and its
//! GitHub Pages site. Anything else in the feed is dropped, and a feed whose own page address is not allowed fails.
//! The feed is read at most [`MAX_FEED_BYTES`] and has [`TIMEOUT`] to arrive. An error is `update.<kind>: <English>`
//! ([`FAILURES`]) without any address: the window words the kind in its own language.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;

use serde_json::{json, Value};

use crate::download::LimitedReadError;

/// The feed of the newest release (the stable one; before the first stable release, the newest pre-release).
pub const FEED_URL: &str = "https://anixops.github.io/anixops-net/latest.json";
/// The feed of a pre-release newer than the stable release; it exists only while there is one.
pub const BETA_FEED_URL: &str = "https://anixops.github.io/anixops-net/latest-beta.json";
/// The download page, which also carries the checksum notes.
pub const DOWNLOAD_PAGE: &str = "https://anixops.github.io/anixops-net/";

/// The only places a link of the feed may point to: the releases of the project, and its Pages site.
const ALLOWED_PREFIXES: [&str; 2] = [
    "https://github.com/AnixOps/anixops-net/releases/",
    "https://anixops.github.io/anixops-net/",
];

/// The kinds of failure `check_update` names before the colon, for a window to word.
pub const FAILURES: [&str; 5] = [
    "update.unreachable",
    "update.timeout",
    "update.server",
    "update.invalid",
    "update.too_large",
];

fn failure(kind: &str, english: &str) -> String {
    format!("{kind}: {english}")
}

/// The largest feed read: a real one is a few KiB.
pub const MAX_FEED_BYTES: u64 = 1024 * 1024;
/// How long the feed has to arrive.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// Whether `link` may be shown and opened: an `https` address under [`ALLOWED_PREFIXES`], without anything that
/// could lead out of it (a backslash, a control character or space, a dot segment, an encoded dot or slash).
pub fn allowed_link(link: &str) -> bool {
    if !ALLOWED_PREFIXES
        .iter()
        .any(|prefix| link.starts_with(prefix))
    {
        return false;
    }
    if link
        .chars()
        .any(|c| c.is_control() || c == ' ' || c == '\\')
    {
        return false;
    }
    let lower = link.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return false;
    }
    let path = link.split(['?', '#']).next().unwrap_or(link);
    !path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
}

/// A version as semver orders it: `1.2.0`, `v1.2.0-rc.1`, `1.2.0+build`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<Identifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Identifier {
    Number(u64),
    Text(String),
}

impl Version {
    /// Reads `text`, with an optional leading `v` and build metadata; `None` when it is not a semantic version.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let text = text.split('+').next()?;
        let (numbers, pre) = match text.split_once('-') {
            Some((numbers, pre)) => (numbers, Some(pre)),
            None => (text, None),
        };
        let mut parts = numbers.split('.');
        let mut core = [0_u64; 3];
        for slot in &mut core {
            *slot = number(parts.next()?)?;
        }
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => pre
                .split('.')
                .map(|part| {
                    if part.is_empty()
                        || !part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    {
                        None
                    } else if part.chars().all(|c| c.is_ascii_digit()) {
                        number(part).map(Identifier::Number)
                    } else {
                        Some(Identifier::Text(part.to_string()))
                    }
                })
                .collect::<Option<Vec<_>>>()?,
        };
        Some(Self { core, pre })
    }

    /// Whether this is a pre-release (`1.2.0-beta.1`).
    pub fn is_pre_release(&self) -> bool {
        !self.pre.is_empty()
    }
}

/// A numeric part without a sign or a leading zero.
fn number(part: &str) -> Option<u64> {
    if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    part.parse().ok()
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // A release is newer than any pre-release of the same version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialOrd for Identifier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Identifier {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.cmp(b),
            // Numbers rank below text.
            (Self::Number(_), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Number(_)) => Ordering::Greater,
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
        }
    }
}

/// What the download page publishes (`.github/scripts/download_page.py`, `release_json`); what is not read here
/// (`fallbacks`) is ignored.
#[derive(Debug, Deserialize)]
struct Feed {
    version: String,
    url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    assets: BTreeMap<String, String>,
}

/// A feed read and checked: its version, and the allowed links.
#[derive(Debug)]
struct Release {
    tag: String,
    version: Version,
    url: String,
    published_at: Option<String>,
    channel: String,
    assets: BTreeMap<String, String>,
}

/// Reads one feed. An error is a short sentence without any address.
fn read_feed(body: &[u8]) -> Result<Release, String> {
    let feed: Feed = serde_json::from_slice(body).map_err(|_| {
        failure(
            "update.invalid",
            "the update information is not in the expected form",
        )
    })?;
    let version = Version::parse(&feed.version).ok_or_else(|| {
        failure(
            "update.invalid",
            "the update information names no valid version",
        )
    })?;
    if !allowed_link(&feed.url) {
        return Err(failure(
            "update.invalid",
            "the update information points outside the project's download pages",
        ));
    }
    let assets = feed
        .assets
        .into_iter()
        .filter(|(name, link)| !name.is_empty() && name.len() <= 64 && allowed_link(link))
        .collect();
    Ok(Release {
        tag: feed.version.trim().to_string(),
        version,
        url: feed.url,
        published_at: feed
            .published_at
            .filter(|at| at.len() <= 40 && !at.chars().any(char::is_control)),
        channel: match feed.channel.as_deref() {
            Some("beta") => "beta".to_string(),
            _ => "stable".to_string(),
        },
        assets,
    })
}

/// The answer of `check_update` for the running version `current`, with `fetch` reading a feed's address.
///
/// A stable build reads `latest.json` only. A pre-release build also reads `latest-beta.json` (which is absent
/// while there is no newer pre-release, so its failure does not count) and takes the newer of the two.
pub fn check(
    current: &str,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Value, String> {
    let running = Version::parse(current).ok_or_else(|| {
        failure(
            "update.invalid",
            "the running version is not a valid version",
        )
    })?;
    let mut latest = read_feed(&fetch(FEED_URL)?)?;
    if running.is_pre_release() {
        if let Some(beta) = fetch(BETA_FEED_URL)
            .and_then(|body| read_feed(&body))
            .ok()
            .filter(|beta| beta.version > latest.version)
        {
            latest = beta;
        }
    }
    let newer = latest.version > running;
    Ok(json!({
        "current": current.trim(),
        "latest": latest.tag.trim_start_matches(['v', 'V']),
        "newer": newer,
        "url": latest.url,
        "downloadPage": DOWNLOAD_PAGE,
        "publishedAt": latest.published_at,
        "channel": latest.channel,
        "assets": latest.assets,
    }))
}

/// Reads `address` over HTTPS for [`check`]: only the Pages site, redirects only within it, [`MAX_FEED_BYTES`],
/// [`TIMEOUT`], `Accept: application/json` and no other header of its own. Errors say what failed, not where.
pub fn fetch(address: &str) -> Result<Vec<u8>, String> {
    if !address.starts_with(ALLOWED_PREFIXES[1]) {
        return Err(failure(
            "update.invalid",
            "the update address is not allowed",
        ));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 3 && allowed_link(attempt.url().as_str()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|_| {
            failure(
                "update.unreachable",
                "the update information could not be requested",
            )
        })?;
    let response = client
        .get(address)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| {
            if error.is_timeout() {
                failure(
                    "update.timeout",
                    "the update information did not arrive in time",
                )
            } else if error.is_status() {
                failure("update.server", "the update server answered with an error")
            } else {
                failure(
                    "update.unreachable",
                    "the update server could not be reached",
                )
            }
        })?;
    let declared = response.content_length();
    crate::download::read_limited(response, declared, MAX_FEED_BYTES).map_err(|error| match error {
        LimitedReadError::TooLarge { .. } => {
            failure("update.too_large", "the update information is too large")
        }
        LimitedReadError::Read(error) if error.kind() == std::io::ErrorKind::TimedOut => failure(
            "update.timeout",
            "the update information did not arrive in time",
        ),
        LimitedReadError::Read(_) => failure(
            "update.unreachable",
            "the update information could not be read",
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("{text} should parse"))
    }

    fn feed(version: &str, url: &str, assets: &str) -> Vec<u8> {
        format!(
            r#"{{"version":"{version}","url":"{url}","published_at":"2026-12-01T00:00:00Z","prerelease":false,"channel":"stable","assets":{assets}}}"#
        )
        .into_bytes()
    }

    const RELEASE: &str = "https://github.com/AnixOps/anixops-net/releases/tag/v1.3.0";

    #[test]
    fn versions_compare_as_semver() {
        assert!(v("1.2.0") < v("1.2.1"));
        assert!(v("1.2.9") < v("1.10.0"));
        assert!(v("v1.3.0") > v("1.2.99"));
        assert_eq!(v("v1.2.0").cmp(&v("1.2.0+build5")), Ordering::Equal);
        assert!(v("1.2.0-rc.1") < v("1.2.0"));
        assert!(v("1.2.0-beta.2") < v("1.2.0-beta.10"));
        assert!(v("1.2.0-beta.1") < v("1.2.0-beta.1.1"));
        assert!(v("1.2.0-1") < v("1.2.0-alpha"));
        assert!(v("1.2.0-alpha") < v("1.2.0-beta"));
        assert!(v("1.1.9") < v("1.2.0-rc.1"));
        assert!(v("1.2.0-rc.1").is_pre_release() && !v("1.2.0").is_pre_release());
    }

    #[test]
    fn rejects_what_is_not_a_version() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "01.2.3",
            "1.2.3-",
            "1.2.3-a..b",
            "v",
            "1.2.3-é",
            "-1.2.3",
        ] {
            assert!(Version::parse(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn the_allowlist_takes_the_project_pages_only() {
        for link in [
            "https://github.com/AnixOps/anixops-net/releases/tag/v1.3.0",
            "https://github.com/AnixOps/anixops-net/releases/download/v1.3.0/a.msi",
            "https://anixops.github.io/anixops-net/",
            "https://anixops.github.io/anixops-net/windows/",
        ] {
            assert!(allowed_link(link), "{link}");
        }
        for link in [
            "",
            "http://anixops.github.io/anixops-net/",
            "https://github.com/AnixOps/anixops-net/",
            "https://github.com/AnixOps/anixops-net/issues/1",
            "https://github.com/AnixOps/anixops-net-evil/releases/x",
            "https://github.com/AnixOps/anixops-net/releases/../../../evil",
            "https://github.com/AnixOps/anixops-net/releases/%2e%2e/x",
            "https://github.com/anixops/anixops-net/releases/x",
            "https://anixops.github.io/anixops-net-evil/",
            "https://anixops.github.io.evil.example/anixops-net/",
            "https://anixops.github.io/anixops-net/\\x",
            "https://anixops.github.io/anixops-net/a b",
            "https://anixops.github.io/anixops-net/a\nb",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(!allowed_link(link), "{link:?}");
        }
    }

    fn stable_only(body: Vec<u8>) -> impl Fn(&str) -> Result<Vec<u8>, String> {
        move |address| {
            if address == FEED_URL {
                Ok(body.clone())
            } else {
                Err(failure("update.server", "absent"))
            }
        }
    }

    #[test]
    fn a_newer_release_is_reported_with_its_allowed_links_only() {
        let body = feed(
            "v1.3.0",
            RELEASE,
            r#"{"windows":"https://github.com/AnixOps/anixops-net/releases/download/v1.3.0/a.msi","linux-deb":"https://evil.example/a.deb"}"#,
        );
        let answer = check("1.2.0", &stable_only(body)).unwrap();
        assert_eq!(answer["newer"], true);
        assert_eq!(answer["latest"], "1.3.0");
        assert_eq!(answer["current"], "1.2.0");
        assert_eq!(answer["url"], RELEASE);
        assert_eq!(answer["downloadPage"], DOWNLOAD_PAGE);
        assert_eq!(answer["channel"], "stable");
        let assets = answer["assets"].as_object().unwrap();
        assert!(assets.contains_key("windows"));
        assert!(!assets.contains_key("linux-deb"));
    }

    #[test]
    fn the_same_or_an_older_release_is_not_newer() {
        for latest in ["v1.2.0", "v1.1.0"] {
            let answer = check("1.2.0", &stable_only(feed(latest, RELEASE, "{}"))).unwrap();
            assert_eq!(answer["newer"], false, "{latest}");
        }
    }

    #[test]
    fn a_pre_release_build_also_reads_the_beta_feed() {
        let both = |address: &str| -> Result<Vec<u8>, String> {
            Ok(match address {
                FEED_URL => feed("v1.2.0", RELEASE, "{}"),
                BETA_FEED_URL => feed("v1.3.0-beta.1", RELEASE, "{}"),
                _ => return Err(failure("update.server", "unexpected")),
            })
        };
        let answer = check("1.2.0-beta.1", &both).unwrap();
        assert_eq!(answer["latest"], "1.3.0-beta.1");
        assert_eq!(answer["newer"], true);
        // A stable build never asks for it.
        let answer = check("1.2.0", &both).unwrap();
        assert_eq!(answer["latest"], "1.2.0");
        assert_eq!(answer["newer"], false);
    }

    #[test]
    fn a_missing_or_older_beta_feed_does_not_matter() {
        let answer = check("1.2.0-beta.1", &stable_only(feed("v1.2.0", RELEASE, "{}"))).unwrap();
        assert_eq!(answer["latest"], "1.2.0");
        assert_eq!(answer["newer"], true);
        let older_beta = |address: &str| -> Result<Vec<u8>, String> {
            Ok(if address == FEED_URL {
                feed("v1.2.0", RELEASE, "{}")
            } else {
                feed("v1.1.0-beta.1", RELEASE, "{}")
            })
        };
        assert_eq!(check("1.2.0", &older_beta).unwrap()["latest"], "1.2.0");
    }

    #[test]
    fn malformed_feeds_fail_without_an_address() {
        let bodies: Vec<Vec<u8>> = vec![
            b"".to_vec(),
            b"not json".to_vec(),
            b"[]".to_vec(),
            b"{}".to_vec(),
            br#"{"version":"v1.3.0"}"#.to_vec(),
            br#"{"version":7,"url":"x"}"#.to_vec(),
            feed("latest", RELEASE, "{}"),
            feed("v1.3", RELEASE, "{}"),
            feed("v1.3.0", "https://evil.example/releases/", "{}"),
            feed("v1.3.0", "", "{}"),
            vec![0xff, 0xfe, 0x00],
        ];
        for body in bodies {
            let error = check("1.2.0", &stable_only(body.clone())).unwrap_err();
            assert!(!error.contains("http"), "{error}");
            assert!(error.starts_with("update.invalid: "), "{error}");
        }
    }

    #[test]
    fn a_failed_fetch_is_the_answer() {
        let error = check("1.2.0", &|_: &str| {
            Err(failure(
                "update.unreachable",
                "the update server could not be reached",
            ))
        })
        .unwrap_err();
        assert!(error.starts_with("update.unreachable: "));
    }

    #[test]
    fn a_running_version_that_is_not_one_fails_before_any_fetch() {
        let never = |_: &str| -> Result<Vec<u8>, String> { panic!("no request") };
        assert!(check("dev", &never)
            .unwrap_err()
            .starts_with("update.invalid: "));
        assert!(FAILURES.iter().all(|kind| kind.starts_with("update.")));
    }

    #[test]
    fn only_the_pages_site_is_ever_requested() {
        assert!(fetch("https://example.com/latest.json").is_err());
        assert!(fetch("http://anixops.github.io/anixops-net/latest.json").is_err());
        assert!(
            FEED_URL.starts_with(ALLOWED_PREFIXES[1])
                && BETA_FEED_URL.starts_with(ALLOWED_PREFIXES[1])
        );
        assert!(allowed_link(DOWNLOAD_PAGE));
    }
}

//! What `anixops-mcp` keeps on the computer about the phones it paired with (docs/mcp-mobile.md): this
//! computer's identity and each phone's name, certificate fingerprint and addresses, in one file of the user's
//! configuration folder that only this user can read.

use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::link::{is_local, Identity, PairedPhone};

/// The file in the folder.
const FILE: &str = "phones.json";
/// Held locked while the file is read and written again.
const LOCK: &str = "phones.lock";
/// Addresses only asked for the route to them; nothing is sent. Private ranges, the mesh range and the
/// default route.
const ROUTES: [Ipv4Addr; 5] = [
    Ipv4Addr::new(192, 168, 254, 254),
    Ipv4Addr::new(10, 254, 254, 254),
    Ipv4Addr::new(172, 31, 254, 254),
    Ipv4Addr::new(100, 100, 100, 100),
    Ipv4Addr::new(8, 8, 8, 8),
];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// This computer's certificate and PKCS#8 key, DER as base64.
    certificate: String,
    key: String,
    phones: Vec<SavedPhone>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedPhone {
    name: String,
    fingerprint: String,
    addresses: Vec<SocketAddr>,
}

/// The configuration folder of the current user for this program.
pub fn default_dir() -> Option<PathBuf> {
    let set = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        // Not the roaming folder: the key and the phones belong to this computer.
        set("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        set("HOME")?.join("Library/Application Support")
    } else {
        set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|home| home.join(".config")))?
    };
    Some(base.join("anixops-mcp"))
}

/// This computer's identity and paired phones, as read from a folder.
pub struct Phones {
    dir: PathBuf,
    saved: Saved,
}

impl Phones {
    /// Reads the folder; a folder or file that is not there yet holds nothing. A file that cannot be read is an
    /// error and is left as it is.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        let saved = read(&dir)?;
        Ok(Self { dir, saved })
    }

    /// Locks the folder and reads the file again, so that what another run saved meanwhile is kept. An error
    /// when the identity is no longer the one read before: what was made with it does not belong in the file.
    fn reload(&mut self) -> io::Result<fs::File> {
        create_private_dir(&self.dir)?;
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let lock = options.open(self.dir.join(LOCK))?;
        lock.lock()?;
        let current = read(&self.dir)?;
        if !self.saved.certificate.is_empty() && current.certificate != self.saved.certificate {
            return Err(invalid(
                "this computer's identity changed meanwhile; run the command again",
            ));
        }
        self.saved = current;
        Ok(lock)
    }

    /// This computer's identity, made and saved on first use.
    pub fn identity(&mut self) -> io::Result<Identity> {
        let _lock = self.reload()?;
        if self.saved.certificate.is_empty() {
            let identity = Identity::generate()?;
            self.saved.certificate = STANDARD.encode(identity.certificate_der());
            self.saved.key = STANDARD.encode(identity.key_der());
            self.save()?;
            return Ok(identity);
        }
        let decode = |text: &str| {
            STANDARD
                .decode(text)
                .map_err(|_| invalid("this computer's identity cannot be read"))
        };
        Ok(Identity::from_der(
            decode(&self.saved.certificate)?,
            decode(&self.saved.key)?,
        ))
    }

    /// The paired phones. A record that cannot be read is left out.
    pub fn list(&self) -> Vec<PairedPhone> {
        self.saved
            .phones
            .iter()
            .filter_map(|phone| {
                Some(PairedPhone {
                    name: phone.name.clone(),
                    fingerprint: phone.fingerprint.parse().ok()?,
                    addresses: phone.addresses.clone(),
                })
            })
            .collect()
    }

    pub fn get(&self, name: &str) -> Option<PairedPhone> {
        self.list().into_iter().find(|phone| phone.name == name)
    }

    /// Saves a phone and answers the name it is kept under: its own, cleaned ([`shown_name`]), numbered when
    /// another phone has it. A phone paired again replaces its record.
    pub fn add(&mut self, phone: &PairedPhone) -> io::Result<String> {
        let fingerprint = phone.fingerprint.to_string();
        let _lock = self.reload()?;
        self.saved
            .phones
            .retain(|known| known.fingerprint != fingerprint);
        let own = shown_name(&phone.name);
        let mut name = own.clone();
        let mut number = 1;
        while self.saved.phones.iter().any(|known| known.name == name) {
            number += 1;
            name = format!("{own} {number}");
        }
        self.saved.phones.push(SavedPhone {
            name: name.clone(),
            fingerprint,
            addresses: phone.addresses.clone(),
        });
        self.save()?;
        Ok(name)
    }

    /// Forgets the phone called `name`; whether there was one.
    pub fn remove(&mut self, name: &str) -> io::Result<bool> {
        let _lock = self.reload()?;
        let before = self.saved.phones.len();
        self.saved.phones.retain(|phone| phone.name != name);
        if self.saved.phones.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Writes through a temporary file and a rename, readable by this user only (on Windows by the access
    /// rules of the user's own folder).
    fn save(&self) -> io::Result<()> {
        create_private_dir(&self.dir)?;
        let temporary = self.dir.join(format!("{FILE}.{}.tmp", std::process::id()));
        // A leftover of an earlier run could have other permissions: a new file is made.
        let _ = fs::remove_file(&temporary);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let bytes = serde_json::to_vec_pretty(&self.saved).map_err(io::Error::other)?;
        let mut file = options.open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, self.dir.join(FILE))
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn read(dir: &Path) -> io::Result<Saved> {
    match fs::read(dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| invalid(format!("{FILE} cannot be read: {error}"))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(error) => Err(error),
    }
}

/// Whether a character shows nothing of its own or reorders what is around it: direction controls, zero-width
/// and other invisible characters. A name holding them could read as another name.
pub fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// A name the other side of a link chose, as a phone may show it: one line of at most 64 characters, without
/// control, direction or zero-width characters.
pub fn one_line_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|character| !character.is_control() && !is_invisible(*character))
        .take(64)
        .collect();
    match name.trim() {
        "" => "?".to_string(),
        name => name.to_string(),
    }
}

/// A name a phone chose, as it may be printed, typed and copied into a shell: at most 64 characters, only
/// letters and digits of any script, spaces and `-_.`; control and invisible characters are dropped, anything
/// else becomes `_`.
pub fn shown_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|character| !character.is_control() && !is_invisible(*character))
        .map(|character| {
            if character.is_alphanumeric() || " -_.".contains(character) {
                character
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    match name.trim() {
        "" => "phone".to_string(),
        name => name.to_string(),
    }
}

/// The addresses a pairing code names: `given` first, then this computer's local IPv4 addresses on the routes
/// to [`ROUTES`]; at most eight. An address that is not local is refused.
pub fn local_addresses(given: &[IpAddr]) -> io::Result<Vec<IpAddr>> {
    if let Some(address) = given.iter().find(|address| !is_local(**address)) {
        return Err(invalid(format!("{address} is not a local address")));
    }
    let found = ROUTES.iter().filter_map(|route| {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect((*route, 53)).ok()?;
        let address = socket.local_addr().ok()?.ip();
        (is_local(address) && !address.is_loopback() && !address.is_unspecified())
            .then_some(address)
    });
    let mut addresses: Vec<IpAddr> = Vec::new();
    for address in given.iter().copied().chain(found) {
        if !addresses.contains(&address) && addresses.len() < 8 {
            addresses.push(address);
        }
    }
    Ok(addresses)
}

/// Where to listen for the phone's call: IPv6 (which takes IPv4 too on most systems) only when the code names
/// no IPv4 address.
pub fn pairing_bind(addresses: &[IpAddr]) -> SocketAddr {
    if addresses.iter().all(IpAddr::is_ipv6) {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

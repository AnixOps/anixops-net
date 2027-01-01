//! How much capture keeps of each connection and direction: the user's own setting, kept in the data folder and
//! given to the engine whenever capture is turned on (`set_capture`'s `max_connection_bytes`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "capture-limit.json";

/// The choices, smallest first: 64 KiB (the engine's own default), 256 KiB, 1 MiB and 4 MiB.
pub const OPTIONS: [u64; 4] = [64 * 1024, 256 * 1024, 1024 * 1024, 4 * 1024 * 1024];

#[derive(Debug, Serialize, Deserialize)]
struct Setting {
    bytes: u64,
}

/// What the window draws: the saved choice and the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CaptureLimitView {
    pub bytes: u64,
    pub options: [u64; 4],
}

pub fn view(bytes: u64) -> CaptureLimitView {
    CaptureLimitView {
        bytes,
        options: OPTIONS,
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The kept choice; the smallest when there is none, it is damaged or it is not one of [`OPTIONS`].
pub fn load(dir: &Path) -> u64 {
    std::fs::read(path(dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Setting>(&bytes).ok())
        .map(|setting| setting.bytes)
        .filter(|bytes| OPTIONS.contains(bytes))
        .unwrap_or(OPTIONS[0])
}

pub fn save(dir: &Path, bytes: u64) -> Result<(), String> {
    if !OPTIONS.contains(&bytes) {
        return Err(format!("{bytes} is not a capture limit on offer"));
    }
    let setting = serde_json::to_vec(&Setting { bytes }).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(path(dir), setting))
        .map_err(|error| format!("the capture limit could not be saved: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_until_one_on_offer_is_saved() {
        let dir =
            std::env::temp_dir().join(format!("anixops-net-capture-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), OPTIONS[0]);
        save(&dir, OPTIONS[3]).unwrap();
        assert_eq!(load(&dir), OPTIONS[3]);
        assert!(save(&dir, 1000).is_err());
        assert_eq!(load(&dir), OPTIONS[3]);
        std::fs::write(path(&dir), br#"{"bytes":1000}"#).unwrap();
        assert_eq!(load(&dir), OPTIONS[0]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

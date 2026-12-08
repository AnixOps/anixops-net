//! Whether the phone capture share is switched on, and on which port: the user's own setting, kept in the data
//! folder so that a window started again reads it and the engine that starts next gets the share again
//! (`Backend::launch`). The credentials the share asks phones for are `super::lan_share_auth`'s.
//!
//! The setting is only what the user asked for. The share is bound on the LAN only while an engine runs and
//! has accepted the start (`desktop_mitm::phone::started`); a refused start puts the setting back to off.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "lan-share.json";

/// The port a new setting starts with, the one the macOS client offers.
pub const DEFAULT_PORT: u16 = 8899;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanShareSetting {
    pub enabled: bool,
    /// `0` asks the engine for a free port at each start.
    pub port: u16,
}

impl Default for LanShareSetting {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
        }
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The kept setting; off on the default port when there is none or it is damaged.
pub fn load(dir: &Path) -> LanShareSetting {
    std::fs::read(path(dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, setting: LanShareSetting) -> Result<(), String> {
    let bytes = serde_json::to_vec(&setting).map_err(|error| error.to_string())?;
    std::fs::write(path(dir), bytes)
        .map_err(|error| format!("the LAN share setting could not be saved: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "anixops-net-lan-share-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_setting_is_off_until_saved_and_reads_back() {
        let dir = scratch("setting");
        assert_eq!(load(&dir), LanShareSetting::default());
        assert!(!load(&dir).enabled);
        let on = LanShareSetting {
            enabled: true,
            port: 9000,
        };
        save(&dir, on).unwrap();
        assert_eq!(load(&dir), on);
        std::fs::write(path(&dir), b"not json").unwrap();
        assert_eq!(load(&dir), LanShareSetting::default());
        let _ = std::fs::remove_dir_all(dir);
    }
}

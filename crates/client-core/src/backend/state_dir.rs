//! Where the engine keeps the address it chose for itself (`mesh_state_dir`). The directory is the platform's: it knows
//! which storage is private to the app and kept out of backups, so the platform names it through a source
//! ([`set_source`]) that the client sets once, and every engine start reads it ([`current`]). A platform without a
//! source starts the engine without a directory, so that the engine holds no automatic address there.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Where the directory comes from: its absolute path, or why it is not available.
pub type Source = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;

static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

/// Names where the directory comes from; the client calls it before the first start of an engine.
pub fn set_source(source: Source) {
    if let Ok(mut slot) = SOURCE.lock() {
        *slot = Some(source);
    }
}

/// The directory the next engine start hands the engine: `Ok(None)` without a source, an error when the source fails
/// or names a path that is not absolute (the engine would refuse it, and so would [`super::mesh::start_envelope`]).
pub fn current() -> Result<Option<PathBuf>, String> {
    let source = match SOURCE.lock() {
        Ok(slot) => slot.clone(),
        Err(_) => None,
    };
    let Some(source) = source else {
        return Ok(None);
    };
    let path = PathBuf::from(source()?);
    if !path.is_absolute() {
        return Err("the mesh state directory is not an absolute path".to_string());
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the source is process-wide, so the cases run in order.
    #[test]
    fn the_directory_is_what_the_source_names_and_only_when_it_is_usable() {
        // Absolute on the host the test runs on (Windows needs a drive letter).
        const DIR: &str = if cfg!(windows) {
            "C:\\data\\noBackup\\mesh-state"
        } else {
            "/data/noBackup/mesh-state"
        };
        set_source(Arc::new(|| Ok(DIR.to_string())));
        assert_eq!(current().unwrap(), Some(PathBuf::from(DIR)));
        set_source(Arc::new(|| Ok("mesh-state".to_string())));
        assert!(current().unwrap_err().contains("absolute"));
        set_source(Arc::new(|| Err("no storage".to_string())));
        assert_eq!(current().unwrap_err(), "no storage");
        set_source(Arc::new(|| Ok(String::new())));
        assert!(current().is_err());
    }
}

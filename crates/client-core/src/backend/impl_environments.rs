//! The test environments: named sets of redirects, one of which may be in use (`desktop_dns::environments`). A
//! change to the lines the engine gets restarts a running engine, as a change to the redirects does, which closes
//! the open connections; a refused change leaves the saved environments as they were.

use desktop_dns::environments::{Environments, Listing};
use desktop_dns::redirects::{Draft, Entry};
use serde_json::{json, Value};

use super::*;

impl Backend {
    pub fn redirect_environments(&self) -> Listing {
        desktop_dns::environments::current().listing()
    }

    /// Adds an empty environment; the result's `id` parameter names it.
    pub fn create_redirect_environment(
        &mut self,
        name: &str,
        direct: bool,
    ) -> Result<OperationResult, String> {
        let (next, id) = desktop_dns::environments::current().creating(name, direct)?;
        Ok(self.save_environments(&next, false)?.with("id", id))
    }

    pub fn rename_redirect_environment(
        &mut self,
        id: &str,
        name: &str,
    ) -> Result<OperationResult, String> {
        let next = desktop_dns::environments::current().renaming(id, name)?;
        self.save_environments(&next, false)
    }

    pub fn delete_redirect_environment(&mut self, id: &str) -> Result<OperationResult, String> {
        let next = desktop_dns::environments::current().deleting(id)?;
        self.save_environments(&next, false)
    }

    pub fn set_redirect_environment_direct(
        &mut self,
        id: &str,
        direct: bool,
    ) -> Result<OperationResult, String> {
        let next = desktop_dns::environments::current().setting_direct(id, direct)?;
        self.save_environments(&next, false)
    }

    /// Adds an entry from the editor's fields, or changes the one with id `replacing`.
    pub fn add_redirect_environment_entry(
        &mut self,
        id: &str,
        draft: &Draft,
        replacing: Option<&str>,
    ) -> Result<OperationResult, String> {
        let next = desktop_dns::environments::current().adding(id, draft, replacing)?;
        self.save_environments(&next, false)
    }

    /// Saves one environment's entries as the window changed them: switches, order and deletions.
    pub fn save_redirect_environment_entries(
        &mut self,
        id: &str,
        entries: Vec<Entry>,
    ) -> Result<OperationResult, String> {
        let next = desktop_dns::environments::current().saving(id, entries)?;
        self.save_environments(&next, false)
    }

    /// Puts the environment `id` in use, or none. A running engine restarts, which closes the open connections.
    pub fn activate_redirect_environment(
        &mut self,
        id: Option<&str>,
    ) -> Result<OperationResult, String> {
        let next = desktop_dns::environments::current().activating(id)?;
        self.save_environments(&next, true)
    }

    fn save_environments(
        &mut self,
        next: &Environments,
        reconnect: bool,
    ) -> Result<OperationResult, String> {
        let standalone = desktop_dns::redirects::current();
        let restart = reconnect
            || desktop_dns::environments::current().lines(&standalone) != next.lines(&standalone);
        self.replace_redirects(restart, |check| {
            desktop_dns::environments::replace(next, check)
        })
    }

    /// What the active environment's entries did since the engine started: `{running, supported, environment,
    /// entries}`. `supported` is false while no engine runs and for an engine without the `redirects` command.
    pub fn redirect_environment_status(&self) -> Value {
        let environments = desktop_dns::environments::current();
        let running = self.engine.is_running();
        let answer = running
            .then(|| self.engine.request(&json!({ "cmd": "redirects" })).ok())
            .flatten()
            .filter(|answer| answer["redirects"].is_array());
        let entries = answer
            .as_ref()
            .map(|answer| environments.status(&desktop_dns::redirects::current(), answer));
        json!({
            "running": running,
            "supported": answer.is_some(),
            "environment": environments.active_environment().map(|one| &one.id),
            "entries": entries.unwrap_or_default(),
        })
    }

    /// The running engine, for a request made with the backend let go.
    pub(crate) fn engine_handle(&self) -> Option<engine::EngineHandle> {
        self.engine.handle()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::backend;

    /// An environment's lines reach the engine's configuration only while it is in use, and a change elsewhere keeps
    /// them. `direct` is off: the pinned kernel refuses the `,direct` suffix.
    #[test]
    fn an_environment_reaches_the_engine_config_while_in_use() {
        use desktop_dns::redirects::Draft;

        let (mut backend, dir) = backend("environments");
        backend.set_direct_egress(true).unwrap();
        let created = backend.create_redirect_environment("联调", false).unwrap();
        let id = created.params["id"].clone();
        let draft = Draft {
            source: "192.0.2.77".to_string(),
            target: "198.51.100.7".to_string(),
            ..Draft::default()
        };
        backend
            .add_redirect_environment_entry(&id, &draft, None)
            .unwrap();
        let line = "IP-CIDR,192.0.2.77/32,198.51.100.7";
        assert!(!backend.envelope().unwrap().contains(line));
        backend.activate_redirect_environment(Some(&id)).unwrap();
        assert!(backend.envelope().unwrap().contains(line));
        let status = backend.redirect_environment_status();
        assert_eq!(status["running"], false, "{status}");
        assert_eq!(status["environment"], id.as_str(), "{status}");
        backend.delete_redirect_environment(&id).unwrap();
        assert!(!backend.envelope().unwrap().contains(line));
        assert_eq!(backend.redirect_environments().active, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

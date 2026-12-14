//! The machine's WinHTTP proxy an earlier client left behind (`winhttp_leftover`): looked at when the Windows
//! service starts and when the user asks to restore the network settings.

use super::winhttp_leftover::{Outcome, Watch};
use super::*;

impl Backend {
    /// Turns the check on, with the old client's data folder to read its records from. Nothing looks at the
    /// machine's WinHTTP proxy until this is called: only the Windows service does.
    pub fn watch_winhttp(&mut self, legacy_dir: Option<PathBuf>) {
        self.winhttp = Some(Watch { legacy_dir });
    }

    /// What the check needs from the backend, or `None` while it is off: the old client's folder and whether the
    /// engine runs. The caller does the check outside the lock and hands the answer to [`Backend::winhttp_settled`].
    pub fn winhttp_request(&self) -> Option<(Option<PathBuf>, bool)> {
        let watch = self.winhttp.as_ref()?;
        Some((watch.legacy_dir.clone(), self.engine.is_running()))
    }

    /// Takes what `winhttp_leftover::machine::check` answered: logs it and, with `announce`, tells the user once
    /// a window is there to show it.
    pub fn winhttp_settled(
        &mut self,
        answer: Result<Option<Outcome>, String>,
        announce: bool,
    ) -> Result<Option<Outcome>, String> {
        let notice = match &answer {
            Ok(Some(Outcome::Restored { from })) => {
                self.log(
                    LogLevel::Info,
                    &format!("the WinHTTP proxy {from} an earlier client left was put back as it recorded"),
                );
                self.notifications.winhttp_restored(from)
            }
            Ok(Some(Outcome::Reset { from })) => {
                self.log(
                    LogLevel::Info,
                    &format!("the WinHTTP proxy {from} had no listener and was reset to direct"),
                );
                self.notifications.winhttp_reset(from)
            }
            Ok(None) => return answer,
            Err(error) => {
                self.log(LogLevel::Error, error);
                return answer;
            }
        };
        if announce {
            self.notify(notice);
        }
        answer
    }

    fn notify(&mut self, notice: Notice) {
        if self.window_seen {
            self.pending_notices.push(notice);
        } else {
            self.held_notices.push(notice);
        }
    }

    /// The check, now, under the caller's lock: for the user's "restore network settings", which waits for it.
    #[cfg(windows)]
    pub(super) fn settle_winhttp_now(&mut self) -> Result<Option<Outcome>, String> {
        let Some((legacy_dir, engine_running)) = self.winhttp_request() else {
            return Ok(None);
        };
        let answer = winhttp_leftover::machine::check(legacy_dir.as_deref(), engine_running);
        self.winhttp_settled(answer, false)
    }

    #[cfg(not(windows))]
    pub(super) fn settle_winhttp_now(&mut self) -> Result<Option<Outcome>, String> {
        Ok(None)
    }
}

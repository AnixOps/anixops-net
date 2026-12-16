//! The machine's WinHTTP proxy an earlier client left behind (`winhttp_leftover`): looked at when the Windows
//! service starts and when the user asks to restore the network settings. The look (which probes ports for
//! seconds) is made without the backend lock; the lock is taken only to act on it.

use super::winhttp_leftover::{Look, Outcome, Watch};
use super::*;

impl Backend {
    /// Turns the check on, with the old client's data folder to read its records from and this client's own to
    /// keep the used ones in. Nothing looks at the machine's WinHTTP proxy until this is called: only the
    /// Windows service does.
    pub fn watch_winhttp(&mut self, legacy_dir: Option<PathBuf>, data_dir: Option<PathBuf>) {
        self.winhttp = Some(Watch {
            legacy_dir,
            data_dir,
        });
    }

    /// What the look needs from the backend, or `None` while the check is off: the old client's folder, this
    /// client's folder and whether the engine runs. The caller looks outside the lock and hands the answer to
    /// [`Backend::winhttp_apply`].
    pub fn winhttp_request(&self) -> Option<(Option<PathBuf>, Option<PathBuf>, bool)> {
        let watch = self.winhttp.as_ref()?;
        Some((
            watch.legacy_dir.clone(),
            watch.data_dir.clone(),
            self.engine.is_running(),
        ))
    }

    /// Acts on a look made outside the lock, after asking again whether the engine runs and reading the value
    /// again (`machine::apply`), then takes the answer as [`Backend::winhttp_settled`] does.
    pub fn winhttp_apply(
        &mut self,
        looked: Result<Option<Look>, String>,
        announce: bool,
    ) -> Result<Option<Outcome>, String> {
        let answer = match looked {
            Ok(Some(look)) => self.apply_look(look),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        self.winhttp_settled(answer, announce)
    }

    #[cfg(windows)]
    fn apply_look(&self, look: Look) -> Result<Option<Outcome>, String> {
        let Some((_, data_dir, engine_running)) = self.winhttp_request() else {
            return Ok(None);
        };
        winhttp_leftover::machine::apply(look, engine_running, data_dir.as_deref())
    }

    /// Only Windows has a machine WinHTTP proxy.
    #[cfg(not(windows))]
    fn apply_look(&self, _look: Look) -> Result<Option<Outcome>, String> {
        Ok(None)
    }

    /// Takes what `winhttp_leftover::machine::apply` answered: logs it and, with `announce`, tells the user once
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
}

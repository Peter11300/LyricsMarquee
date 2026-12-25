//! yt-dlp, the program that gets the sound and the words of a music video from YouTube: installed without asking, and
//! kept up to date the same way.

use super::{App, Job};
use crate::mv_sync::{EngineError, CAN_INSTALL_ENGINE};
use crate::util::{clock_ms, is_fresh};

const AUTO_INSTALL_MAX_TRIES: u32 = 3;
const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
const CHECK_EVERY_MS: f64 = 7.0 * DAY_MS;
/// While it gets nothing from YouTube. A new version mostly comes within some days.
const CHECK_EVERY_IN_TROUBLE_MS: f64 = DAY_MS;
/// Not while the first song is looked up.
const FIRST_CHECK_MS: f64 = 2.0 * 60.0 * 1000.0;
/// When GitHub could not be reached.
const CHECK_RETRY_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;

#[derive(Default)]
pub struct Engine {
    /// `None` until it was looked for.
    pub is_ready: Option<bool>,
    /// The user waits for it.
    pub is_installing: bool,
    /// How many percent are downloaded.
    pub progress: Option<u32>,
    /// Why there is none that works, or what became of it when the user asked for a new one.
    pub message: String,
    /// It got nothing from several videos in a row.
    pub is_in_trouble: bool,
    /// It is looked for a new one, whether the user knows or not.
    is_busy: bool,
    pub(super) next_check: Option<f64>,
}

impl App {
    pub(super) fn on_engine_ready(&mut self, is_ready: bool) {
        let is_first = self.engine.is_ready.replace(is_ready).is_none();
        if !is_first || !CAN_INSTALL_ENGINE {
            return;
        }
        if is_ready {
            return self.schedule_engine_check();
        }
        // Not optional, so it is fetched without asking. A failed download (offline, blocked network) is repeated
        // at the next starts, a few times at most.
        if self.settings.engine_auto_install_tries < AUTO_INSTALL_MAX_TRIES {
            self.settings.engine_auto_install_tries += 1;
            self.save_settings();
            self.install_engine();
        }
    }

    /// Not when there is none that runs: something on this computer is against it, and it would be downloaded again and
    /// again. The next start tries it.
    pub(super) fn schedule_engine_check(&mut self) {
        self.engine.next_check = None;
        if !CAN_INSTALL_ENGINE || self.engine.is_ready != Some(true) || !self.settings.auto_mv_sync {
            return;
        }
        let every = if self.engine.is_in_trouble { CHECK_EVERY_IN_TROUBLE_MS } else { CHECK_EVERY_MS };
        let checked_at = self.settings.engine_checked_at;
        let wait = if is_fresh(checked_at, every) { every - (clock_ms() - checked_at) } else { 0.0 };
        self.engine.next_check = Some(self.now + wait.max(FIRST_CHECK_MS));
    }

    pub(super) fn tick_engine(&mut self) {
        if self.engine.next_check.is_some_and(|at| self.now >= at) {
            self.engine.next_check = None;
            self.look_for_engine();
        }
    }

    fn look_for_engine(&mut self) {
        if !std::mem::replace(&mut self.engine.is_busy, true) {
            // One that the user has installed is no help when it is the one that gets nothing
            self.begin(Job::EngineInstall { even_beside_others: self.engine.is_in_trouble });
        }
    }

    /// Asked by the user, or missing.
    pub(super) fn install_engine(&mut self) {
        if !self.engine.is_installing {
            self.engine.is_installing = true;
            self.engine.progress = None;
            self.engine.message.clear();
            self.look_for_engine();
        }
    }

    pub(super) fn on_engine_installed(&mut self, result: Result<bool, EngineError>) {
        self.engine.is_busy = false;
        self.engine.progress = None;
        let was_asked = std::mem::take(&mut self.engine.is_installing);
        let was_ready = self.engine.is_ready == Some(true);
        match result {
            Ok(is_new) => {
                self.engine.is_ready = Some(true);
                self.settings.engine_checked_at = clock_ms();
                self.save_settings();
                self.engine.is_in_trouble &= !is_new;
                self.engine.message = if was_asked && self.engine.is_in_trouble { self.t("engineIsLatest") } else { String::new() };
                self.schedule_engine_check();
                if is_new || !was_ready {
                    self.ask_engine_again(was_asked);
                }
            }
            Err(err) => {
                self.log("yt-dlp", &err.message);
                self.engine.is_ready = Some(!err.is_unusable);
                self.schedule_engine_check();
                self.engine.next_check = self.engine.next_check.map(|_| self.now + CHECK_RETRY_MS);
                if was_asked || err.is_unusable {
                    self.engine.message = if err.message.is_empty() { self.t("dlgNetworkErrDetail") } else { err.message };
                }
            }
        }
    }

    /// `reason`: what it said when it got nothing from several videos in a row.
    pub(super) fn on_engine_trouble(&mut self, reason: Option<String>) {
        let was = std::mem::replace(&mut self.engine.is_in_trouble, reason.is_some());
        if was == reason.is_some() {
            return;
        }
        match reason {
            Some(reason) => self.log("yt-dlp", &reason),
            None => self.engine.message.clear(),
        }
        self.schedule_engine_check();
    }
}

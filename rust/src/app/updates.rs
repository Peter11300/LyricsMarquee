//! New versions of the program itself.

use super::{App, AskedBy, Effect, Job};
use crate::types::Error;
use crate::update::{UpdateInfo, CURRENT_VERSION};
use crate::util::{clock_ms, is_fresh};
use std::path::PathBuf;

const SNOOZE_MS: f64 = 3.0 * 24.0 * 60.0 * 60.0 * 1000.0; // "Later": ask again after three days
const FIRST_CHECK_MS: f64 = 6000.0;
const CHECK_EVERY_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;
const FEEDBACK_MS: f64 = 3000.0;
const QUIT_FOR_INSTALLER_MS: f64 = 600.0;

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateProgress {
    Downloading(u32),
    Installing,
    Failed(String),
}

/// On the button of the settings window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckFeedback {
    Checking,
    UpToDate,
    Failed,
}

#[derive(Default)]
pub(super) struct Updates {
    pub info: Option<UpdateInfo>,
    pub progress: Option<UpdateProgress>,
    feedback: Option<(CheckFeedback, f64)>,
    /// Number of the open question "install the new version?".
    question: Option<u64>,
    is_downloading: bool,
    next_check: Option<f64>,
    quit_at: Option<f64>,
}

impl Updates {
    pub fn next_deadline(&self) -> Option<f64> {
        [self.next_check, self.quit_at, self.feedback.map(|f| f.1).filter(|at| at.is_finite())].into_iter().flatten().reduce(f64::min)
    }
}

impl App {
    pub fn update_info(&self) -> Option<&UpdateInfo> {
        self.updates.info.as_ref().filter(|info| info.has_update)
    }
    pub fn update_progress(&self) -> Option<&UpdateProgress> {
        self.updates.progress.as_ref()
    }
    pub fn check_feedback(&self) -> Option<CheckFeedback> {
        self.updates.feedback.map(|f| f.0)
    }

    pub(super) fn schedule_update_checks(&mut self) {
        self.updates.next_check = self.settings.auto_check_updates.then_some(self.now + FIRST_CHECK_MS);
    }

    pub(super) fn tick_updates(&mut self) {
        let now = self.now;
        if self.updates.next_check.is_some_and(|at| now >= at) {
            self.updates.next_check = Some(now + CHECK_EVERY_MS);
            self.check_updates(AskedBy::Timer);
        }
        if self.updates.feedback.is_some_and(|(_, until)| now >= until) {
            self.updates.feedback = None;
        }
        if self.updates.quit_at.is_some_and(|at| now >= at) {
            self.updates.quit_at = None;
            self.effects.push(Effect::Quit);
        }
    }

    pub(super) fn check_updates(&mut self, by: AskedBy) {
        if by == AskedBy::SettingsWindow {
            self.updates.feedback = Some((CheckFeedback::Checking, f64::INFINITY));
        }
        self.begin(Job::UpdateCheck { by });
    }

    pub(super) fn on_update_check(&mut self, by: AskedBy, result: Result<UpdateInfo, Error>) {
        if by == AskedBy::SettingsWindow {
            self.updates.feedback = match &result {
                Ok(info) if info.has_update => None,
                Ok(_) => Some((CheckFeedback::UpToDate, self.now + FEEDBACK_MS)),
                Err(_) => Some((CheckFeedback::Failed, self.now + FEEDBACK_MS)),
            };
        }
        let title = self.t("dlgCheckTitle");
        match result {
            Err(err) if by == AskedBy::Menu => {
                let (message, detail) = (self.t("dlgNetworkErrTitle"), format!("{err}\n{}", self.t("dlgNetworkErrDetail")));
                self.effects.push(Effect::Message { is_warning: true, title, message, detail });
            }
            Err(_) => {}
            Ok(info) => {
                let has_update = info.has_update;
                let is_snoozed = info.latest_version == self.settings.dismissed_update_version && is_fresh(self.settings.dismissed_update_at, SNOOZE_MS);
                self.updates.info = Some(info);
                match by {
                    AskedBy::Menu if has_update => self.ask_update(),
                    AskedBy::Menu => {
                        let (message, detail) = (self.tr("dlgUpToDateMsg", &[("version", CURRENT_VERSION)]), self.t("dlgUpToDateDetail"));
                        self.effects.push(Effect::Message { is_warning: false, title, message, detail });
                    }
                    // Else nobody has answered the last question yet
                    _ if has_update && !is_snoozed && self.updates.question.is_none() && !self.updates.is_downloading => self.ask_update(),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn ask_update(&mut self) {
        if self.updates.is_downloading {
            self.effects.push(Effect::OpenSettings { first_run: false }); // shows how far it is
            return;
        }
        let Some((latest, can_install)) = self.update_info().map(|info| (info.latest_version.clone(), info.installer.is_some())) else { return };
        if self.updates.question.is_some() {
            self.effects.push(Effect::CloseUpdateQuestion); // asked for by hand: the old one may be behind other windows
        }
        self.last_id += 1;
        self.updates.question = Some(self.last_id);
        self.effects.push(Effect::AskUpdate { id: self.last_id, latest, can_install });
    }

    pub(super) fn on_update_answer(&mut self, id: u64, choice: u32) {
        if self.updates.question != Some(id) {
            return; // closed to make room for a newer one, which is not an answer
        }
        self.updates.question = None;
        let Some(info) = self.update_info().cloned() else { return };
        match choice {
            0 => {
                if info.installer.is_some() {
                    self.effects.push(Effect::OpenSettings { first_run: false });
                }
                self.install_update();
            }
            1 => self.open_url(info.release_url),
            _ => {
                self.settings.dismissed_update_version = info.latest_version;
                self.settings.dismissed_update_at = clock_ms(); // outlives the program
                self.save_settings();
            }
        }
    }

    pub(super) fn install_update(&mut self) {
        let Some(info) = self.update_info().cloned().filter(|_| !self.updates.is_downloading) else { return };
        match info.installer {
            Some(installer) => {
                self.updates.is_downloading = true;
                self.updates.progress = Some(UpdateProgress::Downloading(0));
                self.begin(Job::Download(installer));
            }
            None => self.open_url(info.release_url),
        }
    }

    pub(super) fn on_downloaded(&mut self, result: Result<PathBuf, Error>) {
        match result {
            Ok(file) => {
                self.updates.progress = Some(UpdateProgress::Installing);
                self.effects.push(Effect::RunInstaller(file));
            }
            Err(err) => self.update_failed(err.to_string()),
        }
    }

    /// The program closes only when the installer really runs: a virus scanner may have taken the file away.
    pub(super) fn on_installer_started(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.updates.quit_at = Some(self.now + QUIT_FOR_INSTALLER_MS),
            Err(message) => self.update_failed(message),
        }
    }

    fn update_failed(&mut self, message: String) {
        self.updates.is_downloading = false;
        self.updates.progress = Some(UpdateProgress::Failed(message));
    }
}

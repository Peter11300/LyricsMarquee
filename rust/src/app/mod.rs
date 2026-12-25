//! What the program does, without windows, threads or a clock: events come in, [`Effect`]s go out. The windows read
//! the state they show from here.

mod engine;
pub mod jobs;
pub mod lookup;
pub mod menu;
mod picking;
mod updates;
#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod picking_tests;
#[cfg(test)]
mod tests;

pub use engine::Engine;
pub use picking::{Fields, Row};
pub use updates::{CheckFeedback, UpdateProgress};

use crate::appearance::Appearance;
use crate::i18n;
use crate::lrc_file;
use crate::mv_sync::{EngineError, MvSync};
use crate::offsets::{get_offset, with_offset};
use crate::picks;
use crate::play_pause::Button;
use crate::settings::{DisplayMode, Lines, Position, Settings, Speed, VisualStyle};
use crate::shortcuts::{Command, Keys};
use crate::storage::{Storage, PICKED_LYRICS, SETTINGS, TRACK_OFFSETS};
use crate::timeline::player_position;
use crate::title_cleaner::strip_platform_suffix;
use crate::track_parser::{is_likely_non_music, manual_lock_released};
use crate::types::{Cancel, Error, Lyrics, SyncMap, Track};
use crate::update::{Installer, UpdateInfo};
use crate::user_file::Object;
use crate::word_lyrics::{fit::with_words, WordLyrics};
use serde_json::Value;
use std::path::PathBuf;

const LOOKUP_RETRY_MS: [f64; 3] = [20_000.0, 60_000.0, 180_000.0]; // a lyrics source was down: ask again after this long
const MAX_LENGTH_CORRECTIONS: u32 = 2; // per song: the "length" of a live stream never stops growing
const SAME_LENGTH_SEC: f64 = 12.0; // lyrics found without knowing the length are kept when they differ by no more
const RESTARTED_SEC: f64 = 2.0; // further back than what players tell is wrong by
const NOT_FOUND_NOTICE_MS: f64 = 4000.0; // how long "lyrics not found" stays up before the bar hides itself
const PAUSE_HIDE_MS: f64 = 1200.0; // avoids a flicker between two songs
const COPIED_MS: f64 = 3000.0; // how long the button says so
/// How long a [`Effect::Notice`] can be read.
pub const NOTICE_MS: f64 = 1800.0;

/// The name of every player that is not one of the well-known ones; also what the settings file calls them.
pub const SYSTEM_SOURCE: &str = "系統播放";
/// Every Mac program has these two; on Windows there is nothing like it.
const SETTINGS_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") { "⌘," } else { "" };
const QUIT_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") { "⌘Q" } else { "" };
/// What brings the helper programs on macOS, where the user has to do it.
pub const BREW_COMMAND: &str = "brew install yt-dlp media-control";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LyricsStatus {
    #[default]
    Idle,
    Searching,
    Synced,
    Plain,
    Instrumental,
    NotFound,
}

/// Why nothing is looked up for the song that is playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skipped {
    IgnoredSource,
    NonMusic,
    Hidden,
}

/// Work for a background thread; the answer comes back as the [`Event`] of the same name with the same `id`.
#[derive(Clone, Debug)]
pub enum Job {
    /// `picked`: chosen by the user, so nobody is asked.
    Lyrics { id: u64, cancel: Cancel, track: Track, convert: bool, bypass_cache: bool, captions: bool, picked: Option<Value> },
    Versions { id: u64, cancel: Cancel, track: Track },
    Import { id: u64, file: PathBuf },
    Words { id: u64, cancel: Cancel, track: Track, base: Option<Lyrics>, convert: bool, bypass_cache: bool },
    Sync { id: u64, cancel: Cancel, track: Track, lyrics: Lyrics, bypass_cache: bool },
    UpdateCheck { by: AskedBy },
    Download(Installer),
    EngineStatus,
    /// Also when there is one already, to see whether it is the newest.
    EngineInstall { even_beside_others: bool },
    /// In the player whose song is on the bar.
    Press(Button),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskedBy {
    Timer,
    SettingsWindow,
    Menu,
}

#[derive(Clone, Debug)]
pub enum Event {
    Track(Option<Track>),
    Fullscreen(bool),
    Lyrics { id: u64, result: Result<Option<Lyrics>, Error> },
    Versions { id: u64, result: Result<Vec<Value>, Error> },
    Imported { id: u64, result: Result<Value, lrc_file::Problem> },
    Words { id: u64, result: Result<Option<WordLyrics>, Error> },
    Sync { id: u64, result: Result<Option<SyncMap>, Error> },
    UpdateCheck { by: AskedBy, result: Result<UpdateInfo, Error> },
    /// 0 = install or open the page, 1 = release notes, 2 = later
    UpdateAnswer { id: u64, choice: u32 },
    Downloading(u32),
    Downloaded(Result<PathBuf, Error>),
    InstallerStarted(Result<(), String>),
    EngineReady(bool),
    EngineProgress(u32),
    /// True: there is another one now.
    EngineInstalled(Result<bool, EngineError>),
    EngineTrouble(Option<String>),
    /// False: the player did not do it.
    Pressed(Button, bool),
}

/// For whoever owns the windows.
#[derive(Clone, Debug)]
pub enum Effect {
    Start(Job),
    /// Size, place or mouse behaviour of the lyrics bar may have changed.
    Layout,
    /// Short confirmation on the lyrics bar for actions whose effect is otherwise invisible.
    Notice(String),
    OpenSettings { first_run: bool },
    OpenSearch,
    OpenUrl(String),
    SetAutoLaunch(bool),
    /// Into the clipboard.
    Copy(String),
    AskUpdate { id: u64, latest: String, can_install: bool },
    CloseUpdateQuestion,
    Message { is_warning: bool, title: String, message: String, detail: String },
    RunInstaller(PathBuf),
    Quit,
}

/// What the user can do from the menu, the settings window or a shortcut.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// In the player whose song is on the bar.
    Press(Button),
    OpenSettings,
    OpenSearch,
    ToggleVisible,
    ToggleDrag,
    ClearManual,
    Refetch,
    AdjustOffset(f64),
    ResetOffset,
    Set(Change),
    SmartHide(bool),
    AutoLaunch(bool),
    ToggleSource(String),
    InstallEngine,
    CopyBrewCommand,
    CheckUpdates(AskedBy),
    AskUpdate,
    InstallUpdate,
    OpenUrl(String),
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Language(&'static str),
    Lines(Lines),
    Mode(DisplayMode),
    Style(VisualStyle),
    Position(Position),
    FontSize(f64),
    Opacity(f64),
    Look(Appearance, f64),
    Speed(Speed),
    Traditional(bool),
    WordByWord(bool),
    TrackBadge(bool),
    NextLine(bool),
    HidePaused(bool),
    HideFullscreen(bool),
    AutoMvSync(bool),
    AutoUpdates(bool),
    Shortcut(Command, Option<Keys>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncStatus {
    #[default]
    None,
    Analyzing,
    Active,
}

/// A lookup in the background: only the answer with this number counts.
struct Running {
    id: u64,
    cancel: Cancel,
    bypass_cache: bool,
}

pub struct App {
    pub settings: Settings,
    storage: Storage,
    offsets: Object,
    /// The lyrics the user chose for single recordings.
    picks: Object,
    system_locale: String,
    now: f64,
    effects: Vec<Effect>,
    last_id: u64,

    current: Option<Track>,
    /// Lyrics the user looks at while nothing is playing, with what they are made of.
    manual: Option<Track>,
    preview: Option<Value>,
    /// Identity of the song that was playing at that time: its player is one to be ignored.
    manual_locked_key: String,
    current_key: String,
    /// The video `current_key` was looked up for. The next one can be the same song, with another intro and length.
    current_video: (String, String),
    skipped: Option<Skipped>,
    /// Video the user looked up by hand although it was skipped as not being music.
    forced_key: Option<String>,
    /// The one of `picks` that is shown.
    picked_key: Option<String>,
    /// Another number whenever something begins to play, also the same song or another version of it.
    play: u64,
    /// The `play` in which it was decided what `picked_key` is, also when that is `None`: it stays when the player leaves
    /// out the length for a moment.
    decided_in: Option<u64>,
    /// The `play` in which the user chose it. A length that changes after that is a corrected one, not another version.
    chosen_in: Option<u64>,

    status: LyricsStatus,
    lyrics: Option<Lyrics>,
    /// Another number whenever other lyrics are shown.
    lyrics_revision: u64,
    /// With the song as it was when the lookup started: the player may leave out the length now and then.
    lookup: Option<(Running, Track)>,
    /// Length of the song the running or last lookup was made with.
    lookup_length: Option<f64>,
    length_corrections: u32,
    lookup_retries: u32,
    retry_at: Option<(f64, Track)>,
    words: Option<(Running, Track)>,
    /// Looked up once the player says where it is in the song.
    words_need_timeline: bool,
    sync: Option<Running>,
    /// Analysed once the player says how long the video is.
    sync_needs_length: bool,
    sync_status: SyncStatus,
    sync_map: Option<SyncMap>,

    shown: bool,
    is_unlocked: bool,
    is_fullscreen: bool,
    not_found_until: Option<f64>,
    pause_hide_at: Option<f64>,
    /// The bar is only there to say something, until then.
    notice_until: Option<f64>,
    copied_until: Option<f64>,

    /// For each [`Command`]: false when another program already owns its shortcut.
    pub shortcuts_ok: [bool; 4],
    pub auto_launch: bool,
    /// macOS: whether media-control was found. `None` where it is not needed.
    pub media_control: Option<bool>,

    pub engine: Engine,
    updates: updates::Updates,
    /// `None` when the search window is closed.
    picking: Option<picking::Picking>,
    /// Another number for every song it is about.
    picking_serial: u64,
    picking_revision: u64,
    picking_message: (u64, String, bool),
    /// `picks` is on the disk as it is.
    are_picks_saved: bool,
}

impl App {
    pub fn new(mut storage: Storage, system_locale: &str, now: f64) -> Self {
        let settings = match storage.read(SETTINGS) {
            Some(stored) => Settings::read(stored),
            None => Settings::new(i18n::detect_language(system_locale)),
        };
        let offsets = storage.read(TRACK_OFFSETS).unwrap_or_default();
        Self {
            picks: storage.read(PICKED_LYRICS).unwrap_or_default(),
            settings, storage, offsets, now,
            system_locale: system_locale.into(),
            effects: Vec::new(),
            last_id: 0,
            current: None,
            manual: None,
            preview: None,
            manual_locked_key: String::new(),
            current_key: String::new(),
            current_video: Default::default(),
            skipped: None,
            forced_key: None,
            picked_key: None,
            play: 0,
            decided_in: None,
            chosen_in: None,
            status: LyricsStatus::Idle,
            lyrics: None,
            lyrics_revision: 0,
            lookup: None,
            lookup_length: None,
            length_corrections: 0,
            lookup_retries: 0,
            retry_at: None,
            words: None,
            words_need_timeline: false,
            sync: None,
            sync_needs_length: false,
            sync_status: SyncStatus::None,
            sync_map: None,
            shown: false,
            is_unlocked: false,
            is_fullscreen: false,
            not_found_until: None,
            pause_hide_at: None,
            notice_until: None,
            copied_until: None,
            shortcuts_ok: [true; 4],
            auto_launch: false,
            media_control: None,
            engine: Engine::default(),
            updates: updates::Updates::default(),
            picking: None,
            picking_serial: 0,
            picking_revision: 0,
            picking_message: Default::default(),
            are_picks_saved: true,
        }
    }

    /// Once, when the windows are ready.
    pub fn start(&mut self) {
        if !self.settings.has_seen_welcome {
            self.settings.has_seen_welcome = true;
            self.save_settings();
            self.effects.push(Effect::OpenSettings { first_run: true });
        }
        self.begin(Job::EngineStatus);
        self.schedule_update_checks();
        self.update_visibility();
    }

    /// What is to be done now, in this order.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    // ---- What the windows show ----

    pub fn lang(&self) -> &'static str {
        i18n::resolve_language(&self.settings.language, &self.system_locale)
    }
    pub fn t(&self, key: &str) -> String {
        i18n::text(self.lang(), key, &[])
    }
    pub fn tr(&self, key: &str, vars: &[(&str, &str)]) -> String {
        i18n::text(self.lang(), key, vars)
    }
    pub fn status(&self) -> LyricsStatus {
        match self.status {
            // Tried again by itself: that is no news until something is found
            LyricsStatus::Searching if self.lookup_retries > 0 => LyricsStatus::NotFound,
            status => status,
        }
    }
    /// No answer from the lyrics service (that is not the same as "it has none"); it is asked again.
    pub fn lookup_failed(&self) -> bool {
        self.retry_at.is_some()
    }
    pub fn lyrics(&self) -> Option<&Lyrics> {
        self.lyrics.as_ref()
    }
    pub fn lyrics_revision(&self) -> u64 {
        self.lyrics_revision
    }
    pub fn sync_map(&self) -> Option<&SyncMap> {
        self.sync_map.as_ref()
    }
    /// The command for Homebrew was copied a moment ago.
    pub fn has_copied(&self) -> bool {
        self.copied_until.is_some()
    }
    pub fn is_shown(&self) -> bool {
        self.shown
    }
    pub fn is_unlocked(&self) -> bool {
        self.is_unlocked
    }

    fn track(&self) -> Option<&Track> {
        self.manual.as_ref().or(self.current.as_ref())
    }

    /// The song as shown to the user: the names are corrected by the lyrics that were found.
    pub fn shown_track(&self) -> Option<Track> {
        let track = self.track()?.clone();
        Some(match self.lyrics.as_ref().and_then(|l| l.reading.clone()) {
            Some(reading) => Track { title: reading.title, artist: reading.artist, ..track },
            None => track,
        })
    }

    pub fn source_label(&self, source: &str) -> String {
        if source == SYSTEM_SOURCE { self.t("sourceSystem") } else { source.into() }
    }

    /// Seconds the user moved the lyrics of this song by.
    pub fn manual_offset(&self) -> f64 {
        self.track().map_or(self.settings.lyric_offset_sec, |track| get_offset(&self.offsets, track))
    }

    // ---- Time ----

    /// When `tick` has something to do next.
    pub fn next_deadline(&self) -> Option<f64> {
        let retry = self.retry_at.as_ref().map(|r| r.0);
        [self.not_found_until, self.pause_hide_at, self.notice_until, self.copied_until, retry, self.engine.next_check, self.updates.next_deadline()].into_iter().flatten().reduce(f64::min)
    }

    pub fn tick(&mut self, now: f64) {
        self.now = now;
        let due = |at: Option<f64>| at.is_some_and(|at| now >= at);
        if due(self.pause_hide_at) {
            self.pause_hide_at = None;
            let is_playing = self.track().is_some_and(|t| t.is_playing);
            if self.settings.hide_when_paused && !is_playing && !self.is_unlocked {
                self.shown = false;
            }
        }
        if due(self.not_found_until) {
            self.not_found_until = None;
            self.update_visibility();
        }
        if due(self.copied_until) {
            self.copied_until = None;
        }
        if due(self.notice_until) {
            self.notice_until = None;
            self.shown = false; // as it was before, unless there is a reason by now
            self.update_visibility();
        }
        if due(self.retry_at.as_ref().map(|r| r.0)) {
            if let Some((_, track)) = self.retry_at.take() {
                self.lookup_retries += 1;
                self.load_lyrics(&track, false);
            }
        }
        self.tick_engine();
        self.tick_updates();
    }

    // ---- Events ----

    pub fn handle(&mut self, event: Event, now: f64) {
        self.now = now;
        match event {
            Event::Track(track) => self.on_track(track),
            Event::Fullscreen(is) => {
                self.is_fullscreen = is;
                self.update_visibility();
            }
            Event::Lyrics { id, result } => self.on_lyrics(id, result),
            Event::Versions { id, result } => self.on_versions(id, result),
            Event::Imported { id, result } => self.on_imported(id, result),
            Event::Words { id, result } => self.on_words(id, result),
            Event::Sync { id, result } => self.on_sync(id, result),
            // Another song is noticed like one the player goes on to by itself
            Event::Pressed(_, true) => {}
            Event::Pressed(button, false) => self.notice(self.t(if button == Button::PlayPause { "playPauseFailed" } else { "skipFailed" })),
            Event::EngineReady(is_ready) => self.on_engine_ready(is_ready),
            Event::EngineProgress(percent) => self.engine.progress = Some(percent),
            Event::EngineInstalled(result) => self.on_engine_installed(result),
            Event::EngineTrouble(reason) => self.on_engine_trouble(reason),
            Event::UpdateCheck { by, result } => self.on_update_check(by, result),
            Event::UpdateAnswer { id, choice } => self.on_update_answer(id, choice),
            Event::Downloading(percent) => self.updates.progress = Some(UpdateProgress::Downloading(percent)),
            Event::Downloaded(result) => self.on_downloaded(result),
            Event::InstallerStarted(result) => self.on_installer_started(result),
        }
    }

    pub fn act(&mut self, action: Action, now: f64) {
        self.now = now;
        match action {
            Action::Press(button) => self.begin(Job::Press(button)),
            Action::OpenSettings => self.effects.push(Effect::OpenSettings { first_run: false }),
            Action::OpenSearch => self.open_search(),
            Action::ToggleVisible => self.toggle_visible(),
            Action::ToggleDrag => self.toggle_drag(),
            Action::ClearManual => self.clear_manual(),
            Action::Refetch => self.refetch(),
            Action::AdjustOffset(by) => self.set_offset(((self.manual_offset() + by) * 10.0).round() / 10.0),
            Action::ResetOffset => self.set_offset(0.0),
            Action::Set(change) => self.change(change),
            Action::SmartHide(on) => {
                self.settings.hide_when_not_found = on;
                self.settings.filter_non_music = on;
                self.save_settings();
                self.judge_again();
            }
            Action::AutoLaunch(on) => self.effects.push(Effect::SetAutoLaunch(on)),
            Action::ToggleSource(source) => {
                let ignored = &mut self.settings.ignored_sources;
                match ignored.iter().position(|s| *s == source) {
                    Some(at) => drop(ignored.remove(at)),
                    None => ignored.push(source),
                }
                self.save_settings();
                self.judge_again();
            }
            Action::InstallEngine => self.install_engine(),
            Action::CopyBrewCommand => {
                self.effects.push(Effect::Copy(BREW_COMMAND.into()));
                self.copied_until = Some(self.now + COPIED_MS);
            }
            Action::CheckUpdates(by) => self.check_updates(by),
            Action::AskUpdate => self.ask_update(),
            Action::InstallUpdate => self.install_update(),
            Action::OpenUrl(url) => self.open_url(url),
            Action::Quit => self.effects.push(Effect::Quit),
        }
    }

    /// The program closes: nothing in the background matters any more, but the user's data does.
    pub fn close(&mut self) {
        self.stop_lookup();
        self.cancel_sync();
        self.storage.save_what_is_left();
    }

    pub fn log(&self, tag: &str, err: &dyn std::fmt::Display) {
        self.storage.log(tag, err);
    }

    fn begin(&mut self, job: Job) {
        self.effects.push(Effect::Start(job));
    }

    fn open_url(&mut self, url: String) {
        if url.starts_with("https://") {
            self.effects.push(Effect::OpenUrl(url));
        }
    }

    fn new_run(&mut self, bypass_cache: bool) -> Running {
        self.last_id += 1;
        Running { id: self.last_id, cancel: Cancel::new(), bypass_cache }
    }

    // ---- Settings ----

    fn save_settings(&mut self) {
        self.storage.save(SETTINGS, self.settings.to_object());
    }

    fn change(&mut self, change: Change) {
        let s = &mut self.settings;
        match change.clone() {
            Change::Language(code) => s.language = code.into(),
            Change::Lines(lines) => s.visible_lines = lines,
            Change::Mode(mode) => s.display_mode = mode,
            Change::Style(style) => s.visual_style = style,
            Change::Position(position) => s.position = position,
            Change::FontSize(size) => s.font_size = size,
            Change::Opacity(opacity) => s.opacity = opacity,
            Change::Look(look, opacity) => (s.appearance, s.opacity) = (look, opacity),
            Change::Speed(speed) => s.marquee_speed = speed,
            Change::Traditional(on) => s.convert_traditional = on,
            Change::WordByWord(on) => s.word_by_word = on,
            Change::TrackBadge(on) => s.show_track_badge = on,
            Change::NextLine(on) => s.show_next_line = on,
            Change::HidePaused(on) => s.hide_when_paused = on,
            Change::HideFullscreen(on) => s.hide_when_fullscreen = on,
            Change::AutoMvSync(on) => s.auto_mv_sync = on,
            Change::AutoUpdates(on) => s.auto_check_updates = on,
            Change::Shortcut(command, keys) => {
                s.shortcuts.set(command, keys);
                self.shortcuts_ok[command as usize] = true; // until the system says otherwise
            }
        }
        self.save_settings();
        match change {
            Change::Style(_) | Change::Position(_) | Change::FontSize(_) | Change::TrackBadge(_) => self.effects.push(Effect::Layout),
            Change::Lines(_) => {
                self.effects.push(Effect::Layout);
                self.upgrade_shown_to_words();
            }
            Change::Mode(_) | Change::WordByWord(_) => self.upgrade_shown_to_words(),
            Change::Traditional(_) => {
                // What was skipped stays so, but not what was searched for by hand meanwhile
                if let Some(track) = self.track().cloned().filter(|_| self.manual.is_some() || self.skipped.is_none()) {
                    self.load_lyrics(&track, false);
                }
            }
            Change::HidePaused(_) | Change::HideFullscreen(_) => self.update_visibility(),
            Change::AutoMvSync(true) => {
                self.schedule_engine_check();
                self.sync_again(false);
                self.ask_video_again();
            }
            Change::AutoMvSync(false) => {
                self.schedule_engine_check();
                self.cancel_sync();
            }
            Change::AutoUpdates(_) => self.schedule_update_checks(),
            // The windows listen for whatever shortcuts are in the settings
            Change::Shortcut(..) | Change::Language(_) | Change::Opacity(_) | Change::Look(..) | Change::Speed(_) | Change::NextLine(_) => {}
        }
    }

    /// The bar was dragged somewhere.
    pub fn moved(&mut self, x: f64, y: f64) {
        if self.is_unlocked {
            self.settings.position = Position::Custom;
            self.settings.custom_bounds = Some((x, y));
            self.save_settings();
        }
    }

    /// Side handles are only offered for the floating bar: the full-width style and full-screen lyrics have a fixed width.
    pub fn can_resize(&self) -> bool {
        self.is_unlocked && self.settings.visual_style != VisualStyle::FullWidthBar && self.settings.visible_lines != Lines::Fullscreen
    }

    /// A side handle was pulled; the bar is now at `x`, `y`. `None` = back to the automatic width.
    pub fn resized(&mut self, width: Option<f64>, x: f64, y: f64) {
        if !self.can_resize() {
            return;
        }
        self.settings.custom_width = width;
        if width.is_some() && self.settings.position == Position::Custom {
            self.settings.custom_bounds = Some((x, y));
        }
        self.save_settings();
        self.effects.push(Effect::Layout);
    }

    fn set_offset(&mut self, sec: f64) {
        match self.track().cloned() {
            Some(track) => {
                self.offsets = with_offset(&self.offsets, &track, sec);
                self.storage.save(TRACK_OFFSETS, self.offsets.clone());
            }
            None => {
                self.settings.lyric_offset_sec = sec;
                self.save_settings();
            }
        }
        let text = if sec == 0.0 {
            self.t("offsetZero")
        } else {
            self.tr(if sec > 0.0 { "offsetEarlier" } else { "offsetLater" }, &[("sec", &format!("{:.1}", sec.abs()))])
        };
        self.notice(text);
    }

    fn toggle_drag(&mut self) {
        self.is_unlocked = !self.is_unlocked;
        if self.is_unlocked && !self.settings.is_visible {
            self.settings.is_visible = true;
            self.save_settings();
        }
        self.update_visibility();
        self.effects.push(Effect::Layout);
    }

    // ---- Is the bar on the screen? ----

    /// On the lyrics bar, which comes back for it when it was only out of the way.
    fn notice(&mut self, text: String) {
        let until = self.now + NOTICE_MS;
        if !self.shown || self.notice_until.is_some() {
            self.notice_until = Some(until);
            self.update_visibility();
        }
        // About to go away by itself: not before this could be read
        for at in [&mut self.not_found_until, &mut self.pause_hide_at].into_iter().flatten() {
            *at = at.max(until);
        }
        self.effects.push(Effect::Notice(text));
    }

    fn update_visibility(&mut self) {
        let is_playing = self.track().is_some_and(|t| t.is_playing);
        let s = &self.settings;
        let shown = if !s.is_visible {
            false
        } else if self.is_unlocked {
            true // it has to be there to be dragged
        } else if s.hide_when_fullscreen && self.is_fullscreen {
            false
        } else if self.notice_until.is_some() {
            true
        } else if self.manual.is_none() && matches!(self.skipped, Some(Skipped::IgnoredSource | Skipped::NonMusic)) {
            false
        } else if s.hide_when_paused && !is_playing {
            if self.shown && self.pause_hide_at.is_none() {
                self.pause_hide_at = Some(self.now + PAUSE_HIDE_MS);
            }
            return;
        } else if s.hide_when_not_found && self.manual.is_none() {
            match self.status {
                // Tell the user once that nothing was found, then get out of the way
                LyricsStatus::NotFound => self.not_found_until.is_some_and(|until| self.now < until),
                LyricsStatus::Idle => false,
                // Stay hidden while searching, so watching a new video never flashes the bar
                LyricsStatus::Searching if !self.shown => return,
                _ => true,
            }
        } else {
            true
        };
        self.pause_hide_at = None;
        self.shown = shown;
    }

    fn toggle_visible(&mut self) {
        self.settings.is_visible = !self.settings.is_visible;
        self.save_settings();
        if self.manual.is_none() && self.current.is_some() {
            if !self.settings.is_visible {
                let is_waiting = self.status == LyricsStatus::Searching || self.retry_at.is_some();
                self.stop_lookup();
                if is_waiting {
                    self.current_key.clear();
                    self.show_lyrics(LyricsStatus::Idle, None);
                    self.skipped = Some(Skipped::Hidden);
                }
            } else if self.skipped == Some(Skipped::Hidden) {
                return self.judge_again();
            }
        }
        // A manual search goes on in the background: nothing would start it again after showing the bar
        self.update_visibility();
        if self.settings.is_visible {
            self.upgrade_shown_to_words(); // hiding the bar cancelled it
        }
    }

    // ---- Which song ----

    fn is_source_ignored(&self, source: &str) -> bool {
        let base = source_name(source);
        self.settings.ignored_sources.iter().any(|s| s == source || s == base)
    }

    /// The filters have changed: treat the song that is playing as a new one.
    fn judge_again(&mut self) {
        self.current_key.clear();
        self.skipped = None;
        match (&self.manual, self.current.clone()) {
            (None, Some(track)) => self.on_track(Some(track)),
            _ => self.update_visibility(),
        }
    }

    fn skip(&mut self, why: Skipped, key: String) {
        self.stop_lookup();
        self.cancel_sync();
        self.current_key = key;
        self.picked_key = None;
        self.decided_in = None;
        self.skipped = Some(why);
        self.show_lyrics(LyricsStatus::Idle, None);
        self.update_visibility();
    }

    fn on_track(&mut self, track: Option<Track>) {
        let before = std::mem::replace(&mut self.current, track.clone());
        if !before.zip(track.clone()).is_some_and(|(before, now)| goes_on(&before, &now, self.now)) {
            self.play += 1;
        }
        let key = identity(track.as_ref());
        if self.manual.is_some() {
            // Manual lyrics stay for the song they were searched for; the next song is detected automatically again
            if !manual_lock_released(&self.manual_locked_key, &key) {
                return;
            }
            self.manual = None;
            self.preview = None;
            self.current_key.clear();
        }
        let Some(track) = track else {
            self.stop_lookup();
            self.cancel_sync();
            self.current_key.clear();
            self.picked_key = None;
            self.skipped = None;
            self.show_lyrics(LyricsStatus::Idle, None);
            return self.update_visibility();
        };

        if self.is_source_ignored(&track.source) {
            return self.skip(Skipped::IgnoredSource, key);
        }
        // Saves requests and does not cover the subtitles of long videos
        if self.forced_key.as_ref() != Some(&key) {
            self.forced_key = None;
        }
        let is_new = key != self.current_key || self.skipped.is_some();
        if is_new {
            self.decided_in = None;
        }
        let pick = self.pick_of(&track);
        if self.settings.filter_non_music && self.forced_key.is_none() && pick.is_none() {
            let or = |raw: &str, clean: &str| if raw.is_empty() { clean.to_string() } else { raw.to_string() };
            if is_likely_non_music(&or(&track.raw_title, &track.title), &or(&track.raw_artist, &track.artist), track.duration, &track.source) {
                return self.skip(Skipped::NonMusic, key);
            }
        }
        // Nothing is looked up while the user has hidden the bar
        if !self.settings.is_visible {
            if key != self.current_key || self.skipped != Some(Skipped::Hidden) {
                self.skip(Skipped::Hidden, String::new());
            }
            return;
        }

        let is_other_video = self.current_video != video_of(&track);
        self.skipped = None;
        let length = track.duration.filter(|d| *d > 0.0);
        let is_same_length = |other: Option<f64>| matches!((other, length), (Some(a), Some(b)) if (a - b).abs() <= SAME_LENGTH_SEC);
        // Chosen while the length was missing or wrong
        let is_corrected = pick.is_some() && length.is_some() && picks::find(&self.picks, &track).is_none();
        let pick = if is_corrected { self.move_pick(&track) } else { pick };
        let is_other_pick = pick != self.picked_key;
        let is_picked = pick.is_some() || self.picked_key.is_some();
        if (is_new || is_other_pick) && pick.as_ref().is_some_and(|key| picks::is_without_length(key)) {
            self.chosen_in = Some(self.play); // and goes with the length when that comes
        }
        (self.picked_key, self.decided_in) = (pick, Some(self.play));
        if is_new || is_other_video {
            self.current_key = key;
            self.current_video = video_of(&track);
            self.lookup_retries = 0;
            self.length_corrections = 0;
            // The lyrics stay when they fit the next video as well. Its intro is another one in any case, and captions are
            // timed by their own video alone.
            let fits = self.lyrics.as_ref().is_some_and(|l| !l.from_youtube_cc && (length.is_none() || is_same_length(l.duration)));
            if !is_new && !is_picked && self.status == LyricsStatus::Synced && fits {
                self.lookup_length = length.or(self.lookup_length);
                self.resolve_sync(&track, false);
                self.update_visibility();
            } else {
                self.load_lyrics(&track, false);
            }
        } else if is_other_pick || (is_picked && length.is_some() && self.lookup.is_some() && self.lookup_length.is_none()) {
            // What the user chose is for one recording. This is another one with the same name, or its length comes now
            self.load_lyrics(&track, false);
        } else if !is_picked && length.is_some() && self.length_corrections < MAX_LENGTH_CORRECTIONS && !is_same_length(self.lookup_length) {
            // Browsers may report the length a moment after the title, or that of the previous video first. It decides
            // which recording fits and whether the video needs MV sync, so what was found without it is checked now.
            self.length_corrections += 1;
            let found = self.lyrics.as_ref().filter(|l| self.status == LyricsStatus::Synced && is_same_length(l.duration));
            if found.is_some() {
                self.lookup_length = length;
                self.resolve_sync(&track, false);
                self.update_visibility();
            } else {
                self.load_lyrics(&track, false);
            }
        } else {
            self.update_visibility();
        }
        if self.words_need_timeline && track.has_accurate_timestamp {
            self.upgrade_to_words(&track, false);
        }
        if self.sync_needs_length && has_length(&track) {
            self.resolve_sync(&track, false);
        }
    }

    /// Also works for a song that was skipped as not being music.
    fn refetch(&mut self) {
        let Some(track) = self.track().cloned() else { return };
        self.skipped = None;
        self.lookup_retries = 0; // asked by the user, who is told the outcome
        self.current_key = identity(Some(&track));
        self.current_video = video_of(&track);
        if self.manual.is_none() {
            self.forced_key = Some(self.current_key.clone());
            self.picked_key = self.pick_of(&track);
        }
        self.load_lyrics(&track, true);
        if self.picked_key.is_some() {
            self.notice(self.t("pickStays")); // the button would seem to do nothing
        }
    }

    // ---- Lyrics ----

    fn show_lyrics(&mut self, status: LyricsStatus, lyrics: Option<Lyrics>) {
        if self.status != status || self.lyrics != lyrics {
            self.lyrics_revision += 1;
        }
        self.status = status;
        self.lyrics = lyrics;
    }

    /// Stops the running lookup and everything that would still act on it later.
    fn stop_lookup(&mut self) {
        if let Some((run, _)) = self.lookup.take() {
            run.cancel.cancel();
        }
        self.cancel_words();
        self.not_found_until = None;
        self.retry_at = None;
    }

    fn load_lyrics(&mut self, track: &Track, bypass_cache: bool) {
        self.stop_lookup();
        self.cancel_sync();
        self.lookup_length = track.duration.filter(|d| *d > 0.0);
        self.show_lyrics(LyricsStatus::Searching, None);
        self.update_visibility();
        let picked = self.shown_pick().cloned();
        let run = self.new_run(bypass_cache);
        let (id, cancel) = (run.id, run.cancel.clone());
        self.lookup = Some((run, track.clone()));
        let captions = self.settings.auto_mv_sync && self.manual.is_none();
        self.begin(Job::Lyrics { id, cancel, track: track.clone(), convert: self.settings.convert_traditional, bypass_cache, captions, picked });
    }

    fn on_lyrics(&mut self, id: u64, result: Result<Option<Lyrics>, Error>) {
        // Another song took over: this answer must not touch its lyrics
        let Some((Running { bypass_cache, .. }, track)) = self.lookup.take_if(|(run, _)| run.id == id) else { return };
        if result == Err(Error::Unavailable) {
            self.retry_at = LOOKUP_RETRY_MS.get(self.lookup_retries as usize).map(|delay| (self.now + delay, track.clone()));
        }
        let found = result.unwrap_or(None);
        let status = match &found {
            Some(l) if l.has_synced() => LyricsStatus::Synced,
            Some(l) if l.has_plain() => LyricsStatus::Plain,
            Some(l) if l.instrumental => LyricsStatus::Instrumental,
            _ => LyricsStatus::NotFound,
        };
        self.show_lyrics(status, found.filter(|_| status != LyricsStatus::NotFound));
        if status == LyricsStatus::NotFound && self.lookup_retries == 0 {
            self.not_found_until = Some(self.now + NOT_FOUND_NOTICE_MS); // not again for every retry
        }
        self.update_visibility();
        if status == LyricsStatus::Synced {
            self.resolve_sync(&track, bypass_cache);
        }
        self.upgrade_to_words(&track, bypass_cache);
    }

    fn cancel_words(&mut self) {
        if let Some((run, _)) = self.words.take() {
            run.cancel.cancel();
        }
        self.words_need_timeline = false;
    }

    /// Lyrics are on screen already. Replaces line lyrics by word-by-word ones when there are any and they can be
    /// shown, and plain lyrics in any case: the words bring the timing that was missing.
    fn upgrade_to_words(&mut self, track: &Track, bypass_cache: bool) {
        self.cancel_words();
        let is_plain = self.status == LyricsStatus::Plain;
        let s = &self.settings;
        if !is_plain && (self.status != LyricsStatus::Synced || !s.word_by_word || s.display_mode != DisplayMode::Synced) {
            return;
        }
        let Some(base) = self.lyrics.clone() else { return };
        // The captions of a video are timed by the video itself, words of the song would not fit. And to a text without
        // times that the user chose nothing shows which words would.
        if base.has_word_timing || base.from_youtube_cc || (base.is_picked && is_plain) {
            return;
        }
        if !track.has_accurate_timestamp {
            self.words_need_timeline = true;
            return;
        }
        let run = self.new_run(bypass_cache);
        let (id, cancel) = (run.id, run.cancel.clone());
        let mut track = track.clone();
        if let Some(found) = base.reading.as_ref().filter(|_| MvSync::is_without_singer(&track)) {
            track = Track { artist: found.artist.clone(), title: found.title.clone(), ..track };
        }
        self.words = Some((run, track.clone()));
        self.begin(Job::Words { id, cancel, track, base: (!is_plain).then_some(base), convert: self.settings.convert_traditional, bypass_cache });
    }

    fn upgrade_shown_to_words(&mut self) {
        if let Some(track) = self.track().cloned() {
            self.upgrade_to_words(&track, false);
        }
    }

    fn on_words(&mut self, id: u64, result: Result<Option<WordLyrics>, Error>) {
        let Some((Running { bypass_cache, .. }, track)) = self.words.take_if(|(run, _)| run.id == id) else { return };
        let words = match result {
            Ok(Some(words)) => words,
            Ok(None) | Err(Error::Unavailable | Error::Cancelled) => return,
            // What is on screen stays
            Err(err) => return self.log("wordLyrics", &err),
        };
        let was_plain = self.status == LyricsStatus::Plain;
        let Some(base) = self.lyrics.clone() else { return };
        let mut synced_lines = words.lines;
        if base.is_picked {
            let credit = synced_lines.pop_if(|last| words.credit.as_ref().is_some_and(|credit| credit.text == last.text));
            synced_lines = with_words(&base.synced_lines, &synced_lines);
            if synced_lines == base.synced_lines {
                return; // they are for other lines than those the user chose
            }
            synced_lines.extend(credit);
        }
        self.show_lyrics(LyricsStatus::Synced, Some(Lyrics { synced_lines, word_credit: words.credit, has_word_timing: true, ..base }));
        if was_plain {
            self.resolve_sync(&track, bypass_cache);
        }
    }

    // ---- Matching the lyrics to a music video ----

    pub fn sync_status(&self) -> SyncStatus {
        self.sync_status
    }

    fn cancel_sync(&mut self) {
        if let Some(run) = self.sync.take() {
            run.cancel.cancel();
        }
        self.sync_needs_length = false;
        self.sync_status = SyncStatus::None;
        self.sync_map = None;
    }

    fn resolve_sync(&mut self, track: &Track, bypass_cache: bool) {
        self.cancel_sync();
        let Some(lyrics) = self.lyrics.clone() else { return };
        // The captions of the video itself are already on its timeline
        if !self.settings.auto_mv_sync || self.manual.is_some() || lyrics.from_youtube_cc {
            return;
        }
        self.sync_needs_length = !has_length(track);
        if !MvSync::should_analyze(track, &lyrics) {
            return;
        }
        let run = self.new_run(bypass_cache);
        let (id, cancel) = (run.id, run.cancel.clone());
        self.sync = Some(run);
        self.sync_status = SyncStatus::Analyzing;
        self.begin(Job::Sync { id, cancel, track: track.clone(), lyrics, bypass_cache });
    }

    /// There is another yt-dlp than the one this song was looked up with.
    fn ask_engine_again(&mut self, by_user: bool) {
        // Lyrics that fit the video already must not jump
        if self.sync_map.is_none() && (by_user || self.sync_status == SyncStatus::None) {
            self.sync_again(by_user);
        }
        if self.status == LyricsStatus::NotFound {
            self.lookup_retries = if by_user { 0 } else { self.lookup_retries.max(1) }; // only whoever asked is told again
        }
        self.ask_video_again();
    }

    fn sync_again(&mut self, bypass_cache: bool) {
        if let (LyricsStatus::Synced, Some(track)) = (self.status, self.current.clone()) {
            self.resolve_sync(&track, bypass_cache);
        }
    }

    /// The subtitles and the description of the video can be read only now. A lookup that is still going on may have
    /// tried it already.
    fn ask_video_again(&mut self) {
        let is_missing = matches!(self.status, LyricsStatus::NotFound | LyricsStatus::Searching);
        if !is_missing || !self.settings.auto_mv_sync || !self.settings.is_visible || self.manual.is_some() {
            return;
        }
        if let Some(track) = self.current.clone() {
            self.load_lyrics(&track, false);
        }
    }

    fn on_sync(&mut self, id: u64, result: Result<Option<SyncMap>, Error>) {
        if self.sync.take_if(|run| run.id == id).is_none() {
            return;
        }
        self.sync_map = result.unwrap_or(None);
        self.sync_status = if self.sync_map.is_some() { SyncStatus::Active } else { SyncStatus::None };
    }
}

/// "Edge (YouTube)" -> "Edge"
fn source_name(source: &str) -> &str {
    match source.trim_end().strip_suffix(')').and_then(|rest| rest.rsplit_once('(')) {
        Some((name, inside)) if !inside.contains(')') => name.trim(),
        _ => source.trim(),
    }
}

/// Title and channel as the player tells them, without what a browser adds and changes.
fn video_of(track: &Track) -> (String, String) {
    (strip_platform_suffix(&track.raw_title), track.raw_artist.clone())
}

/// The same recording plays on. Versions of a song may have the same names, but the next one starts at the beginning.
fn goes_on(before: &Track, now: &Track, at: f64) -> bool {
    let is_restarted = player_position(before, at).zip(player_position(now, at)).map(|(before, now)| now + RESTARTED_SEC < before);
    picks::is_same_song(before, now) && !is_restarted.unwrap_or(!picks::is_same_recording(before, now))
}

fn has_length(track: &Track) -> bool {
    track.has_accurate_timestamp && track.duration.is_some_and(|d| d > 0.0)
}

fn identity(track: Option<&Track>) -> String {
    track.map_or(String::new(), |t| format!("{}::{}", t.artist.to_lowercase(), t.title.to_lowercase()))
}

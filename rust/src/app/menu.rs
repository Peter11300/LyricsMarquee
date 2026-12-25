//! The menu of the tray icon, as data. It is made anew every time it is opened.

use super::{source_name, Action, App, AskedBy, Change, LyricsStatus, Skipped, SyncStatus, QUIT_SHORTCUT_LABEL, SETTINGS_SHORTCUT_LABEL, SYSTEM_SOURCE};
use crate::i18n::LANGUAGES;
use crate::settings::{DisplayMode, Lines, Position, Speed, VisualStyle};
use crate::shortcuts::{Command, Keys};
use crate::update::CURRENT_VERSION;

#[cfg(not(target_os = "macos"))]
const SOURCES: &[&str] = &["Spotify", "Edge", "Chrome", "Firefox", "VLC", "Apple Music", SYSTEM_SOURCE];
#[cfg(target_os = "macos")]
const SOURCES: &[&str] = &["Spotify", "Apple Music", "Safari", "Chrome", "Edge", "Arc", "Brave", "Firefox", "VLC", SYSTEM_SOURCE];
const MEDIA_CONTROL_PAGE: &str = "https://github.com/ungive/media-control";

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    None,
    /// One of several, all others off.
    Radio(bool),
    Check(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Separator,
    /// `shortcut` is what to press, "" = nothing.
    Entry { text: String, shortcut: String, mark: Mark, is_enabled: bool, action: Action },
    Label(String),
    Submenu { text: String, items: Vec<Item> },
}

impl Item {
    fn with_shortcut(mut self, label: impl Into<String>) -> Self {
        if let Item::Entry { shortcut, .. } = &mut self {
            *shortcut = label.into();
        }
        self
    }
}

/// Menus of a Mac have pictures in front of all entries of a group or of none, and the words are enough here.
fn without_picture(text: &str) -> &str {
    text.trim_start_matches(|c: char| !c.is_alphanumeric())
}

fn entry(text: String, action: Action) -> Item {
    entry_if(true, text, action)
}

fn entry_if(is_enabled: bool, text: String, action: Action) -> Item {
    let text = if cfg!(target_os = "macos") { without_picture(&text).to_string() } else { text };
    Item::Entry { text, shortcut: String::new(), mark: Mark::None, is_enabled, action }
}

fn check(text: String, is_on: bool, action: Action) -> Item {
    Item::Entry { text, shortcut: String::new(), mark: Mark::Check(is_on), is_enabled: true, action }
}

impl App {
    pub fn tooltip(&self) -> String {
        self.t(if self.settings.is_visible { "trayTooltip" } else { "trayTooltipHidden" })
    }

    fn status_label(&self) -> String {
        let Some(track) = self.shown_track() else { return self.t("waitingTrack") };
        let name = if track.artist.is_empty() { track.title } else { format!("{} — {}", track.title, track.artist) };
        if name.chars().count() > 34 {
            format!("♪ {}…", name.chars().take(33).collect::<String>())
        } else {
            format!("♪ {name}")
        }
    }

    fn lyrics_label(&self) -> String {
        let source = match self.track() {
            Some(track) => self.tr("sourcePrefix", &[("source", &self.source_label(&track.source))]),
            None => self.t("supportedSources"),
        };
        let skipped = self.skipped.filter(|_| self.manual.is_none()).map(|why| match why {
            Skipped::IgnoredSource => "statusIgnoredSource",
            Skipped::NonMusic => "statusNonMusic",
            Skipped::Hidden => "statusHiddenPaused",
        });
        let key = skipped.or(match self.status {
            LyricsStatus::Idle => None,
            LyricsStatus::Searching => Some("statusSearching"),
            LyricsStatus::Synced => Some("statusSynced"),
            LyricsStatus::Plain if self.lyrics.as_ref().is_some_and(|l| l.from_description) => Some("statusDescription"),
            LyricsStatus::Plain => Some("statusPlain"),
            LyricsStatus::Instrumental => Some("statusInstrumental"),
            LyricsStatus::NotFound => Some("statusNotFound"),
        });
        let Some(key) = key else { return source };
        let sync = match (self.sync_status, &self.sync_map) {
            (SyncStatus::Analyzing, _) => self.t("mvSyncAnalyzing"),
            (SyncStatus::Active, Some(map)) => match map.method.as_str() {
                "sponsorblock" => self.t("mvSyncSponsorBlock"),
                "youtube-cc" => self.t("mvSyncCC"),
                _ if map.has_mid_cut => self.t("mvSyncAudioMid"),
                _ => self.t("mvSyncAudio"),
            },
            _ => String::new(),
        };
        let picked = if self.picked_key.is_some() && key != "statusSearching" { self.t("statusPicked") } else { String::new() };
        format!("{source} ｜ {}{picked}{}", self.t(key), if key == "statusSynced" { sync } else { String::new() })
    }

    fn command_key(command: Command) -> &'static str {
        match command {
            Command::Visible => "shortcutVisible",
            Command::PlayPause => "trayPlayPause",
            Command::Previous => "trayPrevious",
            Command::Next => "trayNext",
        }
    }

    pub fn command_name(&self, command: Command) -> String {
        without_picture(&self.t(Self::command_key(command))).into()
    }

    /// What to press for it. "" when there is nothing, or another program has taken it.
    pub fn shortcut(&self, command: Command) -> String {
        self.settings.shortcuts.get(command).filter(|_| self.shortcuts_ok[command as usize]).map_or(String::new(), Keys::label)
    }

    /// What the settings window says about shortcuts another program has taken.
    pub fn taken_shortcuts(&self) -> Vec<String> {
        let taken = Command::ALL.into_iter().filter(|c| !self.shortcuts_ok[*c as usize]);
        taken.filter_map(|c| Some(self.tr("shortcutTaken", &[("shortcut", &self.settings.shortcuts.get(c)?.label()), ("command", &self.command_name(c))]))).collect()
    }

    /// One entry for each choice, the current one marked.
    fn choices<T: PartialEq>(&self, current: T, options: impl IntoIterator<Item = (T, &'static str)>, change: impl Fn(T) -> Change) -> Vec<Item> {
        options.into_iter().map(|(value, key)| {
            Item::Entry { text: self.t(key), shortcut: String::new(), mark: Mark::Radio(value == current), is_enabled: true, action: Action::Set(change(value)) }
        }).collect()
    }

    pub fn menu(&self) -> Vec<Item> {
        let s = &self.settings;
        let mut menu = vec![Item::Label(self.status_label()), Item::Label(self.lyrics_label())];
        if let Some(credit) = self.lyrics.as_ref().and_then(|l| l.word_credit.as_ref()) {
            let items = vec![
                entry(self.t("creditOpenSong"), Action::OpenUrl(credit.url.clone())),
                entry_if(!credit.submitter_url.is_empty(), self.t("creditOpenSubmitter"), Action::OpenUrl(credit.submitter_url.clone())),
            ];
            menu.push(Item::Submenu { text: credit.text.clone(), items });
        }
        if let Some(info) = self.update_info() {
            menu.push(entry(self.tr("trayUpdateAvailable", &[("version", &info.latest_version)]), Action::AskUpdate));
        }
        let show_or_hide = if s.is_visible { "trayHideOverlay" } else { "trayShowOverlay" };
        let button = |command| entry_if(self.current.is_some(), self.t(Self::command_key(command)), command.action()).with_shortcut(self.shortcut(command));
        menu.extend([
            Item::Separator,
            button(Command::PlayPause),
            button(Command::Previous),
            button(Command::Next),
            entry(self.t("trayOpenControlCenter"), Action::OpenSettings).with_shortcut(SETTINGS_SHORTCUT_LABEL),
            entry(self.t(show_or_hide), Action::ToggleVisible).with_shortcut(self.shortcut(Command::Visible)),
            entry(self.t(if self.is_unlocked { "trayLockDrag" } else { "trayUnlockDrag" }), Action::ToggleDrag),
            Item::Separator,
            entry(self.t("trayManualSearch"), Action::OpenSearch),
        ]);
        if self.manual.is_some() || self.picked_key.is_some() {
            menu.push(entry(self.t("trayClearManual"), Action::ClearManual));
        }
        let offset = self.manual_offset();
        let sign = if offset > 0.0 { "+" } else { "" };
        menu.extend([
            entry_if(self.track().is_some(), self.t("trayRefetch"), Action::Refetch),
            Item::Submenu {
                text: self.tr("trayOffset", &[("offset", &format!("{sign}{offset:.1}s"))]),
                items: vec![
                    entry(self.t("offsetPlus05"), Action::AdjustOffset(0.5)),
                    entry(self.t("offsetPlus10"), Action::AdjustOffset(1.0)),
                    entry(self.t("offsetMinus05"), Action::AdjustOffset(-0.5)),
                    entry(self.t("offsetMinus10"), Action::AdjustOffset(-1.0)),
                    Item::Separator,
                    entry(self.t("offsetReset"), Action::ResetOffset),
                ],
            },
            Item::Separator,
            Item::Submenu { text: self.t("trayMore"), items: self.more_menu() },
        ]);
        if let Some(is_there) = self.media_control {
            let text = self.t(if is_there { "macMediaControlOk" } else { "macMediaControlHint" });
            menu.extend([Item::Separator, entry_if(!is_there, text, Action::OpenUrl(MEDIA_CONTROL_PAGE.into()))]);
        }
        menu.extend([
            Item::Separator,
            entry(self.tr("trayCheckUpdate", &[("version", CURRENT_VERSION)]), Action::CheckUpdates(AskedBy::Menu)),
            entry(self.t("trayQuit"), Action::Quit).with_shortcut(QUIT_SHORTCUT_LABEL),
        ]);
        menu
    }

    fn more_menu(&self) -> Vec<Item> {
        let s = &self.settings;
        let line_keys = ["lineOpt1", "lineOpt2", "lineOpt3", "lineOpt5", "lineOpt7", "lineOpt11"];
        let mut lines = self.choices(s.visible_lines, Lines::COUNTS.map(Lines::Count).into_iter().zip(line_keys), Change::Lines);
        lines.push(Item::Separator);
        lines.extend(self.choices(s.visible_lines, [(Lines::Fullscreen, "lineOptFullscreen")], Change::Lines));
        let lines_now = match s.visible_lines {
            Lines::Fullscreen => self.t("linesFullscreenShort"),
            Lines::Count(n) => self.tr("linesCountShort", &[("n", &n.to_string())]),
        };
        let mut positions = self.choices(s.position, [(Position::Bottom, "posBottom"), (Position::Center, "posCenter"), (Position::Top, "posTop"), (Position::Custom, "posCustom")], Change::Position);
        if let Some(Item::Entry { is_enabled, .. }) = positions.last_mut() {
            *is_enabled = s.custom_bounds.is_some();
        }
        let sizes = [(17.0, "fontSmall"), (21.0, "fontMedium"), (26.0, "fontLarge"), (32.0, "fontXLarge"), (40.0, "fontHuge")];
        let language = |code, text| Item::Entry { text, shortcut: String::new(), mark: Mark::Radio(s.language == code), is_enabled: true, action: Action::Set(Change::Language(code)) };
        let mut languages = vec![language("auto", self.t("langAuto")), Item::Separator];
        languages.extend(LANGUAGES.map(|(code, name)| language(code, name.into())));

        let submenu = |key: &str, items| Item::Submenu { text: self.t(key), items };
        vec![
            Item::Submenu { text: self.tr("trayVisibleLines", &[("value", &lines_now)]), items: lines },
            submenu("trayDisplayMode", self.choices(s.display_mode, [(DisplayMode::Synced, "modeSynced"), (DisplayMode::Ticker, "modeTicker")], Change::Mode)),
            submenu("trayVisualStyle", self.choices(s.visual_style, [(VisualStyle::FrostedPill, "styleFrosted"), (VisualStyle::FullWidthBar, "styleFullWidth"), (VisualStyle::TransparentText, "styleTransparent")], Change::Style)),
            submenu("trayPosition", positions),
            submenu("trayFontSize", self.choices(s.font_size, sizes, Change::FontSize)),
            submenu("trayOpacity", self.choices(s.opacity, [(0.55, "opacityLight"), (0.84, "opacityMedium"), (0.95, "opacityHigh")], Change::Opacity)),
            submenu("traySpeed", self.choices(s.marquee_speed, [(Speed::Slow, "speedSlow"), (Speed::Medium, "speedMedium"), (Speed::Fast, "speedFast")], Change::Speed)),
            Item::Separator,
            submenu("trayPreferences", self.preferences()),
            submenu("traySources", self.sources()),
            submenu("trayLanguage", languages),
        ]
    }

    fn preferences(&self) -> Vec<Item> {
        let s = &self.settings;
        let toggle = |key: &str, is_on: bool, change: fn(bool) -> Change| check(self.t(key), is_on, Action::Set(change(!is_on)));
        vec![
            toggle("prefTraditional", s.convert_traditional, Change::Traditional),
            toggle("toggleWordByWordTitle", s.word_by_word, Change::WordByWord),
            toggle("prefTrackBadge", s.show_track_badge, Change::TrackBadge),
            toggle("prefNextLine", s.show_next_line, Change::NextLine),
            toggle("prefHidePaused", s.hide_when_paused, Change::HidePaused),
            check(self.t("toggleSmartHideTitle"), s.smart_hide(), Action::SmartHide(!s.smart_hide())),
            toggle("prefHideFullscreen", s.hide_when_fullscreen, Change::HideFullscreen),
            toggle("prefAutoMvSync", s.auto_mv_sync, Change::AutoMvSync),
            Item::Separator,
            check(self.t("prefAutoLaunch"), self.auto_launch, Action::AutoLaunch(!self.auto_launch)),
            toggle("prefAutoUpdate", s.auto_check_updates, Change::AutoUpdates),
        ]
    }

    fn sources(&self) -> Vec<Item> {
        let playing = self.current.as_ref().map(|t| source_name(&t.source)).filter(|name| !name.is_empty() && !SOURCES.contains(name));
        SOURCES.iter().copied().chain(playing).map(|source| check(self.source_label(source), !self.is_source_ignored(source), Action::ToggleSource(source.into()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_picture_is_taken_away() {
        for (text, rest) in [("⚙️ 設定…", "設定…"), ("⬆️ Update Available (v9.0.0)", "Update Available (v9.0.0)"), ("⏯ 播放／暫停", "播放／暫停"), ("Settings…", "Settings…"), ("🔒", "")] {
            assert_eq!(without_picture(text), rest);
        }
    }
}

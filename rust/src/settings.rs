//! The user's settings, stored under the same names as by the Electron version, so either one can go on with them.

use crate::appearance::{number, Appearance};
use crate::geometry::{Place, Shape};
use crate::shortcuts::Shortcuts;
use crate::user_file::Object;
use serde_json::{json, Value};

/// A choice stored as text.
macro_rules! choice {
    ($name:ident { $first:ident = $first_text:literal, $($other:ident = $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name { #[default] $first, $($other),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[Self::$first, $(Self::$other),+];
            pub fn text(self) -> &'static str {
                match self { Self::$first => $first_text, $(Self::$other => $text),+ }
            }
            fn read(value: Option<&Value>) -> Self {
                let text = value.and_then(Value::as_str).unwrap_or("");
                Self::ALL.iter().copied().find(|c| c.text() == text).unwrap_or_default()
            }
        }
    };
}

choice!(DisplayMode { Synced = "synced", Ticker = "continuousTicker" });
choice!(VisualStyle { FrostedPill = "frostedPill", FullWidthBar = "fullWidthBar", TransparentText = "transparentText" });
choice!(Position { Bottom = "bottom", Center = "center", Top = "top", Custom = "custom" });
choice!(Speed { Medium = "medium", Slow = "slow", Fast = "fast" });

/// How many lines of lyrics are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    Count(u32),
    Fullscreen,
}

impl Lines {
    pub const COUNTS: [u32; 6] = [1, 2, 3, 5, 7, 11];

    fn read(value: Option<&Value>) -> Self {
        match value {
            Some(Value::String(s)) if s == "fullscreen" => Self::Fullscreen,
            Some(v) => number(v).map(|n| n as u32).filter(|n| (1..=11).contains(n)).map_or(Self::Count(5), Self::Count),
            None => Self::Count(5),
        }
    }
    fn to_json(self) -> Value {
        match self {
            Self::Count(n) => json!(n),
            Self::Fullscreen => json!("fullscreen"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// "auto" or one of i18n::LANGUAGES
    pub language: String,
    pub is_visible: bool,
    pub display_mode: DisplayMode,
    pub visual_style: VisualStyle,
    pub position: Position,
    pub visible_lines: Lines,
    pub font_size: f64,
    pub opacity: f64,
    pub appearance: Appearance,
    pub marquee_speed: Speed,
    pub convert_traditional: bool,
    pub show_track_badge: bool,
    pub show_next_line: bool,
    /// Colour the words as they are sung.
    pub word_by_word: bool,
    pub hide_when_paused: bool,
    pub hide_when_not_found: bool,
    pub hide_when_fullscreen: bool,
    pub filter_non_music: bool,
    pub auto_mv_sync: bool,
    pub auto_check_updates: bool,
    pub dismissed_update_version: String,
    pub dismissed_update_at: f64,
    pub has_seen_welcome: bool,
    /// Background installs of the MV sync components attempted so far.
    pub engine_auto_install_tries: u32,
    /// When the installed one was last known to be the newest.
    pub engine_checked_at: f64,
    pub ignored_sources: Vec<String>,
    pub lyric_offset_sec: f64,
    pub custom_bounds: Option<(f64, f64)>,
    /// Set by pulling the side handles of the lyrics bar; `None` = automatic.
    pub custom_width: Option<f64>,
    pub shortcuts: Shortcuts,
    /// Everything as it was stored, with what this version does not know.
    stored: Object,
}

pub const FONT_SIZES: std::ops::RangeInclusive<f64> = 12.0..=72.0;

impl Settings {
    /// For a new user.
    pub fn new(system_language: &str) -> Self {
        Self { convert_traditional: system_language == "zh-TW", ..Self::read(Object::new()) }
    }

    /// Whatever cannot be used falls back to the default.
    pub fn read(stored: Object) -> Self {
        let get = |key: &str| stored.get(key);
        let yes_no = |key: &str, or: bool| get(key).and_then(Value::as_bool).unwrap_or(or);
        let num = |key: &str, or: f64| get(key).and_then(number).unwrap_or(or);
        let text = |key: &str, or: &str| get(key).and_then(Value::as_str).unwrap_or(or).to_string();
        let sources = get("ignoredSources").and_then(Value::as_array).map(|list| list.iter().filter_map(|s| s.as_str().map(String::from)).collect());
        let custom_bounds = get("customBounds").and_then(|b| Some((number(&b["x"])?, number(&b["y"])?)));
        Self {
            language: text("language", "auto"),
            is_visible: yes_no("isVisible", true),
            display_mode: DisplayMode::read(get("displayMode")),
            visual_style: VisualStyle::read(get("visualStyle")),
            position: Position::read(get("position")),
            visible_lines: Lines::read(get("visibleLines")),
            font_size: num("fontSize", 21.0).clamp(*FONT_SIZES.start(), *FONT_SIZES.end()),
            opacity: num("opacity", 0.84).clamp(0.0, 1.0),
            appearance: Appearance::sanitize(get("appearance").unwrap_or(&Value::Null)),
            marquee_speed: Speed::read(get("marqueeSpeed")),
            convert_traditional: yes_no("convertTraditional", true),
            show_track_badge: yes_no("showTrackBadge", true),
            show_next_line: yes_no("showNextLine", true),
            word_by_word: yes_no("wordByWord", true),
            hide_when_paused: yes_no("hideWhenPaused", false),
            hide_when_not_found: yes_no("hideWhenNotFound", true),
            hide_when_fullscreen: yes_no("hideWhenFullscreen", true),
            filter_non_music: yes_no("filterNonMusic", true),
            auto_mv_sync: yes_no("autoMvSync", true),
            auto_check_updates: yes_no("autoCheckUpdates", true),
            dismissed_update_version: text("dismissedUpdateVersion", ""),
            dismissed_update_at: num("dismissedUpdateAt", 0.0),
            has_seen_welcome: yes_no("hasSeenWelcome", false),
            engine_auto_install_tries: num("engineAutoInstallTries", 0.0) as u32,
            engine_checked_at: num("engineCheckedAt", 0.0),
            ignored_sources: sources.unwrap_or_default(),
            lyric_offset_sec: num("lyricOffsetSec", 0.0),
            custom_bounds,
            custom_width: get("customWidth").and_then(number).filter(|w| *w > 0.0),
            shortcuts: Shortcuts::read(get("shortcuts")),
            stored,
        }
    }

    pub fn to_object(&self) -> Object {
        let known = json!({
            "language": self.language,
            "isVisible": self.is_visible,
            "displayMode": self.display_mode.text(),
            "visualStyle": self.visual_style.text(),
            "position": self.position.text(),
            "visibleLines": self.visible_lines.to_json(),
            "fontSize": whole(self.font_size),
            "opacity": self.opacity,
            "appearance": self.appearance.to_json(),
            "marqueeSpeed": self.marquee_speed.text(),
            "convertTraditional": self.convert_traditional,
            "showTrackBadge": self.show_track_badge,
            "showNextLine": self.show_next_line,
            "wordByWord": self.word_by_word,
            "hideWhenPaused": self.hide_when_paused,
            "hideWhenNotFound": self.hide_when_not_found,
            "hideWhenFullscreen": self.hide_when_fullscreen,
            "filterNonMusic": self.filter_non_music,
            "autoMvSync": self.auto_mv_sync,
            "autoCheckUpdates": self.auto_check_updates,
            "dismissedUpdateVersion": self.dismissed_update_version,
            "dismissedUpdateAt": whole(self.dismissed_update_at),
            "hasSeenWelcome": self.has_seen_welcome,
            "engineAutoInstallTries": self.engine_auto_install_tries,
            "engineCheckedAt": self.engine_checked_at.round() as i64,
            "ignoredSources": self.ignored_sources,
            "lyricOffsetSec": self.lyric_offset_sec,
            "customBounds": self.custom_bounds.map(|(x, y)| json!({ "x": whole(x), "y": whole(y) })),
            "customWidth": self.custom_width.map(whole),
            "shortcuts": self.shortcuts.to_json(),
        });
        let mut all = self.stored.clone();
        all.extend(known.as_object().expect("written above").clone());
        all
    }

    pub fn shape(&self) -> Shape {
        Shape {
            full_width: self.visual_style == VisualStyle::FullWidthBar,
            lines: match self.visible_lines {
                Lines::Count(n) => Some(n),
                Lines::Fullscreen => None,
            },
            font_size: self.font_size,
            show_badge: self.show_track_badge,
            custom_width: self.custom_width,
        }
    }

    pub fn place(&self) -> Place {
        match (self.position, self.custom_bounds) {
            (Position::Custom, Some((x, y))) => Place::Custom { x, y },
            (Position::Top, _) => Place::Top,
            (Position::Center, _) => Place::Center,
            _ => Place::Bottom,
        }
    }

    /// One switch for "stay out of the way when it is not a song".
    pub fn smart_hide(&self) -> bool {
        self.hide_when_not_found && self.filter_non_music
    }
}

/// 21 instead of 21.0: the Electron version compares some of these with `===`, and files should look alike.
fn whole(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!(n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Command, Keys};

    fn object(value: Value) -> Object {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn defaults_and_the_language_of_the_system() {
        let s = Settings::new("en");
        assert!(!s.convert_traditional && Settings::new("zh-TW").convert_traditional);
        assert!(s.is_visible && s.word_by_word && s.smart_hide() && !s.hide_when_paused && s.auto_check_updates && !s.has_seen_welcome);
        assert_eq!((s.visible_lines, s.font_size, s.opacity, s.position), (Lines::Count(5), 21.0, 0.84, Position::Bottom));
    }

    #[test]
    fn what_is_written_is_read_back_with_everything_unknown() {
        let keys = |n| crate::shortcuts::tests::others(n).label();
        let stored = object(json!({
            "language": "ja", "isVisible": false, "displayMode": "continuousTicker", "visualStyle": "transparentText", "position": "custom", "visibleLines": "fullscreen",
            "fontSize": 32, "opacity": 0.55, "marqueeSpeed": "fast", "convertTraditional": false, "showTrackBadge": false, "showNextLine": false, "wordByWord": false,
            "hideWhenPaused": true, "hideWhenNotFound": false, "hideWhenFullscreen": false, "filterNonMusic": false, "autoMvSync": false, "autoCheckUpdates": false,
            "dismissedUpdateVersion": "1.9.0", "dismissedUpdateAt": 1766000000000i64, "hasSeenWelcome": true, "engineAutoInstallTries": 2, "engineCheckedAt": 1766000000001i64, "ignoredSources": ["Edge", "系統播放"],
            "lyricOffsetSec": -1.5, "customBounds": { "x": -300, "y": 40 }, "customWidth": 777, "fromTheFuture": [1, 2],
            "appearance": { "activeColor": "#112233", "textColor": "#445566", "accentColor": "#778899", "bgColor": "#aabbcc", "radius": 7, "weight": 800, "fontFamily": "Noto Sans" },
            "shortcuts": { "visible": keys(0), "playPause": "", "previous": keys(1), "next": keys(2) },
        }));
        let settings = Settings::read(stored.clone());
        assert_eq!(settings.to_object(), stored);
        let defaults = Settings::new("zh-TW").to_object();
        assert!(defaults.iter().all(|(key, value)| stored[key] != *value), "every value above differs from the default, so none can be lost unseen");
        assert_eq!(settings.place(), Place::Custom { x: -300.0, y: 40.0 });
    }

    #[test]
    fn damaged_values_do_not_reach_the_screen() {
        let bad = json!({ "fontSize": -4, "opacity": 7, "visibleLines": 5000, "position": 3, "customBounds": { "x": "a" }, "customWidth": -1, "ignoredSources": "Edge", "language": null, "isVisible": "no", "shortcuts": 7 });
        let s = Settings::read(object(bad));
        assert_eq!((s.font_size, s.opacity, s.visible_lines, s.position), (12.0, 1.0, Lines::Count(5), Position::Bottom));
        assert!(s.custom_bounds.is_none() && s.custom_width.is_none() && s.ignored_sources.is_empty() && s.is_visible);
        assert_eq!((s.language.as_str(), s.shortcuts), ("auto", Shortcuts::default()));
    }

    /// Written before the shortcuts could be chosen.
    #[test]
    fn older_settings_keep_the_shortcuts_they_had() {
        let mut old = Settings::new("en").to_object();
        assert!(old.remove("shortcuts").is_some());
        let label = |command| Settings::read(old.clone()).shortcuts.get(command).map(Keys::label);
        let (visible, play) = if cfg!(target_os = "macos") { ("⇧⌘L", "⌥⌘P") } else { ("Ctrl+Shift+L", "Ctrl+Alt+P") };
        assert_eq!((label(Command::Visible).as_deref(), label(Command::PlayPause).as_deref()), (Some(visible), Some(play)));
    }
}

//! Texts in four languages, from assets/messages.json.

use std::collections::HashMap;
use std::sync::LazyLock;

pub const LANGUAGES: [(&str, &str); 4] = [("zh-TW", "繁體中文"), ("zh-CN", "简体中文"), ("en", "English"), ("ja", "日本語")];

type Texts = HashMap<String, String>;

static MESSAGES: LazyLock<HashMap<String, Texts>> = LazyLock::new(|| serde_json::from_str(include_str!("../assets/messages.json")).expect("messages.json is checked by the tests"));

pub fn detect_language(locale: &str) -> &'static str {
    let loc = locale.to_lowercase().replace('_', "-");
    if ["zh-tw", "zh-hk", "zh-mo"].iter().any(|p| loc.starts_with(p)) || loc.contains("hant") {
        "zh-TW"
    } else if loc.starts_with("zh") {
        "zh-CN"
    } else if loc.starts_with("ja") {
        "ja"
    } else {
        "en"
    }
}

pub fn resolve_language(setting: &str, system_locale: &str) -> &'static str {
    LANGUAGES.iter().find(|(code, _)| *code == setting).map_or_else(|| detect_language(system_locale), |(code, _)| code)
}

/// The text for `key`, with `{name}` replaced by the given values.
pub fn text(lang: &str, key: &str, vars: &[(&str, &str)]) -> String {
    text_on(cfg!(target_os = "macos"), lang, key, vars)
}

/// Some things have another name or place on a Mac: there "keyMac" goes first.
fn text_on(is_mac: bool, lang: &str, key: &str, vars: &[(&str, &str)]) -> String {
    let own = is_mac.then(|| format!("{key}Mac"));
    let found = [lang, "en"].iter().find_map(|l| {
        let texts = MESSAGES.get(*l)?;
        own.as_ref().and_then(|own| texts.get(own)).or_else(|| texts.get(key))
    });
    // In one pass: a song called "{artist}" must not be filled in again
    let mut rest = found.map_or(key, String::as_str);
    let mut out = String::new();
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match vars.iter().find(|(name, _)| rest[1..].strip_prefix(name).is_some_and(|r| r.starts_with('}'))) {
            Some((name, value)) => {
                out.push_str(value);
                rest = &rest[name.len() + 2..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_language_has_every_text_with_the_same_placeholders() {
        let holes = |s: &str| s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(name, _)| name.to_string()).collect::<BTreeSet<_>>();
        let english = &MESSAGES["en"];
        for (code, _) in LANGUAGES {
            let texts = &MESSAGES[code];
            assert_eq!(texts.keys().collect::<BTreeSet<_>>(), english.keys().collect::<BTreeSet<_>>(), "{code}");
            for (key, value) in texts {
                assert_eq!(holes(value), holes(&english[key]), "{code} {key}");
            }
        }
    }

    #[test]
    fn a_mac_is_not_told_about_things_only_windows_has() {
        let foreign = [
            "右下", "桌面圖示", "桌面图标", "工作列", "托盘", "開機", "开机", "tray", "Tray", "at startup", "at Startup", "Installer", "Ctrl",
            "トレイ", "デスクトップアイコン", "インストーラー", "PC ", "⌘ +",
            // The icon opens a menu, and nothing is installed by itself
            "點此顯示", "点此显示", "click to show", "クリックで表示", "一鍵", "一键", "Update Now", "今すぐ更新", "自動下載並升級", "自动下载并升级", "upgrade automatically", "自動ダウンロード",
        ];
        for (lang, _) in LANGUAGES {
            for key in MESSAGES[lang].keys().filter(|key| !key.ends_with("Win")) {
                let text = text_on(true, lang, key, &[]);
                assert!(!foreign.iter().any(|word| text.contains(word)), "{lang} {key}: {text}");
            }
        }
    }

    /// The one for macOS can only be looked at on a Mac: a button without its text would be noticed late.
    #[test]
    fn the_search_window_says_the_same_on_both_systems() {
        let used = |source: &'static str| source.split("#[cfg(test)]").next().unwrap_or("").split('"').filter(|part| MESSAGES["en"].contains_key(*part)).collect::<BTreeSet<_>>();
        let (windows, mac) = (used(include_str!("win/search_window.rs")), used(include_str!("mac/search_window.rs")));
        assert!(windows.contains("btnImportLyrics") && windows.len() > 15);
        // Windows needs a name for the kind of files, and writes "in use" where macOS has a button that is on
        assert_eq!(windows.difference(&mac).collect::<Vec<_>>(), [&"importFilter", &"versionInUse"]);
        assert_eq!(mac.difference(&windows).count(), 0);
    }

    #[test]
    fn only_a_mac_gets_the_words_of_a_mac() {
        assert_eq!(text_on(true, "en", "toggleAutoLaunchTitle", &[]), "Open at login");
        assert_eq!(text_on(false, "en", "toggleAutoLaunchTitle", &[]), "Launch at startup");
        assert_eq!(text_on(true, "en", "searchClose", &[]), text_on(false, "en", "searchClose", &[]));
        assert_eq!(text_on(true, "xx", "toggleAutoLaunchTitle", &[]), "Open at login");
    }

    #[test]
    fn picks_the_language_of_the_system() {
        for (locale, lang) in [("zh-TW", "zh-TW"), ("zh_HK", "zh-TW"), ("zh-Hant-SG", "zh-TW"), ("zh-CN", "zh-CN"), ("ja-JP", "ja"), ("de-DE", "en"), ("", "en")] {
            assert_eq!(resolve_language("auto", locale), lang, "{locale}");
        }
        assert_eq!(resolve_language("ja", "zh-TW"), "ja");
        assert_eq!(resolve_language("xx", "zh-TW"), "zh-TW");
    }

    #[test]
    fn fills_in_values_once() {
        assert_eq!(text("en", "no such key {a} {b}", &[("a", "{b}"), ("b", "2")]), "no such key {b} 2");
        assert!(text("zh-TW", "searchingLyricsFor", &[("title", "晴天")]).contains("晴天"));
        assert_eq!(text("xx", "searchClose", &[]), text("en", "searchClose", &[]));
    }
}

//! Asks players and browsers with AppleScript what they play. Only programs that run already: a question would start them.

use crate::mv_sync::{Programs, Run, SystemPrograms};
use crate::play_pause::Button;
use crate::track_parser::parse_track_metadata;
use crate::types::Track;
use crate::util::now_ms;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use serde_json::Value;
use std::time::Duration;

const ANSWER_WITHIN: Duration = Duration::from_millis(1800);
/// Between the parts of an answer: a character no title contains. The scripts call it `sep`.
const BETWEEN: char = '\u{1f}';
const MUSIC_PAGES: [&str; 7] = ["music.youtube.com", "youtube.com/watch", "open.spotify.com", "soundcloud.com", "play.kkbox.com", "music.apple.com", "bilibili.com/video"];
/// Titles of pages where no song was chosen yet.
const NO_SONG: [&str; 6] = ["youtube", "youtube music", "spotify", "soundcloud", "kkbox", "apple music"];

struct Browser {
    id: &'static str,
    app: &'static str,
    source: &'static str,
}

const BROWSERS: [Browser; 5] = [
    Browser { id: "com.google.Chrome", app: "Google Chrome", source: "Chrome" },
    Browser { id: "com.microsoft.edgemac", app: "Microsoft Edge", source: "Edge" },
    Browser { id: "company.thebrowser.Browser", app: "Arc", source: "Arc" },
    Browser { id: "com.brave.Browser", app: "Brave Browser", source: "Brave" },
    Browser { id: "com.apple.Safari", app: "Safari", source: "Safari" },
];

/// What the page itself knows. Browsers only allow it when the user has switched it on for developers.
const ASK_PAGE: &str = "(function(){var m=document.querySelector('video,audio');var s=(navigator.mediaSession&&navigator.mediaSession.metadata)||null;var n=function(v){return m&&isFinite(v)?v:null};return JSON.stringify({hasMedia:!!m,paused:m?!!m.paused:null,time:m?n(m.currentTime):null,dur:m?n(m.duration):null,rate:m?n(m.playbackRate):1,title:s&&s.title||'',artist:s&&s.artist||''})})();";

fn is_running(id: &str) -> bool {
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id)).is_empty()
}

fn ask(script: &str) -> Option<String> {
    let out = SystemPrograms.run(&Run::new("/usr/bin/osascript", ["-e", script], ANSWER_WITHIN), &|| false).ok()?;
    Some(String::from_utf8_lossy(&out).trim().to_string()).filter(|text| !text.is_empty())
}

/// Telling a closed program anything would start it, and it may have been closed since [`is_running`].
fn only_if_running(app: &str, script: &str) -> String {
    format!("set sep to character id {}\nif application \"{app}\" is running then\n{script}\nend if", BETWEEN as u32)
}

/// "playing", "paused" or "stopped". `None` when it does not run.
pub fn state_of(app: &str) -> Option<String> {
    ask(&format!("if application \"{app}\" is running then tell application \"{app}\" to return (player state as string)"))
}

/// "is running": telling a closed program anything would start it.
pub fn press(app: &str, button: Button) -> String {
    let command = match button {
        Button::PlayPause => "playpause",
        Button::Previous => "previous track",
        Button::Next => "next track",
    };
    format!("if application \"{app}\" is running then tell application \"{app}\" to {command}")
}

fn player_script(app: &str) -> String {
    only_if_running(app, &format!(
        r#"tell application "{app}"
set s to (player state as string)
if s is "stopped" then return ""
set t to current track
return s & sep & (name of t) & sep & (artist of t) & sep & (album of t) & sep & ((duration of t) as string) & sep & (player position as string)
end tell"#
    ))
}

/// The visible tab of each window first, then all others. A tab that plays for sure ends the search.
fn browser_script(browser: &Browser) -> String {
    let is_safari = browser.source == "Safari";
    let (title, visible) = if is_safari { ("name", "current tab") } else { ("title", "active tab") };
    let ask_tab = if is_safari { format!("do JavaScript \"{ASK_PAGE}\" in t") } else { format!("execute t javascript \"{ASK_PAGE}\"") };
    let is_music = MUSIC_PAGES.map(|page| format!("u contains \"{page}\"")).join(" or ");
    let look = format!(
        r#"try
set u to URL of t
if {is_music} then
set r to ""
try
set r to {ask_tab}
end try
set answer to (({title} of t) & sep & u & sep & r)
if r contains "\"paused\":false" then return answer
if found is "" then set found to answer
end if
end try"#
    );
    only_if_running(browser.app, &format!(
        "tell application \"{}\"\nset found to \"\"\nrepeat with w in windows\ntry\nset t to {visible} of w\n{look}\nend try\nend repeat\nrepeat with w in windows\nrepeat with t in tabs of w\n{look}\nend repeat\nend repeat\nreturn found\nend tell",
        browser.app
    ))
}

/// Some languages write numbers with a comma.
fn number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse().ok().filter(|n: &f64| n.is_finite())
}

fn player_track(source: &str, answer: &str) -> Option<Track> {
    let parts: Vec<&str> = answer.split(BETWEEN).collect();
    let [state, raw_title, raw_artist, album, duration, position] = parts[..] else { return None };
    if raw_title.is_empty() {
        return None;
    }
    let parsed = parse_track_metadata(raw_title, raw_artist, true);
    // Spotify counts in thousandths of a second
    let duration = number(duration).filter(|d| *d > 0.0).map(|d| if source == "Spotify" && d > 1000.0 { d / 1000.0 } else { d });
    let position = number(position).map(|p| p.max(0.0));
    let is_playing = state == "playing";
    Some(Track {
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: album.into(),
        duration,
        elapsed_time: position,
        is_playing,
        playback_rate: if is_playing { 1.0 } else { 0.0 },
        source: source.into(),
        captured_at: now_ms(),
        has_accurate_timestamp: position.is_some(),
        raw_title: raw_title.into(),
        raw_artist: raw_artist.into(),
        is_manual: false,
    })
}

/// `trust_title`: an open page counts as playing when it cannot be asked.
fn browser_track(source: &str, answer: &str, trust_title: bool) -> Option<Track> {
    let mut parts = answer.splitn(3, BETWEEN);
    let (tab, url) = (parts.next()?.trim(), parts.next()?.trim());
    if tab.is_empty() || !MUSIC_PAGES.iter().any(|page| url.contains(page)) || NO_SONG.contains(&tab.to_lowercase().as_str()) {
        return None;
    }
    let page: Value = parts.next().and_then(|json| serde_json::from_str(json.trim()).ok()).unwrap_or_default();
    let text = |key: &str| page[key].as_str().unwrap_or_default();
    let raw_title = if text("title").is_empty() { tab } else { text("title") };
    let parsed = parse_track_metadata(raw_title, text("artist"), false);
    let has_media = page["hasMedia"].as_bool().unwrap_or(false);
    let is_playing = page["paused"].as_bool().filter(|_| has_media).map_or(trust_title, |paused| !paused);
    let elapsed = page["time"].as_f64().filter(|_| has_media).map(|t| t.max(0.0));
    let platform = [("music.youtube.com", " (YT Music)"), ("youtube.com", " (YouTube)"), ("spotify.com", " (Spotify Web)")];
    let platform = platform.into_iter().find(|(part, _)| url.contains(part)).map_or("", |(_, name)| name);
    Some(Track {
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: String::new(),
        duration: page["dur"].as_f64().filter(|d| *d > 0.0),
        elapsed_time: elapsed,
        is_playing,
        playback_rate: page["rate"].as_f64().unwrap_or(if is_playing { 1.0 } else { 0.0 }),
        source: format!("{source}{platform}"),
        captured_at: now_ms(),
        has_accurate_timestamp: elapsed.is_some(),
        raw_title: raw_title.into(),
        raw_artist: text("artist").into(),
        is_manual: false,
    })
}

/// The first one that plays, else the first one that could.
pub fn look(trust_title: bool) -> Option<Track> {
    let players = [("com.spotify.client", "Spotify", "Spotify"), ("com.apple.Music", "Music", "Apple Music")];
    let players = players.into_iter().filter(|(id, ..)| is_running(id)).filter_map(|(_, app, source)| player_track(source, &ask(&player_script(app))?));
    let browsers = BROWSERS.iter().filter(|b| is_running(b.id)).filter_map(|b| browser_track(b.source, &ask(&browser_script(b))?, trust_title));
    let mut paused = None;
    for track in players.chain(browsers) {
        if track.is_playing {
            return Some(track);
        }
        paused = paused.or(Some(track));
    }
    paused
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_track(source: &str, answer: &str) -> Option<Track> {
        super::player_track(source, &answer.replace('^', "\u{1f}"))
    }
    fn browser_track(source: &str, answer: &str, trust_title: bool) -> Option<Track> {
        super::browser_track(source, &answer.replace('^', "\u{1f}"), trust_title)
    }

    #[test]
    fn bars_in_a_title_are_part_of_it() {
        assert_eq!(player_track("Spotify", "playing^A ||| B^C^D^200^1").unwrap().raw_title, "A ||| B");
        assert_eq!(browser_track("Chrome", "A ||| B^https://music.youtube.com/watch?v=1^", true).unwrap().raw_title, "A ||| B");
    }

    #[test]
    fn answers_of_players_become_tracks() {
        let track = player_track("Spotify", "playing^晴天^周杰倫^葉惠美^269000^12,5").unwrap();
        assert_eq!((track.title.as_str(), track.duration, track.elapsed_time, track.is_playing), ("晴天", Some(269.0), Some(12.5), true));
        let track = player_track("Apple Music", "paused^A long mix^B^C^3600.5^0").unwrap();
        assert_eq!((track.duration, track.is_playing, track.playback_rate), (Some(3600.5), false, 0.0));
        assert!(player_track("Spotify", "playing^^a^b^1^2").is_none());
        assert!(player_track("Spotify", "something else").is_none());
    }

    #[test]
    fn answers_of_browsers_become_tracks() {
        let page = r#"{"hasMedia":true,"paused":false,"time":3.5,"dur":200,"rate":1.25,"title":"Song","artist":"Singer"}"#;
        let track = browser_track("Chrome", &format!("Song - YouTube^https://www.youtube.com/watch?v=1^{page}"), false).unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str(), track.source.as_str()), ("Song", "Singer", "Chrome (YouTube)"));
        assert_eq!((track.elapsed_time, track.duration, track.playback_rate, track.is_playing), (Some(3.5), Some(200.0), 1.25, true));
        let silent = |trust| browser_track("Safari", "Singer - Song^https://music.youtube.com/watch?v=1^", trust).unwrap();
        assert_eq!((silent(true).is_playing, silent(false).is_playing), (true, false));
        assert_eq!((silent(true).source.as_str(), silent(true).has_accurate_timestamp), ("Safari (YT Music)", false));
        assert!(browser_track("Chrome", "YouTube Music^https://music.youtube.com/^", true).is_none(), "no song was chosen");
        assert!(browser_track("Chrome", "News^https://example.com^", true).is_none());
        assert!(browser_track("Chrome", "", true).is_none());
    }

    /// Compiled only, never run: nobody's browser is asked anything.
    #[test]
    fn the_scripts_can_be_understood() {
        let dir = crate::user_file::tests::TempDir::new();
        // Only for programs that are there; the names in the script come from them
        let scripts = [("/System/Applications/Music.app", player_script("Music")), ("/Applications/Safari.app", browser_script(&BROWSERS[4])), ("/Applications/Google Chrome.app", browser_script(&BROWSERS[0])), ("/Applications/Spotify.app", player_script("Spotify"))];
        let buttons = [Button::PlayPause, Button::Previous, Button::Next];
        let presses = buttons.into_iter().flat_map(|b| [("/System/Applications/Music.app", press("Music", b)), ("/Applications/Spotify.app", press("Spotify", b))]);
        for (app, script) in scripts.into_iter().chain(presses).filter(|(app, _)| std::path::Path::new(app).exists()) {
            let out = std::process::Command::new("/usr/bin/osacompile").args(["-e", &script, "-o"]).arg(dir.0.join("test.scpt")).output().unwrap();
            assert!(out.status.success(), "{app}: {}", String::from_utf8_lossy(&out.stderr));
        }
    }
}

//! The lyrics the user chose for single recordings: { "<title>::<channel>::<length>s": record }, a record being what
//! LRCLIB has (`lyrics_service::reduced`) or a file of the user (`lrc_file`). "0.0s" = the player did not tell the length.
//!
//! Stricter than `offsets`: a wrong shift is soon noticed and small, but the lyrics of another recording are wrong as a
//! whole. So the channel counts as well, and nothing chosen for one length is used for another.

use crate::title_cleaner::strip_platform_suffix;
use crate::types::Track;
use crate::user_file::Object;
use serde_json::Value;

/// Players do not always report the same length for the same recording.
const SAME_LENGTH_SEC: f64 = 2.0;
// ponytail: all in one file that is written whole; one file for each song if anybody ever has thousands
const MAX_STORED: usize = 500;
const UNKNOWN_LENGTH: &str = "::0.0s";

/// Without what a browser adds and changes, such as the number of unread notifications.
fn name_of(track: &Track) -> String {
    let or = |raw: &str, clean: &str| if raw.is_empty() { clean.to_string() } else { raw.to_string() };
    format!("{}::{}::", strip_platform_suffix(&or(&track.raw_title, &track.title)), or(&track.raw_artist, &track.artist)).to_lowercase()
}

fn length_of(track: &Track) -> Option<f64> {
    track.duration.filter(|d| *d > 0.0)
}

fn key_of(track: &Track) -> String {
    format!("{}{:.1}s", name_of(track), length_of(track).unwrap_or(0.0))
}

pub fn is_same_song(a: &Track, b: &Track) -> bool {
    name_of(a) == name_of(b)
}

/// As far as that can be known: the length may still be missing.
pub fn is_same_recording(a: &Track, b: &Track) -> bool {
    length_of(a).zip(length_of(b)).is_none_or(|(a, b)| (a - b).abs() <= SAME_LENGTH_SEC) && is_same_song(a, b)
}

pub fn has_lyrics(record: &Value) -> bool {
    let has = |key: &str| record[key].as_str().is_some_and(|text| !text.trim().is_empty());
    has("syncedLyrics") || has("plainLyrics") || record["instrumental"] == true
}

/// The key of what was chosen for this recording.
pub fn find(picks: &Object, track: &Track) -> Option<String> {
    let name = name_of(track);
    let mut all = picks.iter().filter_map(|(key, record)| {
        let length = key.strip_prefix(&name)?.strip_suffix('s')?.parse::<f64>().ok()?;
        has_lyrics(record).then_some((key, length))
    });
    let found = match length_of(track) {
        Some(length) => all.map(|(key, l)| (key, (l - length).abs())).filter(|(_, away)| *away <= SAME_LENGTH_SEC).min_by(|a, b| a.1.total_cmp(&b.1)),
        None => {
            let all: Vec<_> = all.by_ref().collect();
            // With several versions stored, guessing which one is playing would show the lyrics of the wrong one
            all.iter().find(|(_, length)| *length == 0.0).or(all.first().filter(|_| all.len() == 1)).copied()
        }
    };
    found.map(|(key, _)| key.clone())
}

/// The one chosen last comes last; the oldest are dropped when there are too many.
pub fn with(picks: &Object, track: &Track, record: Value) -> Object {
    let old = find(picks, track);
    let new = key_of(track);
    let mut entries: Vec<_> = picks.iter().filter(|(key, _)| **key != new && Some(*key) != old.as_ref()).map(|(k, v)| (k.clone(), v.clone())).collect();
    entries.push((new, record));
    let extra = entries.len().saturating_sub(MAX_STORED);
    entries.into_iter().skip(extra).collect()
}

/// Back to what is found by itself.
pub fn without(picks: &Object, track: &Track) -> Object {
    let mut rest = picks.clone();
    while let Some(key) = find(&rest, track) {
        rest.shift_remove(&key);
    }
    rest
}

/// `key` was chosen without a length, which the player has told since: from now on it is only for this recording.
/// `None` when there is nothing to change.
pub fn with_length(picks: &Object, key: &str, track: &Track) -> Option<Object> {
    if !key.ends_with(UNKNOWN_LENGTH) || length_of(track).is_none() {
        return None;
    }
    let mut rest = picks.clone();
    let record = rest.shift_remove(key)?;
    Some(with(&rest, track, record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song(title: &str, channel: &str, duration: f64) -> Track {
        Track { raw_title: title.into(), raw_artist: channel.into(), duration: (duration > 0.0).then_some(duration), ..Track::default() }
    }
    fn record(name: &str) -> Value {
        json!({ "trackName": name, "plainLyrics": "x" })
    }
    fn chosen<'a>(picks: &'a Object, track: &Track) -> Option<&'a str> {
        picks[&find(picks, track)?]["trackName"].as_str()
    }

    #[test]
    fn every_recording_has_its_own() {
        let picks = with(&Object::new(), &song("A", "x", 200.0), record("studio"));
        let picks = with(&picks, &song("A", "x", 203.0), record("radio"));
        let picks = with(&picks, &song("A", "x", 320.0), record("live"));
        let at = |length: f64| chosen(&picks, &song("a", "X", length));
        assert_eq!([198.0, 200.4, 201.4, 201.6, 205.0, 321.9].map(at), [Some("studio"), Some("studio"), Some("studio"), Some("radio"), Some("radio"), Some("live")]);
        assert_eq!([197.9, 205.1, 260.0, 0.0].map(at), [None; 4], "another length, or one of several");
        assert_eq!(chosen(&picks, &song("A", "y", 200.0)), None, "another singer or channel");
        assert_eq!(chosen(&picks, &song("(3) A - YouTube", "x", 200.0)), Some("studio"), "added by the browser");

        // Choosing again replaces the closest one only
        let picks = with(&picks, &song("A", "x", 201.0), record("other"));
        assert_eq!([200.0, 203.0].map(|l| chosen(&picks, &song("A", "x", l)).unwrap().to_string()), ["other", "radio"]);
        // Back to automatic: nothing that would still count for this length stays
        let picks = without(&picks, &song("A", "x", 202.0));
        assert_eq!(picks.keys().collect::<Vec<_>>(), ["a::x::320.0s"]);
        assert_eq!(chosen(&picks, &song("A", "x", 0.0)), Some("live"), "only one version is known");
    }

    #[test]
    fn chosen_before_the_length_was_known() {
        let picks = with(&Object::new(), &song("A", "x", 0.0), record("a"));
        assert_eq!((chosen(&picks, &song("A", "x", 0.0)), chosen(&picks, &song("A", "x", 200.0))), (Some("a"), None));
        let known = with_length(&picks, "a::x::0.0s", &song("A", "x", 200.0)).unwrap();
        assert_eq!(known.keys().collect::<Vec<_>>(), ["a::x::200.0s"]);
        assert_eq!(with_length(&known, "a::x::200.0s", &song("A", "x", 320.0)), None, "it has one");
        assert_eq!(with_length(&picks, "a::x::0.0s", &song("A", "x", 0.0)), None);
        assert!(is_same_recording(&song("A", "x", 0.0), &song("a", "x", 200.0)));
        assert!(!is_same_recording(&song("A", "x", 203.0), &song("A", "x", 200.0)) && !is_same_recording(&song("A", "x", 0.0), &song("B", "x", 0.0)));
    }

    #[test]
    fn what_is_damaged_does_not_count() {
        let stored = json!({ "a::x::200.0s": 5, "b::x::200.0s": {}, "c::x::200.0s": { "syncedLyrics": " " }, "d::x::200": record("d"), "e::x::NaNs": record("e"), "f::x::200.0s": { "instrumental": true } });
        let picks = stored.as_object().unwrap();
        assert_eq!(["a", "b", "c", "d", "e", "f"].map(|title| find(picks, &song(title, "x", 200.0)).is_some()), [false, false, false, false, false, true]);
        assert_eq!(chosen(&with(picks, &song("A", "x", 200.0), record("new")), &song("A", "x", 200.0)), Some("new"));
    }

    #[test]
    fn the_one_chosen_last_is_never_the_one_that_is_dropped() {
        let mut picks = Object::new();
        for i in 0..520 {
            picks = with(&picks, &song(&format!("song {i}"), "x", 200.0), record("x"));
            picks = with(&picks, &song("first", "x", 200.0), record("first"));
        }
        assert_eq!(picks.len(), MAX_STORED);
        assert_eq!(chosen(&picks, &song("first", "x", 200.0)), Some("first"));
        assert_eq!([519, 0].map(|i| chosen(&picks, &song(&format!("song {i}"), "x", 200.0))), [Some("x"), None]);
    }
}

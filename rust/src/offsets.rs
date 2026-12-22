//! The lyric timing the user set for single songs: { "<title>::<length>": seconds }. The length tells versions of a
//! song apart: "212.4s", or up to 1.5.0 in steps of five seconds ("42"). "0" = the browser had not reported it yet.

use crate::appearance::number;
use crate::types::Track;
use crate::user_file::Object;

const SAME_LENGTH_SEC: f64 = 2.0; // players do not always report the same length for the same recording
const OLD_STEP_SEC: f64 = 5.0;
const OLD_TOLERANCE_SEC: f64 = 0.5;
const MAX_STORED: usize = 500;

fn title_key(track: &Track) -> String {
    let title = if track.raw_title.is_empty() { &track.title } else { &track.raw_title };
    format!("{}::", title.to_lowercase())
}

/// (length, written in the old way) from the part of a key behind the title.
fn parse_length(text: &str) -> Option<(f64, bool)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match text.strip_suffix('s') {
        Some(new) => {
            let (whole, part) = new.split_once('.')?;
            (digits(whole) && digits(part)).then(|| Some((new.parse().ok()?, false)))?
        }
        None => digits(text).then(|| Some((text.parse().ok()?, true)))?,
    }
}

/// Every key that means this song, the surest first.
fn keys_of(offsets: &Object, track: &Track) -> Vec<String> {
    let title = title_key(track);
    let entries: Vec<(&String, f64, bool)> = offsets.keys().filter_map(|key| {
        let (length, is_old) = parse_length(key.strip_prefix(&title)?)?;
        Some((key, length, is_old))
    }).collect();
    let unknown = entries.iter().filter(|e| e.1 == 0.0).map(|e| e.0.clone());
    let Some(duration) = track.duration.filter(|d| *d > 0.0) else {
        let unknown: Vec<String> = unknown.collect();
        // With several versions stored, guessing which one is playing would change the wrong one
        return if unknown.is_empty() && entries.len() == 1 { vec![entries[0].0.clone()] } else { unknown };
    };
    let mut known: Vec<(f64, String)> = entries.iter().filter(|e| e.1 > 0.0).filter_map(|(key, length, is_old)| {
        let away = (duration - if *is_old { length * OLD_STEP_SEC } else { *length }).abs();
        let (limit, penalty) = if *is_old { (OLD_STEP_SEC / 2.0 + OLD_TOLERANCE_SEC, SAME_LENGTH_SEC) } else { (SAME_LENGTH_SEC, 0.0) };
        (away <= limit).then(|| (away + penalty, (*key).clone()))
    }).collect();
    known.sort_by(|a, b| a.0.total_cmp(&b.0));
    known.into_iter().map(|(_, key)| key).chain(unknown).collect()
}

/// Seconds, 0 when nothing is stored for this song.
pub fn get_offset(offsets: &Object, track: &Track) -> f64 {
    keys_of(offsets, track).first().and_then(|key| number(&offsets[key])).unwrap_or(0.0)
}

/// The list with the timing of this song set to `sec`; 0 removes it. The song set last comes last, the oldest are
/// dropped when there are too many.
pub fn with_offset(offsets: &Object, track: &Track, sec: f64) -> Object {
    let keys = keys_of(offsets, track);
    let mut entries: Vec<_> = offsets.iter().filter(|(key, _)| !keys.contains(key)).map(|(k, v)| (k.clone(), v.clone())).collect();
    if sec != 0.0 {
        let key = match track.duration.filter(|d| *d > 0.0) {
            Some(duration) => format!("{}{duration:.1}s", title_key(track)),
            None => keys.first().cloned().unwrap_or_else(|| format!("{}0", title_key(track))),
        };
        entries.push((key, sec.into()));
    }
    let extra = entries.len().saturating_sub(MAX_STORED);
    entries.into_iter().skip(extra).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song(title: &str, duration: f64) -> Track {
        Track { raw_title: title.into(), duration: (duration > 0.0).then_some(duration), ..Track::default() }
    }
    fn stored(value: serde_json::Value) -> Object {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn close_versions_keep_their_own_timing() {
        let list = with_offset(&Object::new(), &song("A", 200.0), 1.0);
        let list = with_offset(&list, &song("A", 203.0), 2.0);
        assert_eq!([198.5, 200.4, 202.9, 210.0].map(|d| get_offset(&list, &song("a", d))), [1.0, 1.0, 2.0, 0.0]);
        assert_eq!(get_offset(&list, &song("A", 0.0)), 0.0, "two versions: no guessing");
        let list = with_offset(&list, &song("A", 200.3), 0.0);
        assert_eq!(list, stored(json!({ "a::203.0s": 2.0 })));
        assert_eq!(get_offset(&list, &song("A", 0.0)), 2.0, "only one version is known");
    }

    #[test]
    fn timings_from_older_versions_still_count() {
        let list = stored(json!({ "a::42": 1.5, "other::42": 9, "a::0": 3, "a::b::42": 7, "a::4x": 7, "a::": 7 }));
        assert_eq!([207.0, 210.0, 213.0, 213.1, 0.0].map(|d| get_offset(&list, &song("A", d))), [1.5, 1.5, 1.5, 3.0, 3.0]);
        let list = with_offset(&list, &song("A", 211.0), 2.0);
        assert_eq!(list, stored(json!({ "other::42": 9, "a::b::42": 7, "a::4x": 7, "a::": 7, "a::211.0s": 2.0 })));
    }

    #[test]
    fn the_length_can_arrive_later() {
        let list = with_offset(&Object::new(), &song("A", 0.0), 1.0);
        assert_eq!(list, stored(json!({ "a::0": 1.0 })));
        assert_eq!(get_offset(&list, &song("A", 200.0)), 1.0);
        assert_eq!(with_offset(&list, &song("A", 200.0), 2.0), stored(json!({ "a::200.0s": 2.0 })));
    }

    #[test]
    fn the_song_set_last_is_never_the_one_that_is_dropped() {
        let mut list = Object::new();
        for i in 0..600 {
            list = with_offset(&list, &song(&format!("song {i}"), 200.0), 1.0);
            list = with_offset(&list, &song("first", 200.0), 1.0 + i as f64);
        }
        assert_eq!(list.len(), 500);
        assert_eq!(get_offset(&list, &song("first", 200.0)), 600.0);
        assert_eq!(get_offset(&list, &song("song 599", 200.0)), 1.0);
        assert_eq!(get_offset(&list, &song("song 1", 200.0)), 0.0);
    }
}

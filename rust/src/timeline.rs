//! Which line and which word is being sung.

use crate::types::{Line, SyncMap, Track, Word};

/// Where the player is now, in seconds; it only reports now and then.
pub fn player_position(track: &Track, now: f64) -> Option<f64> {
    let reported = track.elapsed_time?;
    if !track.is_playing || track.playback_rate == 0.0 {
        return Some(reported.max(0.0));
    }
    let position = reported + ((now - track.captured_at) / 1000.0).max(0.0) * track.playback_rate;
    let end = track.duration.filter(|d| *d > 0.0).unwrap_or(f64::INFINITY);
    Some(position.min(end).max(0.0))
}

/// Index of the line being sung, `None` before the first one. `lines` are sorted by time.
pub fn find_active_line(lines: &[Line], current: Option<f64>) -> Option<usize> {
    let now = current? + 0.08;
    lines.partition_point(|l| l.time <= now).checked_sub(1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongTime {
    pub song_sec: f64,
    /// The video shows a story scene; nobody sings.
    pub in_offtopic: bool,
}

/// Position in the music video -> position in the song. The result never goes back while the video plays on.
pub fn map_mv_to_song(mv_sec: f64, map: Option<&SyncMap>) -> SongTime {
    let as_is = SongTime { song_sec: mv_sec, in_offtopic: false };
    let Some(map) = map else { return as_is };

    // 1. SponsorBlock non-music segments, sorted by start; overlapping parts count once
    if map.kind == "sponsorblock" && !map.segments.is_empty() {
        let (mut removed, mut covered_until, mut in_offtopic) = (0.0, 0.0f64, false);
        for &[from, end] in &map.segments {
            let start = from.max(covered_until);
            if !start.is_finite() || !end.is_finite() || end <= start {
                continue;
            }
            if mv_sec < start {
                break;
            }
            removed += mv_sec.min(end) - start;
            covered_until = end;
            if mv_sec < end {
                in_offtopic = true;
                break;
            }
        }
        return SongTime { song_sec: (mv_sec - removed).max(0.0), in_offtopic };
    }

    // 2. Piecewise offsets (audio or caption alignment)
    let Some(first) = map.regions.first() else { return as_is };
    let active = map.regions.iter().skip(1).take_while(|r| mv_sec >= r.from_mv_sec).count();
    let offset = map.regions.get(active).unwrap_or(first).offset_sec;
    let song_sec = (mv_sec - offset).max(0.0);
    // The next part of the song starts later in the video: everything past that point here is the story in between
    if let Some(next) = map.regions.get(active + 1) {
        let resume_at = (next.from_mv_sec - next.offset_sec).max(0.0);
        if song_sec > resume_at {
            return SongTime { song_sec: resume_at, in_offtopic: true };
        }
    }
    SongTime { song_sec, in_offtopic: active == 0 && offset > 2.5 && mv_sec < offset - 0.5 }
}

/// How much of a line has been sung: 2.5 = two words and half of the third. Never goes back while the time goes on.
pub fn sung_position(words: &[Word], current: f64) -> f64 {
    let mut pos = 0.0;
    for (i, w) in words.iter().enumerate().take_while(|(_, w)| current >= w.time) {
        pos = i as f64 + if current >= w.end { 1.0 } else { (current - w.time) / (w.end - w.time) };
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::random;
    use crate::types::Region;

    fn line(time: f64) -> Line {
        Line { time, ..Line::default() }
    }

    #[test]
    fn finds_the_line_being_sung() {
        let lines = [line(10.0), line(20.0), line(20.0), line(30.0)];
        assert_eq!(find_active_line(&lines, None), None);
        assert_eq!(find_active_line(&[], Some(5.0)), None);
        assert_eq!(find_active_line(&lines, Some(9.9)), None);
        assert_eq!(find_active_line(&lines, Some(9.93)), Some(0)); // a little early, so that it can be read in time
        assert_eq!(find_active_line(&lines, Some(20.0)), Some(2));
        assert_eq!(find_active_line(&lines, Some(99.0)), Some(3));
    }

    #[test]
    fn removes_sponsorblock_segments_once() {
        let map = SyncMap { kind: "sponsorblock".into(), segments: vec![[0.0, 20.0], [10.0, 30.0], [100.0, 110.0], [5.0, f64::NAN]], ..SyncMap::default() };
        let at = |sec| map_mv_to_song(sec, Some(&map));
        assert_eq!(at(15.0), SongTime { song_sec: 0.0, in_offtopic: true });
        assert_eq!(at(40.0), SongTime { song_sec: 10.0, in_offtopic: false });
        assert_eq!(at(105.0), SongTime { song_sec: 70.0, in_offtopic: true });
        assert_eq!(at(120.0), SongTime { song_sec: 80.0, in_offtopic: false });
    }

    #[test]
    fn exactly_what_the_segments_cover_is_removed_and_nothing_is_skipped() {
        let mut next = random(5);
        let mut overlaps = 0;
        for _ in 0..400 {
            let mut segments: Vec<[f64; 2]> = (0..1 + next(4.0) as usize).map(|_| { let a = next(250.0).floor(); [a, a + 1.0 + next(39.0).floor()] }).collect();
            segments.sort_by(|a, b| a[0].total_cmp(&b[0]));
            overlaps += segments.windows(2).any(|s| s[1][0] < s[0][1]) as u32;
            let map = SyncMap { kind: "sponsorblock".into(), segments: segments.clone(), ..SyncMap::default() };
            let mut sung = 0.0;
            for i in 0..3200 {
                let mv_sec = i as f64 / 10.0;
                let is_covered = segments.iter().any(|[from, end]| mv_sec >= *from && mv_sec < *end);
                let here = map_mv_to_song(mv_sec, Some(&map));
                assert!((here.song_sec - sung).abs() < 0.05 && here.in_offtopic == is_covered, "{segments:?} at {mv_sec}: {here:?}, not {sung}");
                sung += if is_covered { 0.0 } else { 0.1 };
            }
        }
        assert!(overlaps >= 20, "only {overlaps} with overlapping parts");
    }

    #[test]
    fn waits_through_a_story_in_the_middle() {
        let regions = vec![Region { from_mv_sec: 0.0, offset_sec: 10.0 }, Region { from_mv_sec: 100.0, offset_sec: 30.0 }];
        let map = SyncMap { kind: "regions".into(), regions, ..SyncMap::default() };
        let at = |sec| map_mv_to_song(sec, Some(&map));
        assert_eq!(at(5.0), SongTime { song_sec: 0.0, in_offtopic: true });
        assert_eq!(at(60.0), SongTime { song_sec: 50.0, in_offtopic: false });
        assert_eq!(at(90.0), SongTime { song_sec: 70.0, in_offtopic: true });
        assert_eq!(at(101.0), SongTime { song_sec: 71.0, in_offtopic: false });
    }

    #[test]
    fn song_time_never_goes_back() {
        let mut next = random(20261222);
        for round in 0..400 {
            let map = if round % 2 == 0 {
                let mut segments: Vec<[f64; 2]> = (0..4).map(|_| { let a = next(200.0); [a, a + next(60.0)] }).collect();
                segments.sort_by(|a, b| a[0].total_cmp(&b[0]));
                SyncMap { kind: "sponsorblock".into(), segments, ..SyncMap::default() }
            } else {
                let (mut song_at, mut offset) = (0.0, next(40.0));
                let mut regions = vec![Region { from_mv_sec: 0.0, offset_sec: offset }];
                for _ in 0..3 {
                    offset += 0.7 + next(30.0);
                    song_at += 1.0 + next(80.0);
                    regions.push(Region { from_mv_sec: song_at + offset, offset_sec: offset });
                }
                SyncMap { kind: "regions".into(), regions, ..SyncMap::default() }
            };
            let times: Vec<f64> = (0..1200).map(|i| map_mv_to_song(i as f64 * 0.25, Some(&map)).song_sec).collect();
            assert!(times.windows(2).all(|w| w[1] >= w[0] - 1e-9), "{map:?}");
        }
    }

    #[test]
    fn sung_position_grows_and_ends_at_the_word_count() {
        let mut next = random(7);
        for _ in 0..300 {
            let mut at = 0.0;
            let words: Vec<Word> = (0..6).map(|_| {
                at += next(1.0);
                Word { time: at, end: at + if next(1.0) < 0.2 { 0.0 } else { next(1.5) }, text: "x".into() }
            }).collect();
            let positions: Vec<f64> = (0..200).map(|i| sung_position(&words, i as f64 * 0.05)).collect();
            assert!(positions.windows(2).all(|w| w[1] >= w[0]), "{words:?}");
            assert_eq!(positions[199], 6.0);
        }
        assert_eq!(sung_position(&[Word { time: 1.0, end: 2.0, text: "a".into() }], 1.5), 0.5);
    }
}

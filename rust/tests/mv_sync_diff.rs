//! The same inputs must give what the JavaScript version gave (fixtures/mv_sync.json, made by tools/mv_fixtures.js).

mod mv_sync_support;

use lyrics_marquee::mv_sync::*;
use lyrics_marquee::types::{Cancel, Lyrics, Region, Track};
use mv_sync_support::{pcm, song, FakeHttp, TempDir};
use serde_json::Value;
use std::sync::Arc;

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/mv_sync.json")).unwrap()
}

fn num(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap_or_else(|| panic!("no {key} in {value}"))
}

fn chunk(c: &Value) -> Chunk {
    Chunk {
        st_start_sec: num(c, "stStartSec"),
        offset_sec: num(c, "offsetSec"),
        mv_start_sec: num(c, "mvStartSec"),
        correlation: num(c, "correlation"),
        z_score: num(c, "zScore"),
    }
}

fn regions(value: &Value) -> Option<Vec<Region>> {
    serde_json::from_value(value.clone()).unwrap()
}

fn assert_features(found: &Features, expected: &Value, label: &str) {
    assert_eq!(found.frames as f64, num(expected, "frames"), "{label}: frames");
    let values: Vec<f32> = found.data.iter().step_by(211).copied().collect();
    let expected = expected["values"].as_array().unwrap();
    assert_eq!(values.len(), expected.len(), "{label}");
    for (i, (a, b)) in values.iter().zip(expected).enumerate() {
        assert!((*a as f64 - b.as_f64().unwrap()).abs() < 1e-3, "{label}: value {i} is {a}, not {b}");
    }
}

/// See `video` in the script.
fn video(spec: &Value) -> Vec<f32> {
    let [seed, count, intro, cut_at, cut] = ["seed", "count", "intro", "cutAt", "cut"].map(|k| num(spec, k) as usize);
    let st = song(seed as u32, count);
    let scene = song(seed as u32 + 1000, intro.max(cut));
    let mut out = scene[..intro].to_vec();
    out.extend_from_slice(&st[..if cut_at == 0 { count } else { cut_at }]);
    if cut != 0 {
        out.extend_from_slice(&scene[..cut]);
        out.extend_from_slice(&st[cut_at..]);
    }
    out
}

#[test]
fn audio_alignment_matches_javascript() {
    let data = fixtures();
    for spec in data["audio"].as_array().unwrap() {
        let label = format!("seed {}", spec["seed"]);
        let count = num(spec, "count") as usize;
        let st = extract_spectral_flux(&pcm(&song(num(spec, "seed") as u32, count)));
        let mv = extract_spectral_flux(&pcm(&video(spec)));
        assert_features(&st, &spec["st"], &label);
        assert_features(&mv, &spec["mv"], &label);

        let mut chunks = Vec::new();
        for (i, expected) in spec["chunks"].as_array().unwrap().iter().enumerate() {
            let found = align_chunk(&mv, &st, i as f64 * 12.5, 25.0, -12.0, 45.0);
            assert_eq!(found.is_some(), !expected.is_null(), "{label}: chunk {i}");
            if let Some(found) = found {
                let expected = chunk(expected);
                assert_eq!(found, expected, "{label}: chunk {i}");
            }
            chunks.push(found);
        }
        let chunks: Vec<Chunk> = chunks.into_iter().flatten().collect();
        assert_eq!(build_regions_from_chunks(&chunks), regions(&spec["regions"]), "{label}");
    }
}

#[test]
fn regions_match_javascript() {
    for (i, case) in fixtures()["regions"].as_array().unwrap().iter().enumerate() {
        let chunks: Vec<Chunk> = case["chunks"].as_array().unwrap().iter().map(chunk).collect();
        assert_eq!(build_regions_from_chunks(&chunks), regions(&case["regions"]), "case {i}: {}", case["chunks"]);
    }
}

#[test]
fn title_overlap_matches_javascript() {
    for case in fixtures()["titles"].as_array().unwrap() {
        let (a, b) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        let (found, expected) = (compute_title_overlap(a, b), case[2].as_f64().unwrap());
        assert!((found - expected).abs() < 1e-9, "{a:?} / {b:?}: {found}, not {expected}");
    }
}

/// The names on disk are those of the Electron version, so its cache keeps working.
#[test]
fn cache_files_are_named_like_the_javascript_version() {
    for case in fixtures()["cacheKeys"].as_array().unwrap() {
        let dir = TempDir::new();
        let key = case["key"].as_str().unwrap();
        std::fs::write(dir.0.join(format!("{key}.json")), r#"{"kind":"regions","method":"youtube-cc","videoId":"kept","regions":[{"fromMvSec":0,"offsetSec":7}],"summaryOffsetSec":7}"#).unwrap();
        let service = MvSync::new(Arc::new(FakeHttp::new(|_| panic!("the answer is in the cache"))), Some(dir.0.clone()), None);
        let duration = num(case, "duration");
        // A duration of 0 is never analysed, so there is nothing to look up
        if duration == 0.0 {
            continue;
        }
        let track = Track {
            raw_title: case["rawTitle"].as_str().unwrap().into(),
            duration: Some(duration),
            has_accurate_timestamp: true,
            ..Track::default()
        };
        let lyrics = Lyrics { duration: Some(duration - 10.0), synced_lines: vec![Default::default()], ..Lyrics::default() };
        let found = service.resolve(&track, &lyrics, &Cancel::new(), false).unwrap();
        assert_eq!(found.map(|m| m.video_id).as_deref(), Some("kept"), "{track:?}");
    }
}

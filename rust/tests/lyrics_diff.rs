//! Judging, reading and fitting lyrics against what the JavaScript version answers (tools/gen_lyrics_fixtures.js).

use lyrics_marquee::chinese::{to_simplified, to_traditional};
use lyrics_marquee::lyrics_service::{parse_lrc, score_candidate, Candidate, Query};
use lyrics_marquee::types::{Line, Reading, Track, Word};
use lyrics_marquee::word_lyrics::files::{parse_lyricsfile, parse_ttml};
use lyrics_marquee::word_lyrics::fit::{convert_line, find_offset, is_word_level};
use serde_json::{json, Value};
use std::io::Read;

fn load(file: &str) -> Value {
    let packed = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut text = String::new();
    flate2::read::GzDecoder::new(&packed[..]).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").into()
}

fn lines(v: &Value) -> Vec<Line> {
    let word = |w: &Value| Word { time: w[0].as_f64().unwrap(), end: w[1].as_f64().unwrap(), text: text(&w[2]) };
    v.as_array().unwrap().iter().map(|l| Line {
        time: l[0].as_f64().unwrap(),
        end: l[1].as_f64(),
        text: text(&l[2]),
        words: l[3].as_array().map(|all| all.iter().map(word).collect()),
    }).collect()
}

fn track(v: &Value) -> Track {
    let reading = |r: &Value| Reading { artist: text(&r["artist"]), title: text(&r["title"]) };
    Track {
        title: text(&v["title"]),
        artist: text(&v["artist"]),
        raw_title: text(&v["rawTitle"]),
        raw_artist: text(&v["rawArtist"]),
        duration: v["duration"].as_f64(),
        is_manual: v["isManual"] == true,
        alternates: v["alternates"].as_array().unwrap().iter().map(reading).collect(),
        ..Track::default()
    }
}

/// Runs all cases of one kind and shows the first few that are different.
fn compare(cases: &Value, kind: &str, answer: impl Fn(&Value) -> (Value, Value)) {
    let cases = cases[kind].as_array().unwrap();
    assert!(cases.len() >= 1000, "{kind}: only {} cases", cases.len());
    let wrong: Vec<String> = cases.iter().filter_map(|case| {
        let (ours, theirs) = answer(case);
        (ours != theirs).then(|| format!("{case}\n   here: {ours}\n   JavaScript: {theirs}"))
    }).collect();
    assert!(wrong.is_empty(), "{kind}: {} of {} differ\n{}", wrong.len(), cases.len(), wrong[..wrong.len().min(3)].join("\n"));
}

/// Lines in a form that does not care whether a time was written 1 or 1.0.
fn shown(lines: &[Line]) -> Value {
    json!(lines.iter().map(|l| json!([l.time, l.end, l.text, l.words.as_ref().map(|all| all.iter().map(|w| json!([w.time, w.end, w.text])).collect::<Vec<_>>())])).collect::<Vec<_>>())
}

fn check(file: &str) {
    let cases = load(file);
    compare(&cases, "scores", |c| (json!(score_candidate(&Candidate::from_record(&c[1]), &Query::new(&track(&c[0])))), json!(c[2].as_f64())));
    compare(&cases, "lrc", |c| (shown(&parse_lrc(c[0].as_str().unwrap())), shown(&lines(&c[1]))));
    // serde_json may read the last digit of a number differently: compare microseconds
    let rounded = |sec: Option<f64>| json!(sec.map(|s| (s * 1e6).round() as i64));
    compare(&cases, "offsets", |c| (rounded(find_offset(&lines(&c[0]), &lines(&c[1]))), rounded(c[2].as_f64())));
    compare(&cases, "levels", |c| (json!(is_word_level(&lines(&c[0]))), c[1].clone()));
    compare(&cases, "ttml", |c| (shown(&parse_ttml(c[0].as_str().unwrap())), shown(&lines(&c[1]))));
    compare(&cases, "yaml", |c| (shown(&parse_lyricsfile(c[0].as_str().unwrap())), shown(&lines(&c[1]))));
    compare(&cases, "convert", |c| {
        let convert: &dyn Fn(&str) -> String = if c[1] == true { &|t| to_simplified(t).into() } else { &|t| to_traditional(t).into() };
        (shown(&[convert_line(&lines(&c[0])[0], convert)]), shown(&lines(&c[2])))
    });
}

#[test]
fn lyrics_are_judged_like_in_javascript() {
    check(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lyrics_cases.json.gz"));
}

/// `node tools/gen_lyrics_fixtures.js 20000 && cargo test --test lyrics_diff -- --ignored`
#[test]
#[ignore]
fn lyrics_are_judged_like_in_javascript_at_length() {
    check(concat!(env!("CARGO_MANIFEST_DIR"), "/target/lyrics_big.json.gz"));
}

//! Judging, reading and fitting lyrics gives the answers that were written down (see golden/mod.rs).

mod golden;

use lyrics_marquee::chinese::{to_simplified, to_traditional};
use lyrics_marquee::lyrics_service::{parse_lrc, score_candidate, Candidate, Query};
use lyrics_marquee::types::{Line, Reading, Track, Word};
use lyrics_marquee::word_lyrics::files::{parse_lyricsfile, parse_ttml};
use lyrics_marquee::word_lyrics::fit::{convert_line, find_offset, is_word_level};
use serde_json::{json, Value};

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

fn shown(lines: &[Line]) -> Value {
    json!(lines.iter().map(|l| json!([l.time, l.end, l.text, l.words.as_ref().map(|all| all.iter().map(|w| json!([w.time, w.end, w.text])).collect::<Vec<_>>())])).collect::<Vec<_>>())
}

/// How many inputs each kind of case has, and the answer to them.
type Kind = (&'static str, usize, fn(&[Value]) -> Value);

const KINDS: [Kind; 7] = [
    ("scores", 2, |c| json!(score_candidate(&Candidate::from_record(&c[1]), &Query::new(&track(&c[0]))))),
    ("lrc", 1, |c| shown(&parse_lrc(c[0].as_str().unwrap()))),
    ("offsets", 2, |c| json!(find_offset(&lines(&c[0]), &lines(&c[1])))),
    ("levels", 1, |c| json!(is_word_level(&lines(&c[0])))),
    ("ttml", 1, |c| shown(&parse_ttml(c[0].as_str().unwrap()))),
    ("yaml", 1, |c| shown(&parse_lyricsfile(c[0].as_str().unwrap()))),
    ("convert", 2, |c| {
        let convert: &dyn Fn(&str) -> String = if c[1] == true { &|t| to_simplified(t).into() } else { &|t| to_traditional(t).into() };
        shown(&[convert_line(&lines(&c[0])[0], convert)])
    }),
];

#[test]
fn lyrics_are_judged_as_before() {
    const FILE: &str = "lyrics_cases.json.gz";
    let mut cases = golden::load(FILE);
    let mut differences = vec![];
    for (kind, inputs, answer) in KINDS {
        let (known, different) = golden::compare(&cases[kind], inputs, |c| vec![answer(c)]);
        cases[kind] = known;
        differences.extend(different.into_iter().map(|d| format!("{kind}: {d}")));
    }
    golden::settle(FILE, &cases, &differences);
}

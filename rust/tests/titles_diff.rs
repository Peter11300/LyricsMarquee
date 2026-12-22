//! The title functions against what the JavaScript version answers (tools/gen_title_fixtures.js).

use std::io::Read;

use lyrics_marquee::track_parser::*;
use lyrics_marquee::title_cleaner::strip_noise;
use lyrics_marquee::types::Reading;
use serde_json::{json, Value};

const DURATIONS: [Option<f64>; 7] = [None, Some(0.0), Some(200.0), Some(720.0), Some(720.5), Some(3600.0), Some(f64::NAN)];
const SOURCES: [&str; 5] = ["", "Chrome", "Spotify", "YT Music", "Edge"];

fn parsed(title: &str, channel: &str, trust: bool) -> Value {
    let p = parse_track_metadata(title, channel, trust);
    let pair = |r: &Reading| json!([r.artist, r.title]);
    json!([p.title, p.artist, p.alternates.iter().map(pair).collect::<Vec<_>>()])
}

/// The same answers in the same order as the generator writes them.
fn answers(title: &str, channel: &str) -> [(&'static str, Value); 12] {
    let non_music: String = SOURCES
        .iter()
        .flat_map(|source| DURATIONS.iter().map(move |&d| if is_likely_non_music(title, channel, d, source) { '1' } else { '0' }))
        .collect();
    [
        ("parse", parsed(title, channel, false)),
        ("parse, trusted", parsed(title, channel, true)),
        ("name_variants(title)", json!(name_variants(title))),
        ("artist_variants(channel)", json!(artist_variants(channel))),
        ("artist_variants(title)", json!(artist_variants(title))),
        ("name_variants(channel)", json!(name_variants(channel))),
        ("strip_noise(title)", json!(strip_noise(title))),
        ("strip_noise(channel)", json!(strip_noise(channel))),
        ("is_cover_title", json!(is_cover_title(title))),
        ("is_label_channel", json!(is_label_channel(channel))),
        ("is_music_player", json!(is_music_player(channel))),
        ("is_likely_non_music", json!(non_music)),
    ]
}

fn compare(packed: &[u8]) {
    let mut text = String::new();
    flate2::read::GzDecoder::new(packed).read_to_string(&mut text).expect("gzip");
    let cases: Vec<Vec<Value>> = serde_json::from_str(&text).expect("json");
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let differences: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|first| {
                let cases = &cases;
                scope.spawn(move || {
                    let mut found = Vec::new();
                    for case in cases.iter().skip(first).step_by(threads) {
                        let (title, channel) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
                        for ((name, ours), theirs) in answers(title, channel).into_iter().zip(&case[2..]) {
                            if ours != *theirs {
                                found.push(format!("{name} of {title:?} by {channel:?}\n  rust {ours}\n  js   {theirs}"));
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    let shown = differences.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
    assert!(differences.is_empty(), "{} differences in {} cases:\n{shown}", differences.len(), cases.len());
}

#[test]
fn gives_what_the_javascript_version_gives() {
    compare(include_bytes!("fixtures/titles_cases.json.gz"));
}

#[test]
fn gives_what_the_javascript_version_gives_for_many_more_titles() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/target/titles_big.json.gz");
    match std::fs::read(path) {
        Ok(packed) => compare(&packed),
        Err(_) => eprintln!("SKIPPED: no {path}; write it with `node rust/tools/gen_title_fixtures.js 200000`"),
    }
}

#[test]
fn empty_texts_and_lock_keys() {
    assert_eq!(parse_track_metadata("", "", false), Parsed::default());
    assert_eq!(parse_track_metadata("", "", true), Parsed::default());
    assert!(name_variants("").is_empty() && artist_variants("").is_empty());
    assert_eq!(strip_noise(""), "");
    assert!(!is_cover_title("") && !is_label_channel("") && !is_music_player(""));
    assert!(!is_likely_non_music("", "", None, ""));
    assert!(!manual_lock_released("陳粒::果實", "陳粒::果實"), "same song keeps the manual lyrics");
    assert!(!manual_lock_released("陳粒::果實", ""), "nothing detected keeps the manual lyrics");
    assert!(manual_lock_released("陳粒::果實", "周杰倫::晴天"), "a different song goes back to automatic detection");
    assert!(manual_lock_released("", "周杰倫::晴天"), "searched with nothing playing: the first detected song takes over");
    assert!(!manual_lock_released("", ""));
}

#[test]
fn any_text_is_read_without_failing() {
    for piece in ["(", "【", "⿰", "'a ", "《", " - ", "| ", "#", "𠮷", "cover ", "電影《"] {
        let title = piece.repeat(400);
        let parsed = parse_track_metadata(&title, &title, false);
        assert!(parsed.alternates.len() <= 10, "{piece}");
    }
}

/// A web page chooses its own title; running out of stack would end the program.
#[test]
fn brackets_nested_without_end_do_not_overflow() {
    let title = format!("{}晴天{}", "【".repeat(20_000), "】".repeat(20_000));
    assert!(strip_noise(&title).contains("晴天"));
}

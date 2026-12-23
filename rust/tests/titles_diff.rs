//! The title functions give the answers that were written down (see golden/mod.rs).

mod golden;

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

/// In the order of the file.
fn answers(title: &str, channel: &str) -> [Value; 12] {
    let non_music: String = SOURCES
        .iter()
        .flat_map(|source| DURATIONS.iter().map(move |&d| if is_likely_non_music(title, channel, d, source) { '1' } else { '0' }))
        .collect();
    [
        parsed(title, channel, false),
        parsed(title, channel, true),
        json!(name_variants(title)),
        json!(artist_variants(channel)),
        json!(artist_variants(title)),
        json!(name_variants(channel)),
        json!(strip_noise(title)),
        json!(strip_noise(channel)),
        json!(is_cover_title(title)),
        json!(is_label_channel(channel)),
        json!(is_music_player(channel)),
        json!(non_music),
    ]
}

#[test]
fn titles_are_read_as_before() {
    const FILE: &str = "titles_cases.json.gz";
    let (cases, differences) = golden::compare(&golden::load(FILE), 2, |c| answers(c[0].as_str().unwrap(), c[1].as_str().unwrap()).into());
    golden::settle(FILE, &cases, &differences);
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

//! Titles are written by people. Every title bug so far had the same shape: a singer and a song were written in a way
//! nobody expected. So known names are written in every known way, with every known kind of noise, and read back; and
//! what is right was told by people, not by this program.

use crate::chinese::to_simplified;
use crate::lyrics_service::{score_candidate, Candidate, Query};
use crate::mv_sync::compute_title_overlap;
use crate::testing::random;
use crate::title_cleaner::strip_noise;
use crate::track_parser::{artist_variants, is_likely_non_music, name_variants, parse_track_metadata};
use crate::types::Track;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

const SINGERS: [&str; 11] = ["陳粒", "老王樂隊", "周杰倫", "拍謝少年", "米津玄師", "Hello Nico", "deca joins", "YOASOBI", "IU", "Taylor Swift", "9m88"];
/// The first ones contain the very words that are removed as noise.
const SONGS: [&str; 19] = [
    "Just Dance", "Lost in Translation", "The Last Performance", "I Knew I Loved You", "Live Forever", "Video Games", "Piano Man", "Break My Cover", "Stay With Me", "果實", "花", "安九", "群青",
    "那些失眠的夜", "望時間會留", "Shape of You", "Love Story", "above the time", "FOCUS",
];
const LABELS: [&str; 6] = ["黑市音樂", "華研國際", "HYBE LABELS", "JYP Entertainment", "THE FIRST TAKE", "CST Music Channel"];
const WORKS: [&str; 4] = ["《棋魂》片尾曲", "(電影《太空潛航者》主題曲)", "TVアニメ『ブルーロック』主題歌", "【三立八點檔『炮仔聲』片頭曲】"];
const NOISE: [&str; 12] = ["", " Official Music Video", " (Official Music Video)", "【動態歌詞Lyrics】", "【高音質 動態歌詞 Lyrics】", " [Official MV]", " 官方MV", " M/V", "（官方完整版）", " #翻唱 #新歌", " 🎵", " - YouTube"];

const WRITTEN: [&str; 14] = [
    "SINGER - SONG", "SINGER – SONG", "SINGER《SONG》", "SINGER〈SONG〉", "SINGER【SONG】", "SINGER「SONG」", "SINGER \"SONG\"", "SINGER 'SONG'", "SINGER｜SONG", "SINGER _ SONG", "SINGER l SONG", "SONG / SINGER",
    "SINGER - SONG『一個人走在路上，想起了你』", "(3) SINGER - SONG",
];

struct Dice(Box<dyn FnMut(f64) -> f64>);
impl Dice {
    fn new(seed: u64) -> Self {
        Self(Box::new(random(seed)))
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.0)(n as f64) as usize).min(n - 1)
    }
    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

fn rows(text: &str) -> Vec<Value> {
    serde_json::from_str(text).unwrap()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

#[test]
fn a_singer_and_a_song_written_in_any_known_way_are_read_back() {
    let mut dice = Dice::new(1);
    let mut used = [0; WRITTEN.len()];
    for _ in 0..6000 {
        let (singer, song, how) = (dice.pick(&SINGERS), dice.pick(&SONGS), dice.below(WRITTEN.len()));
        let channel = if dice.below(LABELS.len() + 1) == 0 { singer } else { dice.pick(&LABELS) };
        let work = if dice.below(4) == 0 { format!(" {}", dice.pick(&WORKS)) } else { String::new() };
        let title = WRITTEN[how].replace("SINGER", singer).replace("SONG", song) + &work + dice.pick(&NOISE);
        let read = parse_track_metadata(&title, channel, false);
        assert_eq!((read.artist.as_str(), read.title.as_str()), (singer, song), "{title:?} by {channel}");
        assert_eq!(strip_noise(&strip_noise(&title)), strip_noise(&title), "cleaned twice gives something else");
        used[how] += 1;
    }
    assert!(used.iter().all(|n| *n > 50), "{used:?}");
}

#[test]
fn what_a_music_player_or_the_user_says_is_taken_literally() {
    for singer in SINGERS {
        for song in SONGS.into_iter().chain(["#SELFIE", "Clean", "Cover Me", "Lyrics", "Audio", "(Everything I Do) I Do It For You", "Lost - In Space", "HD"]) {
            let read = parse_track_metadata(song, singer, true);
            assert_eq!(read.artist, singer);
            assert!(read.title == song || read.alternates.iter().any(|a| a.title == song), "{song:?} became {read:?}");
        }
    }
}

#[test]
fn something_is_left_of_every_title() {
    let pieces: Vec<&str> = "《 》 〈 〉 【 】 「 」 『 』 [ ] ( ) \" ' | / - – _ l I # @ ♪ a 花 ア 이 MV Official 主題曲 feat. TVアニメ \u{200b} 🎵 ((((( 『『『".split(' ').chain([" ", "  ", "- - -"]).collect();
    let mut dice = Dice::new(2);
    for _ in 0..3000 {
        let title: String = (0..dice.below(61)).map(|_| dice.pick(&pieces)).collect();
        let short: String = title.chars().take(20).collect();
        let read = parse_track_metadata(&title, dice.pick(&["", "頻道", &short]), false);
        assert!(!read.title.trim().is_empty() || !title.chars().any(char::is_alphanumeric), "nothing left of {title:?}");
        is_likely_non_music(&title, "頻道", dice.pick(&[None, Some(200.0), Some(f64::NAN)]), "Chrome");
    }
}

/// Each with the singer and the song a person expects.
#[test]
fn titles_people_have_checked_are_read_right() {
    let rows = rows(include_str!("../tests/data/known_titles.json"));
    assert!(rows.len() > 90);
    let wrong: Vec<String> = rows.iter().filter_map(|r| {
        let read = parse_track_metadata(text(&r[0]), text(&r[1]), r[2] == true);
        (read.artist != text(&r[3]) || read.title != text(&r[4])).then(|| format!("{} -> {} / {}, not {} / {}", r[0], read.artist, read.title, r[3], r[4]))
    }).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Which of the two is the singer cannot be told: the other way round is tried as well
    for (title, channel, artist, song) in [
        ("Needed Me - Rihanna", "Scalez Pro", "Rihanna", "Needed Me"), ("Bohemian Rhapsody - Remastered 2011", "Queen", "Queen", "Bohemian Rhapsody"),
        ("沒什麼大不了 no biggie (feat. 茄子蛋阿斌) - Kimberley Chen 陳芳語｜Official Music Video", "Kimberley Chen", "Kimberley Chen", "沒什麼大不了"),
    ] {
        let read = parse_track_metadata(title, channel, false);
        assert!((read.artist == artist && read.title == song) || read.alternates.iter().any(|a| a.artist == artist && a.title == song), "{title}: {read:?}");
    }
}

/// 666 titles from YouTube: [title, channel, accepted singers, accepted songs], labelled by somebody who did not know
/// this program. Titles that do not say who sings are corrected later, by the lyrics that are found.
#[test]
fn real_titles_are_not_read_worse_than_before() {
    const AT_LEAST: usize = 591;
    let plain = |s: &str| -> String { to_simplified(s).nfkc().collect::<String>().to_lowercase().replace('妳', "你").chars().filter(|c| c.is_alphanumeric()).collect() };
    let matches = |variants: fn(&str) -> Vec<String>, got: &str, accepted: &Value| {
        let names: Vec<String> = variants(got).iter().map(|n| plain(n)).collect();
        let accepted: Vec<&str> = accepted.as_array().unwrap().iter().map(text).collect();
        if accepted.iter().any(|a| variants(a).iter().map(|n| plain(n)).any(|n| !n.is_empty() && names.contains(&n))) {
            return true;
        }
        // Several accepted names written together: "黄霄雲 刘端端", "一九四五 1945"
        let mut parts: Vec<String> = accepted.iter().map(|a| plain(a)).filter(|a| !a.is_empty()).collect();
        parts.sort_by_key(|p| std::cmp::Reverse(p.chars().count()));
        !plain(got).is_empty() && parts.iter().fold(plain(got), |rest, part| rest.replace(part, "")).is_empty()
    };
    let rows = rows(include_str!("../tests/data/real_titles.json"));
    let right = rows.iter().filter(|r| {
        let read = parse_track_metadata(text(&r[0]), text(&r[1]), false);
        matches(name_variants, &read.title, &r[3]) && (r[2].as_array().unwrap().is_empty() || matches(artist_variants, &read.artist, &r[2]))
    }).count();
    assert!(right >= AT_LEAST, "{right} of {} are read right, it was {AT_LEAST}", rows.len());
    assert!(right <= AT_LEAST + 5, "{right} of {} by now: raise AT_LEAST", rows.len());
}

#[test]
fn a_length_that_fits_worse_never_scores_higher() {
    let mut dice = Dice::new(3);
    for _ in 0..400 {
        let (singer, song, length) = (dice.pick(&SINGERS[..5]), dice.pick(&SONGS), 120 + dice.below(180));
        let track = Track { title: song.into(), artist: singer.into(), raw_title: format!("{singer} - {song}"), duration: Some(length as f64), ..Track::default() };
        let score = |artist: &str, length: usize| {
            score_candidate(&Candidate::from_record(&json!({ "trackName": song, "artistName": artist, "duration": length, "syncedLyrics": "[00:01.00]a" })), &Query::new(&track))
        };
        let exact = score(singer, length);
        assert!(exact >= 95.0, "{singer} {song}: {exact}");
        assert!(exact >= score(singer, length + 1 + dice.below(90)));
        assert!(score(dice.pick(&["李榮浩", "鄧紫棋", "Adele"]), length + 5 + dice.below(86)) < 0.0);
    }
}

#[test]
fn the_right_title_of_a_singer_wins_whatever_noise_is_around_it() {
    for singer in SINGERS {
        for (i, right) in SONGS.iter().enumerate() {
            let wanted = format!("{singer} - {right} Official Music Video");
            let overlap = |song: &str| compute_title_overlap(&format!("{singer}《{song}》Official MV"), &wanted);
            for wrong in SONGS.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, s)| s) {
                assert!(overlap(right) > overlap(wrong), "{singer}: {right} / {wrong}");
            }
        }
    }
}

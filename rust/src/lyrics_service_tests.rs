use super::*;
use crate::testing::{answer, random, FakeHttp};
use crate::track_parser::parse_track_metadata;
use crate::user_file::tests::TempDir;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

fn service(http: &Arc<FakeHttp>, dir: Option<&TempDir>) -> LyricsService {
    LyricsService::new(Arc::new(Lrclib::new(http.clone())), dir.map(|d| d.0.clone()))
}

fn reading(artist: &str, title: &str) -> Reading {
    Reading { artist: artist.into(), title: title.into() }
}

fn parsed(title: &str, channel: &str, duration: f64) -> Track {
    let read = parse_track_metadata(title, channel, false);
    Track { title: read.title, artist: read.artist, alternates: read.alternates, raw_title: title.into(), raw_artist: channel.into(), duration: Some(duration), ..Track::default() }
}

const LRC: &str = "[00:10.00]甲\n[00:11.00]乙\n[00:12.00]丙\n[00:13.00]丁";

fn song() -> Track {
    Track { title: "果實".into(), artist: "陳粒".into(), raw_title: "陳粒 - 果實".into(), duration: Some(262.0), ..Track::default() }
}
fn synced() -> Value {
    json!({ "trackName": "果實", "artistName": "陳粒", "duration": 262, "syncedLyrics": LRC })
}
fn plain() -> Value {
    json!({ "trackName": "果實", "artistName": "陳粒", "duration": 262, "plainLyrics": "甲\n乙" })
}
fn network_down() -> Result<crate::http::Response, Error> {
    Err(Error::Failed("fetch failed".into()))
}
fn is_exact(url: &str) -> bool {
    url.contains("/get?")
}

#[test]
fn reads_lines_with_one_or_several_times() {
    let lines = parse_lrc("[ti:x]\n[00:05.50]First line\n[00:12.00][01:02.25]Chorus line\r\n[00:20.100]Second <00:21.00>verse\n[00:30]\n[00:31.0]");
    let read: Vec<(f64, &str)> = lines.iter().map(|l| (l.time, l.text.as_str())).collect();
    assert_eq!(read, [(5.5, "First line"), (12.0, "Chorus line"), (20.1, "Second verse"), (30.0, ""), (62.25, "Chorus line")]);
}

#[test]
fn timed_lines_come_out_in_order_and_complete() {
    let mut next = random(3);
    for _ in 0..300 {
        let mut times: Vec<u32> = (0..1 + next(39.0) as usize).map(|_| next(59999.0) as u32).collect();
        times.sort();
        times.dedup();
        let mut rows: Vec<String> = times.iter().map(|t| format!("[{:02}:{:02}.{:02}]line {t}", t / 6000, t / 100 % 60, t % 100)).collect();
        rows.sort_by_key(|r| sha1_hex(r)); // any order
        let lines = parse_lrc(&rows.join("\n"));
        assert_eq!(lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>(), times.iter().map(|t| format!("line {t}")).collect::<Vec<_>>());
        assert!(lines.iter().zip(&times).all(|(l, t)| (l.time - *t as f64 / 100.0).abs() < 1e-6));
    }
}

#[test]
fn synced_lyrics_of_the_right_song_win() {
    let query = Query { title: "晴天".into(), artist: "周杰倫".into(), duration: Some(269.0), ..Query::default() };
    let right = Candidate { track_name: "晴天", artist_name: "周杰伦", duration: Some(269.0), has_synced: true, ..Candidate::default() };
    let only_plain = Candidate { has_synced: false, has_plain: true, ..right };
    let other_song = Candidate { track_name: "稻香", duration: Some(220.0), ..right };
    assert!(score_candidate(&right, &query) > score_candidate(&only_plain, &query));
    assert!(score_candidate(&other_song, &query) < 0.0);
    assert!(score_candidate(&Candidate { has_synced: false, ..right }, &query) < 0.0, "a record without lyrics");
}

#[test]
fn another_singer_with_another_length_is_never_used() {
    let mut next = random(11);
    for _ in 0..200 {
        for (singer, other) in [("周杰倫", "李榮浩"), ("陳粒", "Adele"), ("Ed Sheeran", "鄧紫棋")] {
            for title in ["晴天", "告白氣球", "Shape of You"] {
                let duration = (120.0 + next(180.0)).round();
                let query = Query { title: title.into(), artist: singer.into(), duration: Some(duration), context: normalize_for_compare(&format!("{singer}{title}")), ..Query::default() };
                let score = |artist_name, length| score_candidate(&Candidate { track_name: title, artist_name, duration: Some(length), has_synced: true, ..Candidate::default() }, &query);
                assert!(score(other, duration + 5.0 + next(85.0)) < 0.0, "{title} by {other} taken for {singer}");
                assert!(score(singer, duration) >= CONFIDENT_SCORE);
                assert!(score(singer, duration) >= score(singer, duration + 1.0 + next(90.0)));
            }
        }
    }
}

#[test]
fn too_many_requests_stops_the_questions_and_is_not_remembered() {
    let http = FakeHttp::new(|_| answer(429, ""));
    let svc = service(&http, None);
    let track = Track { title: "Needed Me - Rihanna".into(), artist: "Scalez Pro".into(), alternates: vec![reading("Rihanna", "Needed Me")], ..Track::default() };
    assert_eq!(svc.fetch(&track, false, false, &Cancel::new()), Err(Error::Unavailable));
    assert_eq!(http.count(""), 1);
    assert_eq!(svc.fetch(&track, false, false, &Cancel::new()), Err(Error::Unavailable));
    assert_eq!(http.count(""), 1, "the wait applies to the next song too");
}

#[test]
fn whatever_was_down_the_song_is_looked_up_again_once_lrclib_is_back() {
    for exact in ["nothing", "down"] {
        for search in ["synced", "plain", "nothing", "down"] {
            let label = format!("exact lookup {exact}, search {search}");
            let dir = TempDir::new();
            let http = FakeHttp::new(move |url| match if is_exact(url) { exact } else { search } {
                "synced" => answer(200, json!([synced()]).to_string()),
                "plain" => answer(200, json!([plain()]).to_string()),
                "down" => network_down(),
                _ if is_exact(url) => answer(404, ""),
                _ => answer(200, "[]"),
            });
            let svc = service(&http, Some(&dir));
            let any_down = exact == "down" || search == "down";
            match svc.fetch(&song(), false, false, &Cancel::new()) {
                Ok(Some(found)) => assert_eq!((found.has_synced(), found.has_plain()), (search == "synced", search == "plain"), "{label}"),
                Ok(None) => assert!(!any_down, "{label}"),
                Err(err) => assert!(any_down && err == Error::Unavailable, "{label}"),
            }

            // Everything is back; what the program remembers from this run stays
            let back = FakeHttp::new(|url| if is_exact(url) { answer(404, "") } else { answer(200, json!([synced()]).to_string()) });
            let later = LyricsService { lrclib: Arc::new(Lrclib::new(back.clone())), cache_dir: svc.cache_dir, not_found: svc.not_found };
            let after = later.fetch(&song(), false, false, &Cancel::new()).unwrap();
            if search != "synced" && any_down {
                assert!(after.is_some_and(|l| l.has_synced()), "{label}: not looked up again");
            } else {
                assert_eq!(back.count(""), 0, "{label}: should have been remembered");
            }
        }
    }
}

#[test]
fn a_dead_lrclib_is_given_up_after_two_failures() {
    let http = FakeHttp::new(|_| network_down());
    let alternates = ["一", "二", "三", "四", "五"].map(|a| reading(a, "果實")).to_vec();
    assert_eq!(service(&http, None).fetch(&Track { alternates, ..song() }, false, false, &Cancel::new()), Err(Error::Unavailable));
    assert_eq!(http.count(""), 2);
}

/// Finds like LRCLIB does: every word of the question is a word of the record, in any order. 華語 has no spaces, so a whole name is one word.
fn database(records: &'static [(&'static str, &'static str, f64)]) -> Arc<FakeHttp> {
    let words = |text: &str| text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    FakeHttp::new(move |url| {
        let Some((_, question)) = url.split_once("/search?q=") else { return answer(404, "") };
        let question = words(&percent_encoding::percent_decode_str(&question.replace('+', " ")).decode_utf8_lossy());
        let fits = |(artist, title, _): &&(&str, &str, f64)| question.iter().all(|w| words(&format!("{artist} {title}")).contains(w));
        let found: Vec<Value> = records.iter().filter(fits).map(|(artist, title, duration)| json!({ "trackName": title, "artistName": artist, "duration": duration, "syncedLyrics": LRC })).collect();
        answer(200, Value::from(found).to_string())
    })
}

#[test]
fn a_title_with_more_than_the_name_of_the_song_still_finds_it() {
    let http = database(&[
        ("曾沛慈", "多年後", 262.0), ("魚丁糸", "Sorry 青春", 259.0), ("吴青峰", "起风了", 312.0), ("Jody Chiang", "無情人請你離開", 290.0),
        ("TroutFresh", "保持帥哥", 180.0), ("五月天", "最好的", 200.0), ("別人", "跳上月球", 100.0), ("Eve", "多年", 262.0),
    ]);
    let found = |title: &str, channel: &str, duration: f64| {
        service(&http, None).fetch(&parsed(title, channel, duration), false, false, &Cancel::new()).unwrap().map(|l| l.track_name)
    };
    assert_eq!(found("曾沛慈 Pets Tseng - 多年後 Years Later (官方版MV) - 緯來戲劇台韓劇「沒關係，是愛情啊」片頭曲", "福茂唱片", 264.0).as_deref(), Some("多年後"));
    assert_eq!(found("魚丁糸 oaeen【Sorry 青春 Sorry for Youth】 Official Music Video", "sodagreen_aka_oaeen", 259.0).as_deref(), Some("Sorry 青春"));
    assert_eq!(found("吳青峰 - 起風了【高音質動態歌詞 Lyrics】♪ 以愛之名 你還願意嗎", "夢夢", 314.0).as_deref(), Some("起风了"));
    assert_eq!(found("江蕙 Jody Chiang - 無情人 請你離開 (official官方完整版MV)", "Timeless Music", 291.0).as_deref(), Some("無情人請你離開"));
    assert_eq!(found("SｍashRegz - Trout Fresh/呂士軒 - 保持帥哥 (Official Music Video)", "SmashRegz", 180.0).as_deref(), Some("保持帥哥"));
    // Only a part of the name, or somebody else's song of that name
    assert_eq!(found("康姆士COM'Z - 跳上月球 Jump to the Moon (Official Video)", "康姆士樂團", 284.0), None);
    assert_eq!(found("曾沛慈 - 多年 以後的我們", "福茂唱片", 264.0), None);
}

#[test]
fn short_names_leave_room_for_the_other_questions() {
    let asks = |title: &str, channel: &str, question: &str| {
        let http = database(&[]);
        assert_eq!(service(&http, None).fetch(&parsed(title, channel, 200.0), false, false, &Cancel::new()), Ok(None));
        let calls = http.calls.lock().unwrap();
        let asked: Vec<String> = calls.iter().map(|url| percent_encoding::percent_decode_str(&url.replace('+', " ")).decode_utf8_lossy().into_owned()).collect();
        assert!(asked.iter().any(|url| url.ends_with(&format!("search?q={question}"))), "{question} in {asked:#?}");
    };
    asks("米津玄師 Kenshi Yonezu - 夢 花火 Dream Fireworks", "米津玄師", "Kenshi Yonezu Dream Fireworks");
    asks("周華健 Emil Chau - 朋友 今晚 別走 Friends", "滾石唱片", "Emil Chau Friends");
    asks("江蕙 Jody Chiang - 無情人 請你離開", "Timeless Music", "無情人 請你離開");
    asks("Eve - 君と時々 雨のち晴れ", "Eve", "君と時々");
}

#[test]
fn the_same_words_are_asked_once() {
    let http = database(&[]);
    let track = parsed("陳粒 - 果實", "Music in the Air", 262.0);
    assert!(track.alternates.contains(&reading("果實", "陳粒")), "read both ways");
    assert_eq!(service(&http, None).fetch(&track, false, false, &Cancel::new()), Ok(None));
    let asked: Vec<Vec<char>> = http.calls.lock().unwrap().iter().filter_map(|url| url.split_once("search?q=")).map(|(_, q)| {
        let mut letters: Vec<char> = percent_encoding::percent_decode_str(q).decode_utf8_lossy().chars().filter(|c| c.is_alphanumeric()).collect();
        letters.sort();
        letters
    }).collect();
    assert_eq!(asked.len(), asked.iter().collect::<HashSet<_>>().len(), "{asked:?}");
}

#[test]
fn a_song_nobody_has_is_given_up_politely() {
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    let http = FakeHttp::new(|url| {
        MOST.fetch_max(OPEN.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(5));
        OPEN.fetch_sub(1, Ordering::SeqCst);
        if is_exact(url) { answer(404, "") } else { answer(200, "[]") }
    });
    let alternates = ["一", "二", "三", "四", "五", "六", "七", "八"].map(|a| reading(a, "果實")).to_vec();
    let svc = service(&http, None);
    let track = Track { alternates, ..song() };
    assert_eq!(svc.fetch(&track, false, false, &Cancel::new()), Ok(None));
    let asked = http.count("");
    assert!(MOST.load(Ordering::SeqCst) <= LRCLIB_AT_ONCE && asked <= 1 + MAX_LRCLIB_SEARCHES);
    assert_eq!(svc.fetch(&track, false, false, &Cancel::new()), Ok(None));
    assert_eq!(http.count(""), asked, "remembered until the program ends");
}

#[test]
fn second_best_lyrics_are_shown_but_not_remembered_while_a_source_is_down() {
    let instrumental = json!({ "trackName": "果實", "artistName": "陳粒", "duration": 262, "instrumental": true });
    let live = json!([{ "trackName": "果實 (Live)", "artistName": "陳粒", "duration": 320, "syncedLyrics": LRC }]);
    for (label, exact, search) in [("instrumental", Some(instrumental), None), ("plain", None, Some(json!([plain()]))), ("live version of another length", None, Some(live))] {
        let dir = TempDir::new();
        let http = FakeHttp::new(move |url| match if is_exact(url) { &exact } else { &search } {
            Some(value) => answer(200, value.to_string()),
            None => network_down(),
        });
        assert!(service(&http, Some(&dir)).fetch(&song(), false, false, &Cancel::new()).unwrap().is_some(), "{label}");
        let back = FakeHttp::new(|url| if is_exact(url) { answer(404, "") } else { answer(200, json!([synced()]).to_string()) });
        let later = service(&back, Some(&dir)).fetch(&song(), false, false, &Cancel::new()).unwrap().unwrap();
        assert!(later.has_synced() && later.duration == Some(262.0), "{label}");
    }
}

#[test]
fn a_cancelled_lookup_stops() {
    let cancel = Cancel::new();
    let seen = cancel.clone();
    let http = FakeHttp::new(move |_| {
        seen.cancel();
        network_down()
    });
    assert_eq!(service(&http, None).fetch(&song(), false, false, &cancel), Err(Error::Cancelled));
    assert_eq!(http.count(""), 1);
}

#[test]
fn a_record_with_singer_and_song_swapped_does_not_win() {
    let record = |track: &str, artist: &str| json!({ "trackName": track, "artistName": artist, "duration": 242, "syncedLyrics": LRC });
    let swapped = record("OneRepublic", "If I Lose Myself");
    let right = record("If I Lose Myself", "OneRepublic");
    let all = json!([swapped, right, right, right]).to_string();
    let http = FakeHttp::new(move |url| answer(200, if is_exact(url) { swapped.to_string() } else { all.clone() }));
    let found = service(&http, None).fetch(&parsed("If I Lose Myself - OneRepublic (Lyrics) 🎵", "Pillow", 242.0), false, false, &Cancel::new()).unwrap().unwrap();
    assert_eq!(found.track_name, "If I Lose Myself");
    assert_eq!(found.reading, Some(reading("OneRepublic", "If I Lose Myself")));
}

#[test]
fn of_several_singers_the_one_most_records_agree_on_is_used() {
    let record = |artist: &str| json!({ "trackName": "Golden", "artistName": artist, "duration": 199, "syncedLyrics": LRC });
    let all = json!([record("Mt. Wolf"), record("HUNTR/X"), record("HUNTR/X"), record("HUNTR/X")]).to_string();
    let http = FakeHttp::new(move |url| if is_exact(url) { answer(404, "") } else { answer(200, all.clone()) });
    let track = parsed("‘Golden’ Lyric Video | KPop Demon Hunters | Netflix Family", "Netflix Family", 199.0);
    assert_eq!(service(&http, None).fetch(&track, false, false, &Cancel::new()).unwrap().unwrap().artist_name, "HUNTR/X");
}

/// The names shown after finding `record` for this video.
fn corrected(title: &str, channel: &str, track_name: &str, artist_name: &str, duration: f64) -> Option<Reading> {
    let dir = TempDir::new();
    let all = json!([{ "trackName": track_name, "artistName": artist_name, "duration": duration, "syncedLyrics": LRC }]).to_string();
    let http = FakeHttp::new(move |url| if is_exact(url) { answer(404, "") } else { answer(200, all.clone()) });
    let svc = service(&http, Some(&dir));
    let track = parsed(title, channel, duration);
    let look = || svc.fetch(&track, true, false, &Cancel::new()).unwrap().expect(title).reading;
    let found = look();
    assert_eq!(look(), found, "the same from the cache");
    found
}

#[test]
fn what_was_found_corrects_the_names() {
    let cases = [
        // Nothing in this title says which one is the singer
        ("Santé - ?te 壞特｜Official Lyric Video", "ChynaHouse", "Santé", "坏特 ?te", 214.0, "壞特", "Santé"),
        ("雨爱 (Rainie Love) - Rainie Yang [Ch/Pinyin/Eng Lyrics]", "Exzelyon", "雨愛", "Rainie Yang", 260.0, "Rainie Yang", "雨爱"),
        // The song was found although the title could not be taken apart: its own names are used
        ("伍佰&China Blue 我們註定在一起 HD 官方 MV", "UNIVERSAL MUSIC TAIWAN 環球音樂", "我們註定在一起", "伍佰 & China Blue", 299.0, "伍佰 & China Blue", "我們註定在一起"),
        ("英皇娛樂 許靖韻 Angela Hui《連自己都不夠快樂》(People Pleaser) [Official MV]", "許靖韻「小背心」Angela Hui", "連自己都不夠快樂 (Live)", "許靖韻", 215.0, "許靖韻", "連自己都不夠快樂"),
        ("always be my always - Kimberley Chen 陳芳語 ｜official music video", "Kimberley Chen", "always be my always - Chinese", "Kimberley Chen", 262.0, "Kimberley Chen", "always be my always"),
        ("LISA / 和你在一起 When I'm With You (feat. 泰拉 Tyla) (中字MV)", "台灣索尼音樂 Sony Music Taiwan", "When I'm With You", "LISA Tyla", 173.0, "LISA", "When I'm With You"),
    ];
    for (title, channel, track_name, artist_name, duration, artist, song) in cases {
        assert_eq!(corrected(title, channel, track_name, artist_name, duration), Some(reading(artist, song)), "{title}");
    }
    let of_several = corrected("(G)I-DLE /. Queencard 美麗女王【MV 韓繁中字 Chinese Lyrics】", "JT的翻譯小窩", "퀸카 (Queencard)", "(G)I-DLE", 161.0);
    assert_eq!(of_several.unwrap().title, "Queencard");
}

#[test]
fn names_that_are_right_and_covers_keep_theirs() {
    for (title, channel, track_name, artist_name, duration) in [
        ("RADWIMPS - KANATAHALUKA [Official Music Video]", "RADWIMPS", "RADWIMPS - KANATAHALUKA [Official Music Video]", "RADWIMPS", 397.0),
        ("伍佰   浪人情歌 無損音樂FLAC 歌詞LYRICS 純享", "MusicDelta", "伍佰 - 浪人情歌", "伍佰 - 浪人情歌", 269.0),
        ("Bii畢書盡 & 徐暐翔Vash Hsu《想要保護的 As Long As》Official Music Video", "台灣索尼音樂", "想要保護的", "畢書盡 徐暐翔", 256.0),
        ("陳粒 - 果實", "黑市音樂", "果實", "陳粒", 262.0),
        ("完整版——张惠妹《趁早》空灵女声版，【动态歌词lyrics】#柯唯Chole", "Chole (柯唯)", "趁早", "張惠妹", 322.0),
        ("趙乃吉 - 多想留在你身邊【動態歌詞】翻唱歌曲 (原唱:劉增瞳)", "4K Music Make", "多想留在你身邊", "劉增瞳", 213.0),
    ] {
        assert_eq!(corrected(title, channel, track_name, artist_name, duration), None, "{title}");
    }
}

#[test]
fn a_song_found_by_asking_again_is_no_longer_taken_for_unknown() {
    let (dir, is_there) = (TempDir::new(), Arc::new(AtomicUsize::new(0)));
    let seen = is_there.clone();
    let http = FakeHttp::new(move |url| match seen.load(Ordering::SeqCst) {
        0 if is_exact(url) => answer(404, ""),
        0 => answer(200, "[]"),
        _ => answer(200, if is_exact(url) { synced().to_string() } else { json!([synced()]).to_string() }),
    });
    let svc = service(&http, Some(&dir));
    let look = |bypass_cache| svc.fetch(&song(), false, bypass_cache, &Cancel::new()).unwrap().is_some();
    assert!(!look(false));
    is_there.store(1, Ordering::SeqCst); // somebody added it
    assert!(look(true));
    assert!(look(false), "gone again when the song is played the next time");
}

/// NetEase Cloud Music and QQ Music were removed in 1.4.0: their terms do not allow third-party software to use the
/// service or to copy whole lyrics. A new address has to be checked first, then added here.
/// Lyrics: LRCLIB is open, contributions to AMLL are CC0, Unison allows open-source apps that show the credit.
#[test]
fn no_address_is_asked_that_nobody_has_checked() {
    const CHECKED: [&str; 12] = [
        "api.github.com", "github.com", "lrclib.net", "music.youtube.com", "raw.githubusercontent.com", "sponsor.ajay.app", "unison.betterlyrics.org", "www.gyan.dev", "www.youtube.com",
        // Only in tests
        "evil.example", "example.com", "127.0.0.1",
    ];
    fn look(dir: &std::path::Path, found: &mut Vec<String>) {
        for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                look(&path, found);
                continue;
            }
            let code = std::fs::read_to_string(&path).unwrap();
            let hosts = regex!(r"https?://([A-Za-z0-9.-]+)").captures_iter(&code).map(|m| m[1].to_string());
            let banned = ["163", "qq", "kugou", "kuwo"].map(|name| format!("{name}.com"));
            found.extend(hosts.filter(|h| !CHECKED.contains(&h.as_str())).chain(banned.into_iter().filter(|b| code.contains(b.as_str()))).map(|h| format!("{h} in {}", path.display())));
        }
    }
    let mut found = vec![];
    look(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    assert!(found.is_empty(), "{found:?}");
}

/// Anybody can send lyrics to LRCLIB. One row with 150,000 times would become 150,000 copies of its text.
#[test]
fn lyrics_made_to_fill_the_memory_do_not() {
    let row = format!("{}{}", "[00:01.00]".repeat(5000), "字".repeat(3000));
    let size = |lines: &[Line]| (lines.len(), lines.iter().map(|l| l.text.chars().count()).max().unwrap());
    assert_eq!(size(&parse_lrc(&row)), (MAX_LINES, MAX_LINE_CHARS));
    assert_eq!(size(&parse_lrc(&format!("[00:01.00]{}\n", "字".repeat(3000)).repeat(3000))), (MAX_LINES, MAX_LINE_CHARS));
    let plain = format_lyrics(&json!({ "plainLyrics": format!("{}\n", "字".repeat(3000)).repeat(3000) }), &|s| s.to_string()).plain_lines;
    assert_eq!((plain.len(), plain[0].chars().count()), (MAX_LINES, MAX_LINE_CHARS));
}

#[test]
fn a_japanese_song_keeps_its_own_characters() {
    let find = |title: &str, artist: &str, lyrics: &str| {
        let record = json!({ "trackName": title, "artistName": artist, "duration": 262, "syncedLyrics": lyrics, "plainLyrics": lyrics });
        let http = FakeHttp::new(move |url| if is_exact(url) { answer(200, record.to_string()) } else { answer(404, "") });
        let track = Track { title: title.into(), artist: artist.into(), duration: Some(262.0), ..Track::default() };
        service(&http, None).fetch(&track, true, false, &Cancel::new()).unwrap().unwrap()
    };
    let song = find("桜", "沢田 国男", "[00:10.00]声が聞こえる\n[00:12.00]国境 永遠\n[00:14.00]桜の下で\n[00:16.00]会いたい");
    assert_eq!((song.track_name.as_str(), song.artist_name.as_str()), ("桜", "沢田 国男"));
    assert_eq!(song.synced_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["声が聞こえる", "国境 永遠", "桜の下で", "会いたい"]);
    let song = find("桜", "陈粒", "作词 : 某某\n[00:10.00]声が聞こえる\n[00:12.00]国境 永遠\n[00:14.00]桜の下で\n[00:16.00]会いたい");
    assert_eq!((song.track_name.as_str(), song.artist_name.as_str(), song.plain_lines[0].as_str()), ("桜", "陳粒", "作詞 : 某某"));
    let song = find("樱花", "陈粒", "[00:10.00]声音里的国家\n[00:12.00]声が聞こえる\n[00:14.00]我们");
    assert_eq!(song.track_name, "櫻花");
    assert_eq!(song.synced_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["聲音裡的國家", "声が聞こえる", "我們"]);
}

fn versions_of(service: &LyricsService, track: &Track) -> Vec<(String, String, Option<f64>)> {
    service.versions(track, &Cancel::new()).unwrap().iter().map(|r| (text_of(r, "trackName").into(), text_of(r, "artistName").into(), duration_of(r))).collect()
}

#[test]
fn all_versions_are_offered_the_one_that_fits_first() {
    let record = |name: &str, artist: &str, album: &str, duration: f64, kind: &str| json!({ "id": 1, "trackName": name, "artistName": artist, "albumName": album, "duration": duration, kind: LRC, "lyricsfile": "long" });
    let all = json!([
        record("晴天 (Live)", "周杰倫", "演唱會", 320.0, "syncedLyrics"),
        record("晴天", "別人", "x", 240.0, "syncedLyrics"),
        record("晴天", "周杰倫", "葉惠美", 269.0, "syncedLyrics"),
        record("晴天", "周杰伦", "精選", 269.2, "syncedLyrics"), // the same lyrics again
        record("晴天", "周杰倫", "x", 200.0, "plainLyrics"),
        { "trackName": "晴天", "artistName": "周杰倫", "duration": 1.0, "syncedLyrics": null, "plainLyrics": " " },
        { "trackName": "晴天 (伴奏)", "artistName": "周杰倫", "duration": 269.0, "instrumental": true },
        { "trackName": "太長", "artistName": "周杰倫", "plainLyrics": "x".repeat(MAX_PICKED_BYTES + 1) },
    ]).to_string();
    let http = FakeHttp::new(move |_| answer(200, all.clone()));
    let typed = Track { is_manual: true, title: "晴天".into(), artist: "周杰倫".into(), raw_title: "晴天".into(), raw_artist: "周杰倫".into(), duration: Some(269.0), ..Track::default() };
    let svc = service(&http, None);
    let found = versions_of(&svc, &typed);
    assert_eq!(found[0], ("晴天".into(), "周杰倫".into(), Some(269.0)));
    // Also those that would never be used without being asked for
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found.iter().any(|(_, artist, _)| artist == "別人") && found.iter().any(|(name, ..)| name == "晴天 (伴奏)"));
    assert!(http.count("") <= 4 && http.count("/get?") == 0);
    let first = &svc.versions(&typed, &Cancel::new()).unwrap()[0];
    assert!(first.get("lyricsfile").is_none() && first.get("plainLyrics").is_none(), "only what is shown is kept");
    let live = Track { duration: Some(320.0), ..typed };
    assert_eq!(versions_of(&svc, &live)[0].2, Some(320.0), "the length of the song that is playing counts");
}

#[test]
fn no_version_is_not_the_same_as_no_answer() {
    let typed = Track { is_manual: true, title: "晴天 Sunny".into(), artist: "周杰倫".into(), ..Track::default() };
    let nothing = FakeHttp::new(|_| answer(200, "[]"));
    assert_eq!(service(&nothing, None).versions(&typed, &Cancel::new()), Ok(vec![]));
    assert!(nothing.calls.lock().unwrap().iter().any(|url| url.contains(&crate::util::encode_component("晴天")) && !url.contains(&crate::util::encode_component("周杰"))), "asked with the title alone");
    let down = FakeHttp::new(|_| network_down());
    assert_eq!(service(&down, None).versions(&typed, &Cancel::new()), Err(Error::Unavailable));
    let strange = FakeHttp::new(|_| answer(200, r#"{"a": 1}"#));
    assert_eq!(service(&strange, None).versions(&typed, &Cancel::new()), Ok(vec![]));
    let stopped = Cancel::new();
    stopped.cancel();
    assert_eq!(service(&nothing, None).versions(&typed, &stopped), Err(Error::Cancelled));
}

#[test]
fn what_was_chosen_is_shown_like_what_was_found() {
    let track = parsed("周杰倫 - 晴天 (Official MV)", "周杰倫", 269.0);
    let record = json!({ "trackName": "晴天", "artistName": "周杰伦", "duration": 269.0, "syncedLyrics": "[00:01.00]从前从前\n[00:05.00]有个人" });
    let lines = |lyrics: &Lyrics| lyrics.synced_lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    let shown = present_picked(&record, &track, true);
    assert_eq!((lines(&shown), shown.is_picked), (vec!["從前從前".to_string(), "有個人".into()], true));
    assert_eq!(lines(&present_picked(&record, &track, false))[0], "从前从前");
    let japanese = json!({ "trackName": "声", "artistName": "国", "plainLyrics": "声が聞こえる\n会いたい\n国境 永遠\n桜の下で" });
    let shown = present_picked(&japanese, &track, true);
    assert_eq!((shown.plain_lines[0].as_str(), shown.plain_lines[2].as_str()), ("声が聞こえる", "国境 永遠"));
}

//! What test/core.test.js, test/invariants.test.js and test/titles.test.js say about the MV sync.

mod mv_sync_support;

use lyrics_marquee::mv_sync::*;
use lyrics_marquee::timeline::map_mv_to_song;
use lyrics_marquee::types::{Cancel, Error, Line, Lyrics, Region, SyncMap, Track};
use mv_sync_support::{song, sound_files, FakeHttp, FakePrograms, Rng, TempDir};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// What the internet and the helper programs answer. The default: everything answers, nothing matches.
#[derive(Clone, Default)]
struct World {
    youtube_down: bool,
    sponsorblock_down: bool,
    yt_dlp_down: bool,
    ytm_down: bool,
    sound_down: bool,
    audio_matches: bool,
    segments: Vec<[f64; 2]>,
    captions: Vec<(u64, &'static str)>,
    description: String,
    category: Option<&'static str>,
    video_id: Option<&'static str>,
}

fn youtube_page(id: &str) -> Vec<u8> {
    let video = |id: &str, title: &str, length: &str| {
        json!({ "videoRenderer": { "videoId": id, "title": { "runs": [{ "text": title }] }, "lengthText": { "simpleText": length } } })
    };
    let data = json!({ "contents": { "twoColumnSearchResultsRenderer": { "primaryContents": { "sectionListRenderer": { "contents": [
        { "itemSectionRenderer": { "contents": [video("other", "Something else", "4:20"), video(id, "A - T (Official Music Video)", "4:21")] } }
    ] } } } } });
    format!("<script>var ytInitialData = {data};</script>").into_bytes()
}

fn music_answer() -> Vec<u8> {
    let column = |text: &str| json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": text }] } } });
    json!({ "contents": [{ "musicResponsiveListItemRenderer": {
        "playlistItemData": { "videoId": "studio" },
        "flexColumns": [column("T"), column("A • 4:00")]
    } }] })
    .to_string()
    .into_bytes()
}

impl World {
    fn http(&self) -> FakeHttp {
        let world = self.clone();
        FakeHttp::new(move |request| {
            let url = request.url.as_str();
            let answer = |down: bool, body: Vec<u8>| Ok(if down { (429, Vec::new()) } else { (200, body) });
            if url.contains("youtube.com/results") {
                answer(world.youtube_down, youtube_page(world.video_id.unwrap_or("mv")))
            } else if url.contains("sponsor.ajay.app") {
                if world.segments.is_empty() && !world.sponsorblock_down {
                    return Ok((404, Vec::new()));
                }
                let found: Vec<_> = world.segments.iter().map(|s| json!({ "segment": s })).collect();
                answer(world.sponsorblock_down, json!(found).to_string().into_bytes())
            } else if url.contains("music.youtube.com") {
                answer(world.ytm_down, music_answer())
            } else {
                let events: Vec<_> = world.captions.iter().map(|(ms, text)| json!({ "tStartMs": ms, "segs": [{ "utf8": text }] })).collect();
                answer(false, json!({ "events": events }).to_string().into_bytes())
            }
        })
    }

    fn programs(&self) -> FakePrograms {
        let world = self.clone();
        FakePrograms::new(move |run, _| {
            let has = |arg: &str| run.args.iter().any(|a| a == arg);
            let failed = Err(RunError::Failed("broken".into()));
            if has("--dump-single-json") {
                let subtitles = if world.captions.is_empty() {
                    json!({})
                } else {
                    json!({ "live_chat": [], "ja": [], "zh-TW": [{ "ext": "vtt", "url": "https://captions.test/vtt" }, { "ext": "json3", "url": "https://captions.test/json3" }] })
                };
                if world.yt_dlp_down { failed } else { Ok(json!({ "subtitles": subtitles, "description": world.description, "categories": world.category.map(|c| [c]) }).to_string().into_bytes()) }
            } else {
                assert_eq!(run.args[run.args.len() - 2..], ["https://www.youtube.com/watch?v=studio", "https://www.youtube.com/watch?v=mv"]);
                match world.audio_matches {
                    _ if world.yt_dlp_down || world.sound_down => failed,
                    // 10 seconds of something else before the song starts
                    true => Ok(sound_files(10, 0)),
                    // The end of the song only, too far from where it could begin
                    false => Ok(sound_files(10, 36)),
                }
            }
        })
    }

    fn service(&self, cache: &TempDir) -> MvSync {
        MvSync::with_programs(Arc::new(self.http()), Some(cache.0.clone()), None, Arc::new(self.programs()))
    }

    fn resolve(&self, cache: &TempDir) -> Option<SyncMap> {
        self.service(cache).resolve(&track(), &lyrics(), &Cancel::new(), false).unwrap()
    }
}

fn track() -> Track {
    Track {
        title: "T".into(),
        artist: "A".into(),
        raw_title: "A - T (Official Music Video)".into(),
        duration: Some(260.0),
        source: "Chrome".into(),
        has_accurate_timestamp: true,
        ..Track::default()
    }
}

const LINES: [&str; 4] = ["first line of the song", "second line of the song", "third line of the song", "fourth line of the song"];

fn lyrics() -> Lyrics {
    let line = |(i, text): (usize, &&str)| Line { time: 1.0 + i as f64 * 5.0, text: text.to_string(), ..Line::default() };
    Lyrics {
        track_name: "T".into(),
        artist_name: "A".into(),
        duration: Some(240.0),
        synced_lines: LINES.iter().enumerate().map(line).collect(),
        ..Lyrics::default()
    }
}

fn working() -> World {
    World { audio_matches: true, ..World::default() }
}

fn assert_found_by_sound(map: Option<SyncMap>) {
    let map = map.expect("the sound should match");
    assert_eq!((map.kind.as_str(), map.method.as_str(), map.video_id.as_str()), ("regions", "audio-spectral", "mv"));
    assert_eq!(map.studio_video_id.as_deref(), Some("studio"));
    assert_eq!(map.regions, [Region { from_mv_sec: 0.0, offset_sec: 10.0 }]);
    assert_eq!((map.summary_offset_sec, map.has_mid_cut), (10.0, false));
}

// --- should_analyze and titles ---

#[test]
fn skips_dedicated_audio_players_and_analyses_music_videos() {
    let synced = |duration: f64| Lyrics { duration: Some(duration), synced_lines: vec![Line::default()], ..Lyrics::default() };
    let of = |source: &str, duration: f64, title: &str| Track {
        source: source.into(),
        duration: Some(duration),
        raw_title: title.into(),
        has_accurate_timestamp: true,
        ..Track::default()
    };
    assert!(!MvSync::should_analyze(&of("Spotify", 200.0, "Song"), &synced(200.0)));
    assert!(!MvSync::should_analyze(&of("Chrome (YT Music)", 270.0, "Song MV"), &synced(200.0)));
    assert!(MvSync::should_analyze(&of("Edge", 270.0, "Song Official Music Video"), &synced(254.0)));
    assert!(MvSync::should_analyze(&of("Edge", 254.0, "晴天MV"), &synced(254.0)), "a CJK letter is a word boundary, as in JavaScript");
    assert!(!MvSync::should_analyze(&of("Edge", 254.0, "MVP"), &synced(254.0)));
    assert!(MvSync::should_analyze(&of("Edge", 257.0, "Song"), &synced(254.0)));
    assert!(!MvSync::should_analyze(&of("Edge", 256.9, "Song"), &synced(254.0)));
    assert!(!MvSync::should_analyze(&of("Edge", 0.0, "Song MV"), &synced(254.0)));
    assert!(!MvSync::should_analyze(&of("Edge", 270.0, "Song MV"), &Lyrics::default()));
    assert!(!MvSync::should_analyze(&Track { has_accurate_timestamp: false, ..of("Edge", 270.0, "Song MV") }, &synced(254.0)));
}

#[test]
fn same_artist_different_songs_with_equal_length_are_told_apart() {
    let query = "陳綺貞 Cheer Chen【小步舞曲 A little step】電影「藍色大門」主題曲 Official Music Video";
    let right = compute_title_overlap("陳綺貞 Cheer Chen【小步舞曲 A little step】Official Music Video", query);
    let wrong = compute_title_overlap("陳綺貞 Cheer Chen【太聰明 Too smart】Official Music Video", query);
    assert!(right > wrong && right >= 0.5, "{right} / {wrong}");
}

#[test]
fn among_videos_of_one_singer_the_right_title_always_wins() {
    let singers = ["陳粒", "老王樂隊", "周杰倫", "拍謝少年", "米津玄師", "Hello Nico", "deca joins", "YOASOBI", "IU", "Taylor Swift", "9m88"];
    let songs = ["Just Dance", "Lost in Translation", "The Last Performance", "I Knew I Loved You", "Live Forever", "Video Games", "Piano Man",
        "Break My Cover", "Stay With Me", "果實", "花", "安九", "群青", "那些失眠的夜", "望時間會留", "Shape of You", "Love Story", "above the time", "FOCUS"];
    for seed in 1..=400 {
        let mut r = Rng::new(seed);
        let singer = singers[r.int(0, singers.len() as i64 - 1) as usize];
        let right = r.int(0, songs.len() as i64 - 1) as usize;
        let wrong = (right + r.int(1, songs.len() as i64 - 1) as usize) % songs.len();
        let query = format!("{singer} - {} Official Music Video", songs[right]);
        let score = |song: &str| compute_title_overlap(&format!("{singer}《{song}》Official MV"), &query);
        assert!(score(songs[right]) > score(songs[wrong]), "seed {seed}: {} / {}", songs[right], songs[wrong]);
    }
}

// --- regions ---

fn chunk(st_start_sec: f64, offset_sec: f64, correlation: f64, z_score: f64) -> Chunk {
    Chunk { st_start_sec, offset_sec, mv_start_sec: st_start_sec + offset_sec, correlation, z_score }
}

#[test]
fn chunks_are_clustered_a_cut_in_the_middle_is_found_and_outliers_are_dropped() {
    let regions = build_regions_from_chunks(&[
        chunk(0.0, 38.96, 0.23, 4.9), // weak outlier
        chunk(25.0, 10.88, 0.58, 4.5),
        chunk(50.0, 10.88, 0.49, 4.8),
        chunk(75.0, 10.88, 0.43, 5.8),
        chunk(100.0, 22.08, 0.67, 8.5),
    ])
    .unwrap();
    assert_eq!(regions, [Region { from_mv_sec: 0.0, offset_sec: 10.88 }, Region { from_mv_sec: 122.08, offset_sec: 22.08 }]);
    let map = SyncMap { kind: "regions".into(), regions, ..SyncMap::default() };
    let at = |t| map_mv_to_song(t, Some(&map));
    assert!(at(5.0).in_offtopic);
    assert!((at(40.0).song_sec - 29.12).abs() < 0.01);
    assert!((at(130.0).song_sec - 107.92).abs() < 0.01);
}

#[test]
fn audio_alignment_never_makes_the_lyrics_go_back_or_skip() {
    let mut cuts = 0;
    for seed in 1..=400 {
        let mut r = Rng::new(seed);
        let offsets = [r.int(-10, 60), r.int(-10, 90), r.int(-10, 110)];
        let chunks: Vec<Chunk> = (0..6)
            .map(|i| {
                let offset = offsets[r.int(0, 2) as usize] as f64 + r.int(-3, 3) as f64 / 10.0;
                chunk(i as f64 * 25.0, offset, 0.3 + r.next() * 0.5, 3.5 + r.next() * 5.0)
            })
            .collect();
        let Some(regions) = build_regions_from_chunks(&chunks) else { continue };
        cuts += usize::from(regions.len() > 1);
        let map = SyncMap { kind: "regions".into(), regions, ..SyncMap::default() };
        let mut before = map_mv_to_song(0.0, Some(&map)).song_sec;
        for step in 1..=640 {
            let now = map_mv_to_song(step as f64 * 0.5, Some(&map)).song_sec;
            assert!(now >= before - 0.001, "seed {seed}: back from {before} to {now} {map:?}");
            assert!(now - before <= 0.501 || before == 0.0, "seed {seed}: jumped from {before} to {now} {map:?}");
            before = now;
        }
    }
    assert!(cuts >= 20, "only {cuts} videos with a cut in the middle");
}

#[test]
fn one_wrong_chunk_does_not_move_the_lyrics_of_the_whole_video() {
    let chunks: Vec<Chunk> = [(0.0, 60.0), (25.0, 5.0), (50.0, 5.0), (75.0, 5.0), (100.0, 5.0)]
        .map(|(start, offset)| chunk(start, offset, 0.6, 7.0))
        .to_vec();
    let offsets: Vec<f64> = build_regions_from_chunks(&chunks).unwrap().iter().map(|r| r.offset_sec).collect();
    assert_eq!(offsets, [5.0]);
}

#[test]
fn the_song_is_found_wherever_it_starts_in_the_video() {
    // One frame of the comparison, 0.04 seconds
    const FRAME: usize = SAMPLE_RATE as usize / 25;
    let studio = song(7, 40 * SAMPLE_RATE as usize);
    let scene = song(1007, 100 * FRAME);
    let features = extract_spectral_flux(&studio);
    for frames in 90..=100 {
        let video = extract_spectral_flux(&[&scene[..frames * FRAME], &studio[..]].concat());
        let found = align_chunk(&video, &features, 0.0, 25.0, -12.0, 45.0).map(|c| (c.offset_sec * 25.0).round());
        assert_eq!(found, Some(frames as f64), "after {frames} frames of something else");
    }
}

// --- resolve ---

#[test]
fn the_sound_is_matched_when_nothing_easier_answers_and_the_result_is_remembered() {
    let cache = TempDir::new();
    assert_found_by_sound(working().resolve(&cache));
    assert_eq!(cache.files().len(), 1);
    // A new service reads the file; nothing is asked any more
    let silent = MvSync::with_programs(Arc::new(FakeHttp::new(|_| panic!("asked again"))), Some(cache.0.clone()), None, Arc::new(FakePrograms::none()));
    assert_found_by_sound(silent.resolve(&track(), &lyrics(), &Cancel::new(), false).unwrap());
}

#[test]
fn a_temporary_failure_of_any_step_does_not_switch_off_sync_for_good() {
    let broken = [
        World { youtube_down: true, ..World::default() },
        World { sponsorblock_down: true, ..World::default() },
        World { yt_dlp_down: true, ..World::default() },
        World { ytm_down: true, ..World::default() },
        World { sound_down: true, ..World::default() },
    ];
    for (i, world) in broken.iter().enumerate() {
        let cache = TempDir::new();
        assert_eq!(world.resolve(&cache), None, "step {i}");
        assert_eq!(cache.files(), Vec::<String>::new(), "step {i} was remembered");
        assert_found_by_sound(working().resolve(&cache));
    }
}

#[test]
fn no_sync_needed_is_remembered_and_null_left_by_1_3_0_is_checked_again() {
    let cache = TempDir::new();
    assert_eq!(World::default().resolve(&cache), None);
    let [file] = &cache.files()[..] else { panic!("the answer should be on disk: {:?}", cache.files()) };
    let file = cache.0.join(file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"none":true,"soundSearch":2}"#);
    assert_eq!(working().resolve(&cache), None, "remembered");
    for useless in ["null", "{broken", "[]", "7", ""] {
        std::fs::write(&file, useless).unwrap();
        assert_found_by_sound(working().resolve(&cache));
    }
}

#[test]
fn what_versions_up_to_2_3_0_heard_is_checked_once_more() {
    let by_sound = r#"{"kind":"regions","method":"audio-spectral","videoId":"mv","regions":[{"fromMvSec":0,"offsetSec":-7.28}],"summaryOffsetSec":-7.28,"hasMidCut":false}"#;
    for old in [by_sound, r#"{"none":true}"#] {
        let cache = TempDir::new();
        assert_found_by_sound(working().resolve(&cache));
        std::fs::write(cache.0.join(&cache.files()[0]), old).unwrap();
        assert_found_by_sound(working().resolve(&cache));
        assert_found_by_sound(World::default().resolve(&cache)); // the new answer is remembered
    }
}

#[test]
fn the_cache_can_be_bypassed() {
    let cache = TempDir::new();
    assert_eq!(World::default().resolve(&cache), None);
    let found = working().service(&cache).resolve(&track(), &lyrics(), &Cancel::new(), true).unwrap();
    assert_found_by_sound(found);
}

#[test]
fn sponsorblock_is_trusted_when_it_explains_the_difference() {
    let cache = TempDir::new();
    let world = World { segments: vec![[200.0, 210.0], [0.0, 12.5]], yt_dlp_down: true, ..World::default() };
    let map = world.resolve(&cache).unwrap();
    assert_eq!((map.kind.as_str(), map.method.as_str()), ("sponsorblock", "sponsorblock"));
    assert_eq!(map.segments, [[0.0, 12.5], [200.0, 210.0]]);
    assert_eq!(map.summary_offset_sec, 12.5);
    let text = std::fs::read_to_string(cache.0.join(&cache.files()[0])).unwrap();
    assert!(text.contains(r#""videoId":"mv""#) && text.contains(r#""summaryOffsetSec":12.5"#) && !text.contains("regions"), "{text}");
}

#[test]
fn sponsorblock_that_explains_too_little_is_only_the_last_resort_and_not_kept_after_a_failure() {
    let segments = vec![[0.0, 2.0]];
    let cache = TempDir::new();
    let unsure = World { segments: segments.clone(), ..World::default() };
    assert_eq!(unsure.resolve(&cache).unwrap().method, "sponsorblock");
    assert_eq!(cache.files().len(), 1, "every step answered");

    let cache = TempDir::new();
    let failing = World { segments: segments.clone(), ytm_down: true, ..World::default() };
    assert_eq!(failing.resolve(&cache).unwrap().method, "sponsorblock");
    assert_eq!(cache.files(), Vec::<String>::new());

    let better = World { segments, ..working() };
    assert_found_by_sound(better.resolve(&TempDir::new()));
}

#[test]
fn the_subtitles_of_the_video_give_the_offset() {
    let captions = vec![(16_000, "First line of the song!"), (21_100, "second line, of the song"), (25_900, "♪ third line of the song ♪"), (90_000, "?")];
    let map = World { captions, ..World::default() }.resolve(&TempDir::new()).unwrap();
    assert_eq!((map.method.as_str(), map.summary_offset_sec), ("youtube-cc", 15.0));
    assert_eq!(map.regions, [Region { from_mv_sec: 0.0, offset_sec: 15.0 }]);
}

#[test]
fn subtitles_used_as_lyrics_are_converted_like_any_other_lyrics() {
    let captions = vec![(0, "后来"), (5_000, " 我们\n\u{3000} 回忆 "), (10_000, ""), (10_000, "回忆"), (15_000, "头发"), (20_005, "软件")];
    let world = World { captions, ..World::default() };
    let service = world.service(&TempDir::new());
    let convert = |text: &str| text.replace('后', "後").replace('来', "來");
    let found = service.captions_fallback(&track(), &Cancel::new(), &convert).unwrap().unwrap();
    let texts: Vec<&str> = found.synced_lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["後來", "我们 回忆", "回忆", "头发", "软件"]);
    assert_eq!(found.plain_lines, texts);
    assert_eq!(found.synced_lines[4].time, 20.01);
    assert!(found.from_youtube_cc);
    assert_eq!((found.track_name.as_str(), found.artist_name.as_str(), found.duration), ("T", "A", Some(261.0)));

    let dedicated = Track { source: "Spotify".into(), ..track() };
    assert_eq!(service.captions_fallback(&dedicated, &Cancel::new(), &convert).unwrap(), None);
}

#[test]
fn subtitles_of_a_japanese_song_keep_their_own_characters() {
    let captions = vec![(0, "声が聞こえる"), (5_000, "国境 永遠"), (10_000, "桜の下で"), (15_000, "会いたい"), (20_000, "学んだことは")];
    let texts: Vec<&str> = captions.iter().map(|c| c.1).collect();
    let service = World { captions: captions.clone(), ..World::default() }.service(&TempDir::new());
    let found = service.captions_fallback(&track(), &Cancel::new(), &lyrics_marquee::chinese::lyrics_to_traditional).unwrap().unwrap();
    assert_eq!((found.synced_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), found.plain_lines.len()), (texts, 5));

    let song: Vec<String> = ["声が聞こえる国境", "国境 永遠", "桜の下で会いたい人", "学んだことは二人だけ"].repeat(3).iter().map(|l| l.to_string()).collect();
    let service = World { description: song.join("\n"), ..World::default() }.service(&TempDir::new());
    let found = service.captions_fallback(&track(), &Cancel::new(), &lyrics_marquee::chinese::lyrics_to_traditional).unwrap().unwrap();
    assert_eq!(found.plain_lines, song, "also a line without kana, as the whole song shows what it is");
}

#[test]
fn a_video_that_could_not_be_asked_is_not_a_video_without_words() {
    let ask = |world: World| world.service(&TempDir::new()).captions_fallback(&track(), &Cancel::new(), &|t| t.into());
    assert_eq!(ask(World::default()), Ok(None));
    assert_eq!(ask(World { youtube_down: true, ..World::default() }), Err(Error::Unavailable));
    assert_eq!(ask(World { yt_dlp_down: true, ..World::default() }), Err(Error::Unavailable));
    // Asked four times in all otherwise, whenever such a video plays
    for never in ["Private video. Sign in if you've been granted access", "Sign in to confirm your age", "The uploader has not made this video available in your country", "Join this channel to get access to members-only content"] {
        let refused = FakePrograms::new(move |_, _| Err(RunError::Failed(format!("exit code: 1: ERROR: [youtube] v: {never}"))));
        let service = MvSync::with_programs(Arc::new(World::default().http()), None, None, Arc::new(refused));
        assert_eq!(service.captions_fallback(&track(), &Cancel::new(), &|t| t.into()), Ok(None), "{never}");
    }
    let slow = FakePrograms::new(|_, _| Err(RunError::TimedOut));
    let with = |programs| MvSync::with_programs(Arc::new(World::default().http()), None, None, Arc::new(programs));
    assert_eq!(with(slow).captions_fallback(&track(), &Cancel::new(), &|t| t.into()), Err(Error::Unavailable));
    let without_ytdlp = || FakePrograms::new(|run, _| Err(if run.args[0] == "-m" { RunError::Failed("No module named yt_dlp".into()) } else { RunError::Missing }));
    assert_eq!(with(without_ytdlp()).captions_fallback(&track(), &Cancel::new(), &|t| t.into()), Ok(None), "asking again would be no use");
    let record = Track { raw_title: "T".into(), raw_artist: "Release - Topic".into(), ..track() };
    assert_eq!(with(without_ytdlp()).with_singer(&record, &Cancel::new()), Err(Error::NoEngine));
}

#[test]
fn lyrics_in_the_description_are_used_when_the_video_has_no_subtitles_in_that_language() {
    let song: Vec<String> = ["清晨", "黃昏", "夜裡"].iter().flat_map(|when| ["窗外的风", "路上的人", "海边的船", "远方的灯"].map(|what| format!("{when} {what}"))).collect();
    let description = format!("Listen: https://example.com\n\n{}\n\n導演：某某", song.join("\n"));
    let world = World { description, ..World::default() };
    let look = |world: &World| world.service(&TempDir::new()).captions_fallback(&track(), &Cancel::new(), &|text| text.replace('风', "風")).unwrap();
    let found = look(&world).unwrap();
    assert_eq!(found.plain_lines, song.iter().map(|l| l.replace('风', "風")).collect::<Vec<_>>());
    assert!(found.from_description && !found.from_youtube_cc && !found.has_synced());
    assert_eq!((found.track_name.as_str(), found.artist_name.as_str(), found.duration), ("T", "A", None), "the length of the video is not that of the song");

    let subtitles = |text: &'static str| World { captions: (0..6).map(|i| (i * 5_000, text)).collect(), ..world.clone() };
    assert!(look(&subtitles("字幕有時間")).unwrap().from_youtube_cc);
    let chinese = |world: &World| world.service(&TempDir::new()).captions_fallback(&Track { title: "海邊".into(), ..track() }, &Cancel::new(), &|text| text.into()).unwrap().unwrap();
    assert!(chinese(&subtitles("a translation")).from_description);
    assert!(look(&subtitles("the real words")).unwrap().from_youtube_cc, "an English song: the description has the translation");
    let both = World { description: song.iter().map(|l| format!("this is how it goes\n{l}\n")).collect(), ..subtitles("This is how it goes!") };
    assert!(chinese(&both).from_youtube_cc, "the description has the subtitles and their translation");
    let japanese = World { description: song.iter().map(|l| format!("{l}のうた\n")).collect(), ..subtitles("a translation") };
    assert!(chinese(&japanese).from_youtube_cc);
    assert!(look(&World { description: String::new(), ..subtitles("english song") }).unwrap().from_youtube_cc);
    assert_eq!(look(&World::default()), None);
}

#[test]
fn a_recipe_is_no_song() {
    let steps = ["番茄兩顆切塊", "雞蛋三顆打散", "蔥花切好備用", "熱鍋倒一點油", "蛋液下鍋炒熟", "盛起來放旁邊", "番茄下鍋翻炒", "加鹽和一點糖", "倒水煮到軟爛", "雞蛋倒回鍋裡", "撒上蔥花起鍋", "配飯吃最對味"];
    let look = |title: &str, category: Option<&'static str>, heading: &str| {
        let world = World { description: format!("今天的菜\n{heading}\n{}", steps.join("\n")), category, ..World::default() };
        // The page of YouTube always has a music video, so this asks for one whose title says nothing
        let http = FakeHttp::new({
            let title = title.to_string();
            move |_| Ok((200, String::from_utf8(youtube_page("mv")).unwrap().replace("A - T (Official Music Video)", &title).into_bytes()))
        });
        let service = MvSync::with_programs(Arc::new(http), None, None, Arc::new(world.programs()));
        service.captions_fallback(&Track { raw_title: title.into(), title: title.into(), ..track() }, &Cancel::new(), &|t| t.into()).unwrap().is_some()
    };
    assert!(!look("番茄炒蛋", Some("Howto & Style"), ""));
    assert!(!look("番茄炒蛋", Some("People & Blogs"), ""));
    // Many singers without a label do not choose a category
    assert!(look("番茄炒蛋", Some("People & Blogs"), "【歌詞】"));
    for title in ["番茄炒蛋 MV", "番茄炒蛋 cover", "番茄炒蛋 動態歌詞", "《廚房》片尾曲 番茄炒蛋", "番茄炒蛋 Official Audio", "番茄炒蛋 官方完整版", "番茄炒蛋 吉他彈唱", "番茄炒蛋 純享版", "番茄炒蛋（現場版）"] {
        assert!(look(title, Some("Entertainment"), ""), "{title}");
    }
    assert!(!look("演唱會前一天", Some("People & Blogs"), ""));
    assert!(look("番茄炒蛋", Some("Music"), ""));
    assert!(look("番茄炒蛋", None, ""), "not known, as before");
}

#[test]
fn a_record_on_a_channel_without_a_name_gets_the_singer_from_youtube() {
    let description = "Provided to YouTube by Label\n\nT · 陳粒\n\nAlbum".to_string();
    let service = World { description, ..World::default() }.service(&TempDir::new());
    let record = Track { raw_title: "T".into(), raw_artist: "Release - Topic".into(), artist: "Release".into(), ..track() };
    assert!(MvSync::is_without_singer(&record) && !MvSync::is_without_singer(&track()));
    let named = service.with_singer(&record, &Cancel::new()).unwrap().unwrap();
    assert_eq!((named.artist.as_str(), named.title.as_str(), named.raw_artist.as_str(), named.duration), ("陳粒", "T", "陳粒 - Topic", record.duration));
    assert_eq!(World::default().service(&TempDir::new()).with_singer(&record, &Cancel::new()), Ok(None));
    let refused = |record: Track, why: &str| assert_eq!(service.with_singer(&record, &Cancel::new()), Ok(None), "{why}");
    refused(Track { raw_title: "A - T and more".into(), ..record.clone() }, "another song that was found instead");
    refused(Track { duration: None, ..record.clone() }, "songs of one name cannot be told apart");
    refused(Track { source: "Spotify".into(), ..record.clone() }, "no video");
}

#[test]
fn a_page_without_any_video_is_a_failure_not_a_video_without_need_for_sync() {
    let cache = TempDir::new();
    let page = br#"<script>var ytInitialData = {"contents":{"somethingNew":[]}};</script>"#;
    let http = FakeHttp::new(move |_| Ok((200, page.to_vec())));
    let service = MvSync::with_programs(Arc::new(http), Some(cache.0.clone()), None, Arc::new(FakePrograms::none()));
    assert_eq!(service.resolve(&track(), &lyrics(), &Cancel::new(), false).unwrap(), None);
    assert_eq!(cache.files(), Vec::<String>::new());
}

#[test]
fn an_id_that_is_not_an_id_never_reaches_a_program() {
    let cache = TempDir::new();
    let world = World { video_id: Some("x&y --exec calc"), ..working() };
    let programs = Arc::new(world.programs());
    let http = Arc::new(world.http());
    let service = MvSync::with_programs(http.clone(), Some(cache.0.clone()), None, programs.clone());
    assert_eq!(service.resolve(&track(), &lyrics(), &Cancel::new(), false).unwrap(), None);
    assert!(programs.runs.lock().unwrap().iter().all(|run| run.args.iter().all(|a| !a.contains("calc"))));
    assert!(http.asked().iter().all(|url| !url.contains("calc")));
}

#[test]
fn changing_the_song_while_a_helper_program_runs_is_reported_as_cancelled() {
    let cache = TempDir::new();
    let cancel = Cancel::new();
    let world = working();
    // The download "runs" until it is told to stop
    let inner = world.programs();
    let other = cancel.clone();
    let programs = FakePrograms::new(move |run, stop| {
        if !run.args.iter().any(|a| a == "-o") {
            return inner.run(run, stop);
        }
        other.cancel();
        assert!(stop());
        Err(RunError::Cancelled)
    });
    let service = MvSync::with_programs(Arc::new(world.http()), Some(cache.0.clone()), None, Arc::new(programs));
    assert_eq!(service.resolve(&track(), &lyrics(), &cancel, false), Err(Error::Cancelled));
    assert_eq!(cache.files(), Vec::<String>::new());
}

#[test]
fn a_request_cut_off_by_a_change_of_song_is_cancelled_not_failed() {
    let cancel = Cancel::new();
    let other = cancel.clone();
    let http = FakeHttp::new(move |_| {
        other.cancel();
        Err(Error::Failed("connection dropped".into()))
    });
    let service = MvSync::with_programs(Arc::new(http), None, None, Arc::new(FakePrograms::none()));
    assert_eq!(service.resolve(&track(), &lyrics(), &cancel, false), Err(Error::Cancelled));
    assert_eq!(service.captions_fallback(&track(), &cancel, &|t| t.into()), Err(Error::Cancelled));
}

#[test]
fn several_videos_in_a_row_without_an_answer_are_trouble() {
    let works = Arc::new(AtomicUsize::new(0));
    let (is_on, page) = (works.clone(), Arc::new(AtomicUsize::new(0)));
    let shown = page.clone();
    let http = FakeHttp::new(move |_| Ok((200, youtube_page(&format!("video{}", shown.load(Ordering::SeqCst))))));
    let programs = FakePrograms::new(move |run, _| match is_on.load(Ordering::SeqCst) {
        0 => Err(RunError::Failed(format!("refused {}", run.args.last().unwrap()))),
        1 => Ok(b"{}".to_vec()),
        2 => Err(RunError::TimedOut),
        _ => Ok(b"<html>".to_vec()),
    });
    let service = MvSync::with_programs(Arc::new(http), None, None, Arc::new(programs));
    let look = |video: usize| {
        page.store(video, Ordering::SeqCst);
        let _ = service.captions_fallback(&track(), &Cancel::new(), &|t| t.into());
        service.engine_trouble()
    };
    assert_eq!([1, 1, 1, 1, 2, 2].map(look), [const { None }; 6], "one video may be blocked for good");
    assert_eq!(service.captions_fallback(&track(), &Cancel::new(), &|t| t.into()), Err(Error::Unavailable));
    assert_eq!(look(3), Some("refused https://www.youtube.com/watch?v=video3".into()));
    assert_eq!(service.captions_fallback(&track(), &Cancel::new(), &|t| t.into()), Ok(None), "asking again soon is no use while it gets nothing at all");
    assert!(look(4).is_some());
    works.store(1, Ordering::SeqCst);
    assert_eq!(look(5), None);
    works.store(0, Ordering::SeqCst);
    assert_eq!([6, 7].map(look), [None, None], "counted from the start");
    works.store(2, Ordering::SeqCst);
    assert_eq!([8, 9, 10].map(look), [None, None, None], "the computer is slow, which a new version does not change");

    works.store(1, Ordering::SeqCst);
    assert_eq!(look(11), None);
    works.store(3, Ordering::SeqCst);
    assert_eq!([12, 13, 14].map(look), [None, None, Some("no data".into())]);

    let missing = MvSync::with_programs(Arc::new(FakeHttp::new(|_| Ok((200, youtube_page("v"))))), None, None, Arc::new(FakePrograms::none()));
    assert_eq!(missing.captions_fallback(&track(), &Cancel::new(), &|t| t.into()), Ok(None));
    assert_eq!(missing.engine_trouble(), None);
}

#[test]
fn videos_that_have_words_but_no_sound_are_trouble_too() {
    let page = Arc::new(AtomicUsize::new(0));
    let shown = page.clone();
    let http = FakeHttp::new(move |request| match request.url.as_str() {
        url if url.contains("music.youtube.com") => Ok((200, music_answer())),
        url if url.contains("youtube.com/results") => Ok((200, youtube_page(&format!("video{}", shown.load(Ordering::SeqCst))))),
        _ => Ok((404, vec![])),
    });
    let works = Arc::new(AtomicUsize::new(0));
    let has_sound = works.clone();
    let programs = FakePrograms::new(move |run, _| match run.args.iter().any(|a| a == "-o") {
        false => Ok(b"{}".to_vec()),
        true if has_sound.load(Ordering::SeqCst) == 1 => Ok(sound_files(10, 0)),
        true => Err(RunError::Failed("Requested format is not available".into())),
    });
    let service = MvSync::with_programs(Arc::new(http), None, None, Arc::new(programs));
    let mut look = |video: usize| {
        page.store(video, Ordering::SeqCst);
        assert_eq!(service.resolve(&track(), &lyrics(), &Cancel::new(), true).unwrap().is_some(), works.load(Ordering::SeqCst) == 1);
        service.engine_trouble()
    };
    assert_eq!([91, 92].map(&mut look), [None, None]);
    works.store(1, Ordering::SeqCst);
    assert_eq!(look(93), None);
    works.store(0, Ordering::SeqCst);
    assert_eq!([1, 1, 1, 2].map(&mut look), [const { None }; 4]);
    assert_eq!(look(3).as_deref(), Some("Requested format is not available"), "although the words of each arrived in between");
}

/// Answers to everything but the sound, and for that `answer` with how often it was asked before.
fn with_sound(answer: impl Fn(usize) -> Result<Vec<u8>, RunError> + Send + Sync + 'static) -> (MvSync, TempDir, Arc<AtomicUsize>) {
    let (world, cache, asked) = (working(), TempDir::new(), Arc::new(AtomicUsize::new(0)));
    let (inner, count) = (world.programs(), asked.clone());
    let programs = FakePrograms::new(move |run, stop| match run.args.iter().any(|a| a == "-o") {
        true => answer(count.fetch_add(1, Ordering::SeqCst)),
        false => inner.run(run, stop),
    });
    (MvSync::with_programs(Arc::new(world.http()), Some(cache.0.clone()), None, Arc::new(programs)), cache, asked)
}

/// Every way to start yt-dlp is one question.
const WAYS: usize = if cfg!(windows) { 2 } else { 1 };

#[test]
fn a_download_that_youtube_refuses_is_tried_three_times() {
    let refused = || Err(RunError::Failed("HTTP Error 403: Forbidden".into()));
    let (service, _cache, asked) = with_sound(move |before| if before < 2 * WAYS { refused() } else { Ok(sound_files(10, 0)) });
    assert_found_by_sound(service.resolve(&track(), &lyrics(), &Cancel::new(), false).unwrap());
    assert_eq!(asked.load(Ordering::SeqCst), 2 * WAYS + 1);

    for answer in [None, Some(vec![]), Some(sound_files(10, 0)[..100_000].to_vec())] {
        let (service, cache, asked) = with_sound(move |_| answer.clone().ok_or(RunError::Failed("403".into())));
        assert_eq!(service.resolve(&track(), &lyrics(), &Cancel::new(), false), Ok(None));
        assert_eq!((asked.load(Ordering::SeqCst), cache.files().len()), (3 * WAYS, 0), "tried again when the song plays next time");
    }
}

#[test]
fn a_download_that_takes_too_long_or_has_no_sound_in_it_is_neither_repeated_nor_remembered() {
    for answer in [Err(RunError::TimedOut), Ok(sound_files(10, 45)), Ok(sound_files(45, 0))] {
        let (service, cache, asked) = with_sound(move |_| answer.clone());
        assert_eq!(service.resolve(&track(), &lyrics(), &Cancel::new(), false), Ok(None));
        assert_eq!((asked.load(Ordering::SeqCst), cache.files().len()), (1, 0));
    }
}

#[test]
fn of_a_long_video_the_beginning_is_enough() {
    let both = sound_files(10, 0);
    let part = both[..both.len() - 30_000].to_vec();
    let (service, _cache, _) = with_sound(move |_| Err(RunError::TooMuchOutput(part.clone())));
    assert_found_by_sound(service.resolve(&track(), &lyrics(), &Cancel::new(), false).unwrap());
}

#[test]
fn a_version_the_user_chose_is_matched_by_its_own_times() {
    let cache = TempDir::new();
    assert_found_by_sound(working().resolve(&cache));
    let service = |world: World| world.service(&cache);
    let chosen = |by: f64| Lyrics { is_picked: true, synced_lines: lyrics().synced_lines.into_iter().map(|l| Line { time: l.time + by, ..l }).collect(), ..lyrics() };
    let captions: Vec<(u64, &str)> = LINES.iter().enumerate().map(|(i, text)| (21_000 + i as u64 * 5000, *text)).collect();
    let with_captions = || World { captions: captions.clone(), ..World::default() };
    let shift = |world: World, by: f64| service(world).resolve(&track(), &chosen(by), &Cancel::new(), false).unwrap().map(|map| map.summary_offset_sec);
    // What was found for other lyrics of this video says nothing about these
    assert_eq!(shift(with_captions(), 0.0), Some(20.0));
    assert_eq!(shift(with_captions(), 20.0), Some(0.0));
    assert_eq!(shift(World::default(), 0.0), Some(20.0), "remembered");
    assert_found_by_sound(World::default().resolve(&cache));
}

#[test]
fn a_file_that_does_not_say_how_long_the_song_is_is_matched_to_videos_only() {
    let file = Lyrics { is_picked: true, duration: None, ..lyrics() };
    let audio = |source: &str| Track { raw_title: "A - T".into(), source: source.into(), ..track() };
    for (source, lyrics, expected) in [
        ("Chrome", &file, true),
        ("Edge (YouTube)", &file, true),
        ("Chrome (YT Music)", &file, false),
        ("VLC", &file, false),
        ("系統播放", &file, false),
        ("Chrome", &Lyrics { is_picked: false, ..file.clone() }, false),
        ("Chrome", &Lyrics { duration: Some(260.0), ..file.clone() }, false),
    ] {
        assert_eq!(MvSync::should_analyze(&audio(source), lyrics), expected, "{source} {:?} {}", lyrics.duration, lyrics.is_picked);
    }
    // The record on YouTube Music is 4:00
    let find = |lyrics: &Lyrics| working().service(&TempDir::new()).resolve(&audio("Chrome"), lyrics, &Cancel::new(), false).unwrap();
    assert_found_by_sound(find(&file));
    let sung_until = |time: f64| Lyrics { synced_lines: file.synced_lines.iter().cloned().chain([Line { time, text: "the last line of a longer version".into(), ..Line::default() }]).collect(), ..file.clone() };
    assert_found_by_sound(find(&sung_until(241.0)));
    assert_eq!(find(&sung_until(245.0)), None, "that record is another version");
    let empty_end = Line { time: 300.0, ..Line::default() };
    assert_found_by_sound(find(&Lyrics { synced_lines: file.synced_lines.iter().cloned().chain([empty_end]).collect(), ..file.clone() }));
    assert!(!MvSync::should_analyze(&Track { album: "B".into(), ..audio("Chrome") }, &file), "a web page for music");
}

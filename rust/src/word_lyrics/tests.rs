use super::files::{parse_lyricsfile, parse_ttml};
use super::fit::{convert_line, find_offset, is_word_level};
use super::*;
use crate::chinese::to_traditional;
use crate::testing::{answer, random, FakeHttp};
use crate::types::Word;
use crate::user_file::tests::TempDir;

const SONG: [(f64, &str); 7] = [(10.0, "第一句測試歌詞"), (15.0, "第二行不同內容"), (20.0, "再來一段文字喔"), (25.0, "重複的副歌在這"), (30.0, "最後還有這一句"), (40.0, "重複的副歌在這"), (45.0, "真的結束了謝謝")];

fn stamp(sec: f64) -> String {
    format!("{:02}:{:06.3}", (sec / 60.0).floor(), sec % 60.0)
}

/// One word per character, 0.4 s each.
fn ttml_of<S: AsRef<str>>(lines: &[(f64, S)], shift: f64) -> String {
    let body: String = lines.iter().map(|(time, text)| {
        let at = |i: usize| stamp(time + shift + i as f64 * 0.4);
        let spans: String = text.as_ref().chars().enumerate().map(|(i, c)| format!(r#"<span begin="{}" end="{}">{c}</span>"#, at(i), at(i + 1))).collect();
        format!(r#"<p begin="{}" end="{}">{spans}</p>"#, at(0), at(text.as_ref().chars().count()))
    }).collect();
    format!("<tt><head><metadata/></head><body><div>{body}</div></body></tt>")
}

fn lyricsfile_of(lines: &[(f64, &str)]) -> String {
    let rows = lines.iter().map(|(time, text)| {
        let words: String = text.chars().enumerate().map(|(i, c)| format!("  - text: {c}\n    start_ms: {}\n", time * 1000.0 + i as f64 * 400.0)).collect();
        format!("- text: {text}\n  start_ms: {}\n  words:\n{words}", time * 1000.0)
    });
    format!("lines:\n{}", rows.collect::<String>())
}

fn plain_line(time: f64, text: &str) -> Line {
    Line { time, text: text.into(), ..Line::default() }
}

fn base_of<S: AsRef<str>>(lines: &[(f64, S)]) -> Lyrics {
    let synced_lines = lines.iter().map(|(t, text)| plain_line(*t, text.as_ref())).collect();
    Lyrics { track_name: "測試歌".into(), artist_name: "某歌手".into(), synced_lines, ..Lyrics::default() }
}

fn track(duration: f64) -> Track {
    Track { title: "測試歌".into(), artist: "某歌手".into(), duration: Some(duration), ..Track::default() }
}

fn joined(line: &Line) -> bool {
    line.words.as_ref().is_none_or(|words| words.iter().map(|w| w.text.as_str()).collect::<String>() == line.text)
}

fn amll_row(file: &str, name: &str, artist: &str) -> String {
    json!({ "metadata": [["musicName", [name]], ["artists", [artist]]], "rawLyricFile": file }).to_string()
}

fn unison_with(lyrics: String) -> String {
    json!({ "success": true, "data": { "song": "測試歌", "artist": "某歌手", "format": "ttml", "videoId": "abc_123", "lyrics": lyrics, "submitter": { "keyId": "k1", "displayName": "小明" } } }).to_string()
}
fn unison() -> String {
    unison_with(ttml_of(&SONG, 0.0))
}

/// What the servers answer: (part of the address, the body). "!" = no connection; everything else is a 404.
fn network(routes: Vec<(&'static str, String)>) -> Arc<FakeHttp> {
    FakeHttp::new(move |url| match routes.iter().find(|(part, _)| url.contains(part)) {
        Some((_, body)) if body == "!" => Err(Error::Failed("offline".into())),
        Some((_, body)) => answer(200, body.clone()),
        None if url.contains("index.jsonl") => answer(200, amll_row("9-9-z.ttml", "別的歌", "別人")),
        None if url.contains("lrclib") => answer(200, "[]"),
        None => answer(404, ""),
    })
}

fn service(http: &Arc<FakeHttp>, dir: Option<&TempDir>) -> WordLyricsService {
    WordLyricsService::new(http.clone(), Arc::new(Lrclib::new(http.clone())), dir.map(|d| d.0.clone()))
}

fn find(svc: &WordLyricsService, track: &Track, base: Option<&Lyrics>) -> Result<Option<WordLyrics>, Error> {
    svc.find(track, base, false, &|s, _| s.to_string(), &Cancel::new())
}

fn source(found: Result<Option<WordLyrics>, Error>) -> Option<String> {
    found.expect("every source answered").map(|f| f.source)
}

#[test]
fn ttml_words_spaces_and_entities_without_translations() {
    let lines = parse_ttml(r#"<tt><body><div>
    <p begin="0:09.5" end="0:12"><span begin="0:09.5" end="0:10">Rock</span> <span begin="0:10" end="0:10.4">&amp;</span> <span begin="0:10.4" end="0:11">ro</span><span begin="0:11" end="0:11.5">ll</span><span ttm:role="x-translation" xml:lang="zh">搖滾</span><span ttm:role="x-bg" begin="0:11" end="0:12"><span begin="0:11" end="0:12">(yeah)</span></span></p>
    <p begin="1:02:03.25" end="1:02:05">no words here &#39;&#x2F; &nope;</p>
  </div></body></tt>"#);
    assert_eq!(lines[0].text, "Rock & roll");
    let words: Vec<_> = lines[0].words.as_ref().unwrap().iter().map(|w| (w.time, w.end, w.text.as_str())).collect();
    assert_eq!(words, [(9.5, 10.0, "Rock "), (10.0, 10.4, "& "), (10.4, 11.0, "ro"), (11.0, 11.5, "ll")]);
    assert_eq!((lines[1].time, lines[1].text.as_str(), &lines[1].words), (3723.25, "no words here '/ &nope;", &None));
}

#[test]
fn ttml_breaks_and_readings_are_not_shown_as_letters() {
    let lines = parse_ttml(r#"<tt><body><div>
    <p begin="1" end="4"><span begin="1" end="2">Hello</span><br/><span begin="2" end="3">world</span><metadata/></p>
    <p begin="5" end="8">one<br />two<set></set></p>
    <p begin="9" end="12"><span tts:ruby="container" begin="9" end="10"><span tts:ruby="base">愛</span><span tts:ruby="textContainer"><span tts:ruby="text" begin="9" end="10">あい</span></span></span><span begin="10" end="11">を</span></p>
    <p begin="13" end="16"><span begin="13" end="13.5">の</span><span tts:ruby="container"><span tts:ruby="base">時</span><span tts:ruby="textContainer"><span tts:ruby="text" begin="14" end="14.5">と</span><span tts:ruby="text" begin="14.5" end="15">き</span></span></span></p>
    <p begin="17" end="20"><span tts:ruby="container"><span tts:ruby="base">空</span><span tts:ruby="text">そら</span></span><span begin="18" end="19">へ</span></p>
  </div></body></tt>"#);
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello world", "one two", "愛を", "の時", "空へ"]);
    let words = |i: usize| lines[i].words.as_ref().map(|w| w.iter().map(|w| (w.time, w.text.as_str())).collect::<Vec<_>>());
    assert_eq!((words(0), words(2)), (Some(vec![(1.0, "Hello "), (2.0, "world")]), Some(vec![(9.0, "愛"), (10.0, "を")])));
    // Another voice, or another word, has times of its own
    let base = r#"<span tts:ruby="container"><span tts:ruby="base">時</span><span tts:ruby="text" begin="14" end="15">とき</span></span>"#;
    for (more, expected) in [
        (r#"<span ttm:role="x-bg"><span tts:ruby="container"><span tts:ruby="base">空</span><span tts:ruby="text" begin="20" end="21">そら</span></span></span>"#, vec![(14.0, 15.0)]),
        (r#"<span tts:ruby="container" begin="16" end="17"><span tts:ruby="base">空</span><span tts:ruby="text" begin="16" end="17">そら</span></span>"#, vec![(14.0, 15.0), (16.0, 17.0)]),
    ] {
        let line = &parse_ttml(&format!(r#"<p begin="13" end="22">{base}{more}</p>"#))[0];
        assert_eq!(line.words.as_ref().map(|w| w.iter().map(|w| (w.time, w.end)).collect::<Vec<_>>()), Some(expected), "{more}");
    }
    assert_eq!((words(3), words(4)), (Some(vec![(13.0, "の"), (14.0, "時")]), None), "without any time for a word the line is shown as a whole");
}

#[test]
fn lyricsfile_words_end_where_the_next_one_starts() {
    let lines = parse_lyricsfile("version: '1.0'\nmetadata:\n  title: x\nlines:\r\n- text: It''s you\n  start_ms: 1000\n  end_ms: 2500\n  words:\n  - text: 'It''s '\n    start_ms: 1000\n  - text: you\n    start_ms: 1800\n- text: second\n  start_ms: 3000\nplain: |-\n  - text: not a line\n    start_ms: 1");
    assert_eq!(lines.len(), 2);
    let word = |time, end, text: &str| Word { time, end, text: text.into() };
    assert_eq!(lines[0].words, Some(vec![word(1.0, 1.8, "It's "), word(1.8, 2.5, "you")]));
    assert_eq!(lines[1].words, None);
    assert_eq!(parse_lyricsfile("lines:\n- text: |\n    folded\n  start_ms: 1"), [], "a notation it does not know is refused");
    assert_eq!(parse_lyricsfile("lines:\n  - text: a word before any line"), []);
}

#[test]
fn anything_unreadable_gives_no_lines() {
    for bad in ["", "x", "<tt>", "<p begin=\"x\"><span>", "</p>", "<p </p>", "<p x=\"é</p>>", "lines:", "lines:\n  start_ms: 5"] {
        assert_eq!(parse_ttml(bad), [], "{bad}");
        assert_eq!(parse_lyricsfile(bad), [], "{bad}");
    }
}

fn line_of(time: f64, words: &[&str]) -> Line {
    let words: Vec<Word> = words.iter().enumerate().map(|(i, text)| Word { time: time + i as f64, end: time + i as f64 + 1.0, text: text.to_string() }).collect();
    Line { time, end: Some(time + 2.0), text: words.iter().map(|w| w.text.as_str()).collect(), words: Some(words) }
}

#[test]
fn timing_whole_phrases_is_not_word_by_word() {
    let all = |words: &[&str]| SONG.iter().map(|(time, _)| line_of(*time, words)).collect::<Vec<_>>();
    assert!(is_word_level(&parse_ttml(&ttml_of(&SONG, 0.0))));
    assert!(!is_word_level(&all(&["第一句測", "試歌詞"])));
    assert!(is_word_level(&all(&["hello ", "big world"])), "two words together now and then is fine");
    assert!(!is_word_level(&all(&["ทดสอบเพลงนี้"])), "a script without spaces cannot be counted");
    let mostly_lines: Vec<Line> = parse_ttml(&ttml_of(&SONG, 0.0)).into_iter().enumerate().map(|(i, l)| if i < 4 { Line { words: None, ..l } } else { l }).collect();
    assert!(!is_word_level(&mostly_lines));
}

#[test]
fn any_constant_shift_is_found() {
    let mut next = random(5);
    for _ in 0..400 {
        let shift = (next(380.0) - 80.0).round() / 10.0;
        let base: Vec<(f64, &str)> = SONG.iter().map(|(t, text)| (t + (next(6.0) - 3.0).round() / 10.0, *text)).collect();
        let found = find_offset(&parse_ttml(&ttml_of(&SONG, 10.0 + shift)), &base_of(&base).synced_lines);
        assert!(found.is_some_and(|f| (f + shift + 10.0).abs() <= 0.31), "{shift} -> {found:?}");
    }
}

#[test]
fn another_song_or_arrangement_does_not_fit() {
    let base = base_of(&SONG).synced_lines;
    let other: Vec<Line> = SONG.iter().enumerate().map(|(i, (t, _))| plain_line(*t, &format!("完全無關的句子{i}"))).collect();
    assert_eq!(find_offset(&other, &base), None);
    let stretched: Vec<Line> = SONG.iter().map(|(t, text)| plain_line(t * 1.5, text)).collect();
    assert_eq!(find_offset(&stretched, &base), None);
}

#[test]
fn converting_keeps_words_and_line_in_step() {
    let line = line_of(1.0, &["后", "来", "里", "面"]);
    let same = convert_line(&line, &|s| s.replace("后来", "後來").replace("里面", "裡面"));
    assert_eq!(same.words.as_ref().unwrap().iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["後", "來", "裡", "面"]);
    let longer = convert_line(&line, &|s| s.replace('面', "面邊"));
    assert!(joined(&longer) && longer.text == "后来里面邊");
}

#[test]
fn words_change_nothing_about_how_a_line_is_converted() {
    const PARTS: [&str; 19] = ["互联网", "理发", "头发", "干杯", "U盘", "短信", "出租车", "里面", "后来", "挂断", "我", "的", "在", "上", " love ", "，", "皇后", "发", "面"];
    let mut next = random(9);
    for _ in 0..1500 {
        let text: String = (0..1 + next(6.9) as usize).map(|_| PARTS[next(18.9) as usize]).collect();
        let mut rest = text.trim().chars().peekable();
        let mut words = Vec::new();
        while rest.peek().is_some() { // cut anywhere, also in the middle of a word
            let at = words.len() as f64;
            words.push(Word { time: at, end: at + 1.0, text: rest.by_ref().take(1 + next(2.9) as usize).collect() });
        }
        if words.is_empty() {
            continue;
        }
        let count = words.len() as f64;
        let line = convert_line(&Line { time: 0.0, end: Some(count), text: text.trim().into(), words: Some(words) }, &to_traditional);
        assert_eq!(line.text, to_traditional(text.trim()));
        assert!(joined(&line), "{text}: words and line differ");
        let words = line.words.unwrap();
        assert!(words.iter().all(|w| !w.text.is_empty()), "every step colours something");
        assert!(words[0].time == 0.0 && words.last().unwrap().end == count, "the whole time is covered");
        assert!(words.windows(2).all(|w| w[1].time == w[0].end));
    }
}

#[test]
fn amll_comes_first_and_is_moved_to_the_recording() {
    let http = network(vec![("index.jsonl", amll_row("1-2-a.ttml", "测试歌", "某歌手")), ("1-2-a.ttml", ttml_of(&SONG, 3.0))]);
    let found = find(&service(&http, None), &track(60.0), Some(&base_of(&SONG))).unwrap().unwrap();
    assert_eq!(found.source, "amll");
    assert!((found.lines[0].time - 10.0).abs() < 0.01 && (found.lines[0].words.as_ref().unwrap()[1].time - 10.4).abs() < 0.01);
    assert_eq!(http.count("unison") + http.count("lrclib"), 0);
}

#[test]
fn the_words_of_a_japanese_song_keep_their_own_characters() {
    let texts = |lines: &[(f64, &str)]| {
        let http = network(vec![("index.jsonl", amll_row("1-2-a.ttml", "测试歌", "某歌手")), ("1-2-a.ttml", ttml_of(lines, 0.0))]);
        let found = service(&http, None).find(&track(60.0), None, false, &crate::chinese::to_traditional_in, &Cancel::new()).unwrap().unwrap();
        assert!(found.lines.iter().all(joined));
        found.lines.into_iter().map(|l| l.text).filter(|t| !t.is_empty()).collect::<Vec<_>>()
    };
    let japanese = [(1.0, "声が聞こえる"), (6.0, "国境 永遠"), (11.0, "桜の下で"), (16.0, "会いたい"), (21.0, "学んだことは"), (26.0, "声が聞こえる")];
    assert_eq!(texts(&japanese), japanese.map(|l| l.1));
    let with_chinese = [&[(0.0, "作词 某某")][..], &japanese, &[(31.0, "国境（时间）")]].concat();
    let found = texts(&with_chinese);
    assert_eq!((found[0].as_str(), found[2].as_str(), found[7].as_str()), ("作詞 某某", "国境 永遠", "國境（時間）"), "as in the lyrics without words");
    let mixed = [(1.0, "声音里的国家"), (6.0, "声が聞こえる"), (11.0, "我们的时间"), (16.0, "学会了"), (21.0, "会いたい"), (26.0, "头发")];
    assert_eq!(texts(&mixed), ["聲音裡的國家", "声が聞こえる", "我們的時間", "學會了", "会いたい", "頭髮"]);
}

#[test]
fn a_difference_as_small_as_line_times_are_inaccurate_is_left_alone() {
    let http = network(vec![("index.jsonl", amll_row("1-2-a.ttml", "測試歌", "某歌手")), ("1-2-a.ttml", ttml_of(&SONG, 0.4))]);
    let found = find(&service(&http, None), &track(60.0), Some(&base_of(&SONG))).unwrap().unwrap();
    assert!((found.lines[0].time - 10.4).abs() < 0.01);
}

#[test]
fn other_lyrics_under_the_same_name_are_refused() {
    let other: Vec<(f64, String)> = SONG.iter().enumerate().map(|(i, (t, _))| (*t, format!("完全無關的句子{i}"))).collect();
    let http = network(vec![("index.jsonl", amll_row("1-2-a.ttml", "測試歌", "某歌手")), ("1-2-a.ttml", ttml_of(&other, 0.0)), ("unison", unison())]);
    assert_eq!(source(find(&service(&http, None), &track(60.0), Some(&base_of(&SONG)))).as_deref(), Some("unison"));
}

#[test]
fn unusable_entries_of_the_song_list_are_never_downloaded() {
    let odd_name = json!({ "metadata": [["musicName", "測試歌"], ["artists", ["某歌手"]]], "rawLyricFile": "1-1-b.ttml" }).to_string();
    let odd_list = json!({ "metadata": [["musicName", [5, null]], ["artists", ["某歌手"]]], "rawLyricFile": "1-1-c.ttml" }).to_string();
    let rows = [amll_row("1-2-a.ttml", "測試歌", "別人"), amll_row("../../evil.ttml", "測試歌", "某歌手"), "not json".into(), odd_name, odd_list];
    let http = network(vec![("index.jsonl", rows.join("\n"))]);
    assert_eq!(source(find(&service(&http, None), &track(60.0), Some(&base_of(&SONG)))), None);
    assert_eq!(http.count(".ttml"), 0);
}

#[test]
fn lrclib_words_when_real_then_unison_with_its_credit() {
    let record = |file: &str| json!([{ "trackName": "測試歌", "artistName": "某歌手", "duration": 60, "hasWordSync": true, "lyricsfile": file }]).to_string();
    let real = lyricsfile_of(&SONG);
    let http = network(vec![("lrclib", record(&real)), ("unison", unison())]);
    assert_eq!(source(find(&service(&http, None), &track(60.0), Some(&base_of(&SONG)))).as_deref(), Some("lrclib"));

    let without_words: Vec<&str> = real.lines().filter(|l| !l.starts_with("  - text") && !l.starts_with("    start")).collect();
    let http = network(vec![("lrclib", record(&without_words.join("\n"))), ("unison", unison())]);
    let found = find(&service(&http, None), &track(60.0), Some(&base_of(&SONG))).unwrap().unwrap();
    let credit = Credit { text: "Lyrics from Unison · submitted by 小明".into(), url: "https://unison.betterlyrics.org/song/abc_123".into(), submitter_url: "https://unison.betterlyrics.org/curator/k1".into() };
    let last = found.lines.last().unwrap();
    assert_eq!((last.text.as_str(), &last.words), (credit.text.as_str(), &None), "the credit closes the lyrics");
    assert_eq!(found.credit, Some(credit));
}

#[test]
fn without_line_lyrics_words_longer_than_the_track_are_refused() {
    let http = network(vec![("unison", unison())]);
    assert_eq!(source(find(&service(&http, None), &track(60.0), None)).as_deref(), Some("unison"));
    assert_eq!(source(find(&service(&http, None), &track(35.0), None)), None);
}

#[test]
fn answers_are_remembered_but_not_while_a_source_was_down() {
    let dir = TempDir::new();
    let base = base_of(&SONG);
    let down = network(vec![("unison", "!".into())]);
    assert_eq!(find(&service(&down, Some(&dir)), &track(60.0), Some(&base)), Err(Error::Unavailable));
    let up = network(vec![("unison", unison())]);
    let first = find(&service(&up, Some(&dir)), &track(60.0), Some(&base)).unwrap();
    assert_eq!(first.as_ref().unwrap().source, "unison");
    let again = network(vec![]);
    assert_eq!(find(&service(&again, Some(&dir)), &track(60.0), Some(&base)).unwrap(), first);
    assert_eq!(again.count(""), 0);
}

/// Whichever of the three sources, or the file of one, cannot be reached.
#[test]
fn no_words_is_only_remembered_when_every_source_has_said_so() {
    let row = || amll_row("1-2-a.ttml", "測試歌", "某歌手");
    let base = base_of(&SONG);
    for amll in [vec![], vec![("index.jsonl", "!".to_string())], vec![("index.jsonl", row()), ("1-2-a.ttml", "!".into())]] {
        for lrclib in [vec![], vec![("lrclib", "!".to_string())]] {
            for unison_is in [vec![], vec![("unison", "!".to_string())]] {
                let routes = [&amll[..], &lrclib[..], &unison_is[..]].concat();
                let is_down = routes.iter().any(|(_, body)| body == "!");
                let what = format!("{routes:?}");
                let dir = TempDir::new();
                let first = find(&service(&network(routes), Some(&dir)), &track(60.0), Some(&base));
                assert_eq!(first, if is_down { Err(Error::Unavailable) } else { Ok(None) }, "{what}");
                let up = network(vec![("unison", unison())]);
                let next = source(find(&service(&up, Some(&dir)), &track(60.0), Some(&base)));
                assert_eq!((next.as_deref(), up.count("") > 0), if is_down { (Some("unison"), true) } else { (None, false) }, "{what}");
            }
        }
    }
}

#[test]
fn a_cancelled_lookup_does_not_ask_the_next_source() {
    let cancel = Cancel::new();
    let seen = cancel.clone();
    let http = FakeHttp::new(move |_| {
        seen.cancel();
        answer(200, "")
    });
    let svc = service(&http, None);
    assert_eq!(svc.find(&track(60.0), Some(&base_of(&SONG)), false, &|s, _| s.into(), &cancel), Err(Error::Cancelled));
    assert_eq!(http.count("unison") + http.count("lrclib"), 0);
}

fn long_song() -> Vec<(f64, String)> {
    (0..50u32).map(|i| (10.0 + i as f64 * 4.0, format!("第{}句測試歌詞", char::from_u32(0x4e00 + i * 7).unwrap()))).collect()
}

fn unison_answer(lines: &[(f64, String)], duration: f64) -> Option<String> {
    let http = network(vec![("unison", unison_with(ttml_of(lines, 0.0)))]);
    source(find(&service(&http, None), &track(duration), Some(&base_of(&long_song()))))
}

#[test]
fn only_a_part_of_the_song_or_another_arrangement_does_not_replace_line_lyrics() {
    let long = long_song();
    for part in [&long[..8], &long[..20], &long[25..]] {
        assert_eq!(unison_answer(part, 215.0), None, "{} of 50 lines", part.len());
    }
    assert_eq!(unison_answer(&long, 215.0).as_deref(), Some("unison"));
    for cut in [10, 23, 30, 40] {
        let other: Vec<_> = long.iter().enumerate().map(|(i, (t, text))| (if i < cut { *t } else { t + 20.0 }, text.clone())).collect();
        assert_eq!(unison_answer(&other, 240.0), None, "20 s inserted after line {cut}");
    }
}

#[test]
fn a_hostile_or_huge_file_is_refused_quickly() {
    let base = base_of(&SONG).synced_lines;
    for bad in ["<p ".repeat(300_000), format!("<p a=\"1\">{}", "<span ".repeat(150_000)), format!("<p a=\"1\">{}</p>", "<span begin=\"1\" end=\"2\">".repeat(40_000)), ttml_of(&[(1.0, "xxxxx")], 0.0).repeat(5000)] {
        let started = Instant::now();
        let lines = parse_ttml(&bad);
        is_word_level(&lines);
        find_offset(&lines, &base);
        assert!(started.elapsed() < Duration::from_secs(3), "{}… took {:?}", &bad[..12], started.elapsed());
    }
}

#[test]
fn more_data_than_any_lyrics_need_is_refused() {
    let http = network(vec![("unison", " ".repeat(LYRICS_MAX_BYTES as usize + 1))]);
    assert_eq!(find(&service(&http, None), &track(60.0), None), Err(Error::Unavailable));
}

#[test]
fn a_login_page_does_not_replace_the_song_list() {
    let dir = TempDir::new();
    let base = base_of(&SONG);
    let with_index = |index: String| network(vec![("index.jsonl", index), ("1-2-a.ttml", ttml_of(&SONG, 0.0))]);
    for broken in ["<html>please log in</html>", ""] {
        assert_eq!(find(&service(&with_index(broken.into()), Some(&dir)), &track(60.0), Some(&base)), Err(Error::Unavailable));
    }
    let good = with_index(amll_row("1-2-a.ttml", "測試歌", "某歌手"));
    assert_eq!(source(find(&service(&good, Some(&dir)), &track(60.0), Some(&base))).as_deref(), Some("amll"));
    let file = dir.0.join(INDEX_FILE);
    let mut stored: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    stored["checkedAt"] = json!(0);
    std::fs::write(&file, stored.to_string()).unwrap();
    let later = with_index("<html></html>".into());
    let found = service(&later, Some(&dir)).find(&track(60.0), Some(&base), true, &|s, _| s.into(), &Cancel::new());
    assert_eq!(source(found).as_deref(), Some("amll"), "the list of yesterday is used");
    assert_eq!(later.count("index.jsonl"), 1);
}

#[test]
fn a_song_list_that_cannot_be_reached_is_not_waited_for_with_every_song() {
    let http = network(vec![("index.jsonl", "!".into()), ("unison", unison())]);
    let svc = service(&http, None);
    for _ in 0..4 {
        find(&svc, &track(60.0), Some(&base_of(&SONG))).unwrap();
    }
    assert_eq!(http.count("index.jsonl"), 1);
}

#[test]
fn a_remembered_answer_that_cannot_be_used_is_asked_for_again() {
    let dir = TempDir::new();
    let http = network(vec![("unison", unison())]);
    let look = || source(find(&service(&http, Some(&dir)), &track(60.0), Some(&base_of(&SONG))));
    look();
    let file = std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with("words-")).unwrap();
    for found in [json!({}), json!({ "lines": 5 }), json!({ "lines": [{}] })] {
        std::fs::write(&file, json!({ "savedAt": now_ms(), "found": found }).to_string()).unwrap();
        assert_eq!(look().as_deref(), Some("unison"));
    }
    assert_eq!(http.count("unison"), 4);
}

#[test]
fn a_long_break_is_empty() {
    let http = network(vec![("unison", unison())]);
    let lines = find(&service(&http, None), &track(60.0), Some(&base_of(&SONG))).unwrap().unwrap().lines;
    let blanks: Vec<&Line> = lines.iter().filter(|l| l.text.is_empty()).collect();
    assert_eq!(blanks.len(), 1, "only between 30 s and 40 s");
    assert!(blanks[0].time > 32.8 && blanks[0].time < 40.0);
    assert!(lines.windows(2).all(|l| l[1].time >= l[0].time));
}

#[test]
fn a_line_without_an_end_lasts_as_long_as_its_words() {
    let no_end = regex!(r#"(<p begin="[^"]+") end="[^"]+""#).replace_all(&ttml_of(&SONG, 0.0), "$1").into_owned();
    let lines = parse_ttml(&no_end);
    assert_eq!(lines.len(), 7);
    assert!((lines[6].end.unwrap() - 47.8).abs() < 1e-6);
}

#[test]
fn no_words_is_only_remembered_for_the_same_line_lyrics() {
    let dir = TempDir::new();
    let other: Vec<(f64, String)> = SONG.iter().enumerate().map(|(i, (t, _))| (*t, format!("現場版改編的詞{i}"))).collect();
    let http = network(vec![("unison", unison())]);
    let look = |base: &Lyrics| source(find(&service(&http, Some(&dir)), &track(60.0), Some(base)));
    assert_eq!(look(&base_of(&other)), None);
    assert_eq!(look(&base_of(&other)), None);
    assert_eq!(http.count("unison"), 1, "remembered for the same lyrics");
    assert_eq!(look(&base_of(&SONG)).as_deref(), Some("unison"));
}

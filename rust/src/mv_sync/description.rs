//! The lyrics that labels and singers write into the description of a music video, between the credits and the links.
//! There is no format for it, so this looks for many short Chinese lines in a row, and rather finds nothing than credits.

use crate::lyrics_service::{regex, MAX_LINES};
use crate::types::Reading;
use crate::util::js_len;

const MIN_CHINESE_LINES: usize = 10;
const MAX_LINE: usize = 60;
/// Four of five lines of a song are no longer than this; the sentences of a story are, and have commas.
const USUAL_LINE: usize = 19;
/// A translation has about as many lines as what is sung.
const AS_MANY: std::ops::RangeInclusive<f64> = 0.6..=1.6;
const LONGEST_LINE_SEC: u32 = 15;
/// So many lines in Japanese or Korean show that the song is not a Chinese one.
const MIN_FOREIGN_LINES: usize = 5;

/// What a row looks like by itself.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Text,
    /// Speaks of music or thanks somebody.
    Credit,
    /// Belongs to the song when so many of its lines stand before and after it.
    Odd(usize),
    /// Links, headings, credits, sentences.
    Never,
}

pub(super) fn is_chinese(row: &str) -> bool {
    regex!(r"\p{Han}").find_iter(row).take(2).count() == 2
}

/// Japanese or Korean.
pub(super) fn is_other_script(row: &str) -> bool {
    row.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{ac00}'..='\u{d7af}').contains(&c))
}

/// "Verse 1", "(男)", "副歌:", "*", "[Chorus: 某某]": says who sings or which part comes, and is no line of the song.
fn is_part_name(row: &str) -> bool {
    regex!(r"(?i)^\W*(?:rap|verse|(?:pre-?|post-?)?chorus|bridge|hook|repeat|intro|outro|男|女|合|合唱|主歌|副歌|間奏|间奏|歌詞|歌词|lyrics?)?[\W\d]*$").is_match(row)
        || regex!(r"(?i)^[\[(（【]\s*(?:rap|verse|(?:pre-?|post-?)?chorus|bridge|hook|intro|outro|主歌|副歌|間奏|间奏|導歌|导歌)[^\])）】]*[\])）】]$").is_match(row)
}

fn is_lyrics_heading(row: &str) -> bool {
    regex!(r"(?i)^\W*(?:歌詞|歌词|가사|lyrics?)(?:\W*(?:歌詞|歌词|lyrics?))?\W*$").is_match(row)
}

/// Somebody has written above it that these are the lyrics.
pub(super) fn has_heading(description: &str) -> bool {
    description.lines().any(is_lyrics_heading)
}

/// What a row says about those that follow.
#[derive(Clone, Copy, PartialEq)]
enum Heading {
    Lyrics,
    Translation,
    /// "中文歌詞" does not say that it is a translation: that of a Chinese song is called the same when there is one in
    /// Japanese as well.
    Other,
}

fn heading(row: &str) -> Option<Heading> {
    if is_lyrics_heading(row) {
        return Some(Heading::Lyrics);
    }
    let name = row.trim_matches(|c: char| !c.is_alphanumeric());
    if js_len(name) > 32 {
        return None;
    }
    let translation = regex!(r"(?i)^(?:(?:[繁簡简][體体])?(?:中文|日文|日語|日语|韓文|韩文|韓語|韩语|英文|歌詞|歌词)*(?:翻譯|翻译|中譯|中译|對照|对照|字幕)(?:歌詞|歌词)?(?:\W+(?:\w+ )?translation)?|(?:\w+ )?(?:lyrics? )?translation|(?:中国語|日本語|英語|韓国語)?(?:訳|和訳|対訳|翻訳|字幕)|(?:한국어|중국어|일본어)?\s*번역)$");
    let other = regex!(r"(?i)^(?:(?:[繁簡简][體体])?(?:中文|中国語|日文|日語|日语|日本語|韓文|韩文|韓語|韩语|英文|原文|한국어|chinese|japanese|korean|english|original)\s*(?:歌詞|歌词|가사|lyrics?)?(?:\W+(?:(?:chinese|japanese|korean|english|original) )?lyrics)?|(?:中文|日文|韓文|韩文|英文|歌詞|歌词)*(?:翻譯|翻译|中譯|中译)\s*[:：].*|羅馬拼音|罗马拼音|羅馬音|罗马音|拼音|romani[sz]ation|romaji|romanized)$");
    if translation.is_match(name) { Some(Heading::Translation) } else { other.is_match(name).then_some(Heading::Other) }
}

fn kind_of(row: &str) -> Row {
    let never = regex!(r"(?i)https?:|www\.|[。；@#©℗｜|【】《》▎▶❖❚_＿]|^\d{1,2}[\s.、)]|^(?:OP|SP|ISRC|director|produce[rd]?|mix(?:ing|ed)?|master(?:ing|ed)?|engineer|vocals?|guitars?|bass|drums?|editor|stylist|make-?up|records?)\b|^(?:詞曲|词曲|詞|词|曲|編|编)\s*[:：/]|(?:facebook|instagram|youtube|spotify|kkbox)\b");
    // Words of a job or a number are rare in a song, but they are there
    let odd = regex!(r"(?i)[:：]\s*\S|\d{4}(?:[^\d年]|$)|\b(?:OP|SP|official|video|director|produce[rd]?|production|mix(?:ing|ed)?|master(?:ing|ed)?|engineer|studio|vocals?|guitars?|bass|drums?|camera|editor|stylist|make-?up|records?|entertainment)\b");
    let credit = regex!(r"作詞|作词|作曲|原唱|演唱|合唱|填詞|填词|編曲|编曲|製作|制作|監製|监制|導演|导演|攝影|摄影|剪接|剪輯|剪辑|燈光師|灯光师|錄音|录音|混音|母帶|母带|後製|后期|美術|美术|化妝|化妆|髮型|发型|造型|吉他手|鼓手|貝斯|贝斯|鍵盤|键盘|弦樂|弦乐|和聲|和声|執行|执行|統籌|统筹|企劃|企划|助理|場地|场地|感謝|感谢|演出|主演|演員|演员|主唱|經紀|经纪|發行|发行|器材|設計|设计|公司|工作室|唱片|專輯|专辑|單曲|单曲|樂團|乐团|頻道|频道|訂閱|订阅|按讚|按赞|點讚|点赞|小鈴鐺|小铃铛|收聽|收听|數位平台|版權|版权|更多資訊|更多资讯|\d{4}年|製片|制片|調色|调色|場務|场务|場記|梳化|字幕|司機|司机|道具|監督|照明|撮影|録音|編集|衣装|衣裝|出演|^\p{Han}{2,4}\s+[A-Z][A-Za-z.'’]*[\s-][A-Za-z.,'’&\s-]*$");
    // "你說：..."
    let speech = regex!(r"(?:說|说|問|问|道|喊|想|講|讲|話|话|答|唱|叫|我|你|妳|他|她|它|們|们|是)\s*[:：]");
    // "男：..." is a line of a duet
    let words = regex!(r"^[(（]?(?:男|女|合|合唱)[)）]?\s*[:：]\s*").replace(row, "");
    let (is_odd, is_credit) = (odd.is_match(&words), credit.is_match(row));
    match () {
        _ if js_len(row) > MAX_LINE || never.is_match(&words) || (is_odd && is_credit) => Row::Never,
        _ if is_credit => Row::Credit,
        _ if is_odd => Row::Odd(if speech.is_match(&words) { 1 } else { 3 }),
        _ => Row::Text,
    }
}

/// "王小明", "化妝 陳一二", "晴天": rows of names. A song has such short lines too, but not nearly only those.
fn is_name(row: &str) -> bool {
    regex!(r"^\p{Han}{2,4}(?:[\s、/]+\p{Han}{2,3})?$").is_match(row)
}

/// Lines one after the other.
struct Part<'a> {
    rows: Vec<&'a str>,
    heading: Option<Heading>,
    /// Nothing but headings stands between the part before and this one.
    is_next: bool,
}

impl Part<'_> {
    fn count(&self, is: fn(&str) -> bool) -> usize {
        self.rows.iter().filter(|row| is(row)).count()
    }

    /// How the words of a Japanese or Korean song are pronounced.
    fn is_romanized(&self) -> bool {
        !self.rows.iter().any(|row| is_other_script(row) || regex!(r"\p{Han}").is_match(row))
    }

    fn is_foreign(&self) -> bool {
        self.count(is_other_script) * 2 > self.rows.len()
    }

    fn is_song(&self) -> bool {
        let rows = &self.rows;
        let mut lengths: Vec<usize> = rows.iter().map(|row| js_len(row)).collect();
        lengths.sort_unstable();
        let is_story = lengths.get(lengths.len() * 4 / 5).is_some_and(|l| *l > USUAL_LINE) && rows.iter().filter(|row| row.contains('，')).count() * 10 > rows.len() * 3;
        let is_list = self.count(is_name) * 10 > rows.len() * 8;
        !is_story && !is_list && rows.len() >= MIN_CHINESE_LINES
    }
}

/// Odd rows are only taken for lines of the song when somebody has written that these are `lyrics`.
fn parts_of<'a>(rows: &[&'a str], are_lyrics: bool) -> Vec<Part<'a>> {
    let headings: Vec<Option<Heading>> = rows.iter().map(|row| heading(row)).collect();
    let kinds: Vec<Row> = rows.iter().zip(&headings).map(|(row, heading)| if heading.is_some() { Row::Never } else { kind_of(row) }).collect();

    let is_text = |i: usize| kinds.get(i) == Some(&Row::Text);
    let margin = |i: usize| match kinds.get(i) {
        Some(Row::Credit) => Some(1),
        Some(Row::Odd(n)) if are_lyrics => Some(*n),
        _ => None,
    };
    let is_line = |i: usize| is_text(i) || margin(i) == Some(1);
    let is_inside = |i: usize| {
        let first = if i > 0 && margin(i - 1).is_some() { i - 1 } else { i };
        let last = if margin(i + 1).is_some() { i + 1 } else { i };
        // Two in a row may happen, more are a list. So are two credits
        let is_list = last - first > 1 || (first < last && kinds[first] == Row::Credit && kinds[last] == Row::Credit);
        let needed = (first..=last).filter_map(margin).fold(last - first + 1, usize::max);
        !is_list && first >= needed && is_text(first - 1) && is_text(last + 1) && (2..=needed).all(|by| is_line(first - by) && is_line(last + by))
    };
    let mut parts: Vec<Part> = Vec::new();
    let (mut is_open, mut last_heading, mut is_next) = (false, None, false);
    for (i, row) in rows.iter().enumerate() {
        let belongs = is_text(i) || (margin(i).is_some() && is_inside(i));
        if belongs && !is_open {
            parts.push(Part { rows: Vec::new(), heading: last_heading.take(), is_next });
            is_next = true;
        }
        if belongs {
            parts.last_mut().expect("just made").rows.push(row);
        }
        last_heading = headings[i].or(last_heading);
        is_next &= belongs || headings[i].is_some();
        is_open = belongs;
    }
    parts
}

/// "[01:02.50]" before a line. Those of a long video with many songs are its chapters, and stay what they are.
fn without_times(rows: Vec<&str>) -> Vec<&str> {
    let clock = regex!(r"^(?:\[(\d{1,2}):(\d{2})(?:[.:]\d{1,3})?\]\s*)+");
    let times: Vec<u32> = rows.iter().filter_map(|row| clock.captures(row)).filter_map(|m| Some(m[1].parse::<u32>().ok()? * 60 + m[2].parse::<u32>().ok()?)).collect();
    let mut gaps: Vec<u32> = times.windows(2).map(|pair| pair[1].saturating_sub(pair[0])).collect();
    gaps.sort_unstable();
    if gaps.get(gaps.len() / 2).is_some_and(|gap| *gap > LONGEST_LINE_SEC) {
        return rows;
    }
    rows.into_iter().map(|row| clock.find(row).map_or(row, |found| &row[found.end()..])).collect()
}

/// The lines of the song, or none.
pub(super) fn lyrics_in(description: &str) -> Vec<String> {
    let rows: Vec<&str> = without_times(description.lines().map(str::trim).collect()).into_iter().filter(|row| !is_part_name(row) || (!row.is_empty() && heading(row).is_some())).collect();
    let parts = parts_of(&rows, has_heading(description));
    let count = |part: &Part| part.count(is_chinese);
    let Some(at) = (0..parts.len()).max_by_key(|at| count(&parts[*at])).filter(|at| count(&parts[*at]) >= MIN_CHINESE_LINES && parts[*at].is_song()) else { return Vec::new() };

    // A Japanese or Korean song is often there twice, one right after the other. What is sung comes first, unless a
    // heading says otherwise
    let chinese = &parts[at];
    let is_original = |part: &&Part| part.is_foreign() && part.is_song() && part.heading != Some(Heading::Translation) && AS_MANY.contains(&(part.rows.len() as f64 / chinese.rows.len() as f64));
    // 日文, 羅馬拼音, 中文
    let first = if at >= 2 && parts[at - 1].is_romanized() && parts[at - 1].is_next { at - 1 } else { at };
    let before = first.checked_sub(1).map(|i| &parts[i]).filter(|part| chinese.is_next && (part.heading.is_some() || chinese.heading != Some(Heading::Lyrics)));
    let after = parts.get(at + 1).filter(|part| part.is_next && chinese.heading == Some(Heading::Translation));
    let foreign_lines: usize = parts.iter().map(|part| part.count(is_other_script)).sum();
    let song = match before.filter(is_original).or(after.filter(is_original)) {
        _ if chinese.is_foreign() => chinese,
        Some(original) => original,
        None if chinese.heading == Some(Heading::Translation) && foreign_lines >= MIN_FOREIGN_LINES => return Vec::new(), // of words that could not be found
        None => chinese,
    };
    song.rows.iter().take(MAX_LINES).map(|row| row.to_string()).collect()
}

/// What YouTube itself writes below the videos it makes from the sound of a record: "Song · Singer · Another singer".
pub(super) fn names_in(description: &str) -> Option<Reading> {
    let mut rows = description.lines().map(str::trim).filter(|row| !row.is_empty());
    rows.next().filter(|row| row.starts_with("Provided to YouTube by"))?;
    let mut names = rows.next()?.split(" · ").map(str::trim);
    let (title, artist) = (names.next()?, names.next()?);
    (!title.is_empty() && !artist.is_empty()).then(|| Reading { artist: artist.into(), title: title.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: [&str; 12] = [
        "清晨的窗 還沒有亮", "我把昨天 摺進口袋", "沿著河岸 慢慢地走", "風知道我 想去哪裡", "Oh oh 不用回頭", "雨停之後 路會更長",
        "燈火一盞 一盞熄了", "你的名字 還留在牆上", "感謝那天 你沒有說再見", "我學會了 一個人唱", "Baby 夜晚 不再漫長", "明天的海 等我靠岸",
    ];

    fn between(before: &str, after: &str) -> Vec<String> {
        lyrics_in(&format!("{before}\n{}\n\n{}\n{after}", SONG[..6].join("\n"), SONG[6..].join("\r\n")))
    }

    #[test]
    fn finds_the_song_between_the_credits() {
        assert_eq!(between("", ""), SONG);
        assert_eq!(between("某某《靠岸》Official Music Video\n數位收聽：https://example.com\n\n作詞：某某\n作曲：某某\n\n歌詞\n[Verse 1]", "\n導演 Director 某某\n攝影 某某\n製作公司 某某影像\n#靠岸 #某某"), SONG);
        assert_eq!(between("新歌說的是一個人離開家鄉，在海邊等船的故事。\n▎歌詞 Lyrics", "製作人 某某\n編曲 某某\n錄音師 某某"), SONG);
    }

    #[test]
    fn a_year_or_who_sings_does_not_cut_the_song() {
        let year = format!("{}\n1999年的那場雪\n{}", SONG[..6].join("\n"), SONG[6..].join("\n"));
        assert_eq!(lyrics_in(&year).len(), 13);
        let duet: Vec<String> = SONG.iter().enumerate().map(|(i, row)| format!("{}{row}", ["男：", "", "女: ", "(合)", "", ""][i % 6])).collect();
        assert_eq!(lyrics_in(&duet.join("\n")), duet);
    }

    #[test]
    fn songs_with_english_words_and_commas_are_songs() {
        let mixed = ["當你說 Wow", "我把整個夏天留在這一座小小的島上，等你", "Come on, come on, 再靠近一點", "No, no, 別說再見, 別走"].repeat(4);
        assert_eq!(lyrics_in(&mixed.join("\n")), mixed);
    }

    #[test]
    fn a_line_of_the_song_may_sound_like_a_credit_but_credits_are_no_song() {
        assert!(between("", "").contains(&SONG[8].to_string()), "a line with 感謝");
        let credits = ["導演", "副導", "製片", "攝影師", "攝影助理", "燈光師", "剪接師", "調色師", "化妝師", "造型師", "美術", "場務", "執行製作", "特別感謝"];
        let list = |row: fn(&str) -> String| credits.iter().map(|job| row(job)).collect::<Vec<_>>().join("\n");
        assert_eq!(lyrics_in(&list(|job| format!("{job}：王小明"))), [""; 0]);
        assert_eq!(lyrics_in(&list(|job| format!("{job} 王小明"))), [""; 0]);
        assert_eq!(lyrics_in(&list(|job| format!("{job} Director 王小明"))), [""; 0]);
        let jobs = ["調色師", "場務", "製片", "梳化", "字幕", "司機", "茶水", "場記", "道具", "收音", "側拍", "動畫"];
        assert_eq!(lyrics_in(&jobs.map(|job| format!("{job} 王小明")).join("\n")), [""; 0]);
        assert_eq!(lyrics_in(&["王小明", "陳一二", "林三四", "李小華"].repeat(4).join("\n")), [""; 0]);
        let people: Vec<String> = ["王大明", "李小華", "陳一二", "林三四"].repeat(4).iter().enumerate().map(|(i, name)| format!("{name} Someone Wang-{}", "A".repeat(i + 1))).collect();
        assert_eq!(lyrics_in(&people.join("\n")), [""; 0]);
    }

    #[test]
    fn stories_song_lists_and_short_quotes_are_no_song() {
        let story = ["那一年我們在海邊住了很久，每天看著船進港又離開，誰也沒有先開口", "後來他搬走了，我才開始寫這首歌，寫了又改，改了又寫"].repeat(8);
        assert_eq!(lyrics_in(&story.join("\n")), [""; 0]);
        let short_story = ["海邊的歌聲來自一種平凡而安靜的生活方式", "它陪著大家慢慢長大，也陪著大家慢慢地變老", "聽的時候，心裡總是暖的", "唱的人說，這是寫給遠方的母親的一封長長的信"].repeat(4);
        assert_eq!(lyrics_in(&short_story.join("\n")), [""; 0]);
        let about = ["《靠岸》是一首安靜的歌", "寫在一個下雨的晚上", "《靠岸》也是專輯的名字"].repeat(6);
        assert_eq!(lyrics_in(&about.join("\n")), [""; 0]);
        let list: Vec<String> = (1..20).map(|n| format!("{n}. 清晨的窗")).collect();
        assert_eq!(lyrics_in(&list.join("\n")), [""; 0]);
        let list: Vec<String> = (1..20).map(|n| format!("{n:02} 清晨的窗邊")).collect();
        assert_eq!(lyrics_in(&list.join("\n")), [""; 0]);
        assert_eq!(lyrics_in(&["晴天", "七里香", "稻香", "夜曲", "靠岸"].repeat(3).join("\n")), [""; 0]);
        assert_eq!(lyrics_in(&SONG[..5].join("\n")), [""; 0]);
        assert_eq!(lyrics_in(""), [""; 0]);
    }

    const JAPANESE: [&str; 12] = [
        "夜明けの窓が まだ暗い", "昨日をそっと たたんだら", "川のほとりを 歩いていく", "風は知っている 行き先を", "ふりむかないで", "雨がやんだら 道はのびる",
        "あかりがひとつ 消えていく", "きみの名前が 壁にある", "さよならさえも 言わなくて", "ひとりで歌を おぼえたよ", "ながい夜も もうこわくない", "明日の海が 待っている",
    ];
    const KOREAN: [&str; 12] = [
        "아직 어두운 새벽 창가", "어제를 접어 넣고", "강가를 따라 걸어가", "바람은 알고 있어", "뒤돌아보지 마", "비가 그치면 길은 길어져",
        "불빛이 하나 둘 꺼지고", "네 이름은 벽에 남아", "안녕도 말하지 않았지", "혼자 노래를 배웠어", "긴 밤도 두렵지 않아", "내일의 바다가 기다려",
    ];

    fn with_line(at: usize, line: &str) -> (Vec<String>, Vec<String>) {
        let mut rows: Vec<String> = SONG.map(String::from).to_vec();
        rows.insert(at, line.into());
        (lyrics_in(&format!("某某《靠岸》\n作詞：某某\n\n▎歌詞\n{}\n\n導演：某某\n攝影：某某", rows.join("\n"))), rows)
    }

    #[test]
    fn a_line_that_looks_like_something_else_does_not_end_the_song() {
        for line in ["你說：別再回頭看我", "媽媽問我: 什麼時候回家", "心跳像 bass 一樣重", "你的 camera 裡沒有我", "二十年 2006 的夏天"] {
            for at in 3..10 {
                let (found, written) = with_line(at, line);
                assert_eq!(found, written, "{line} after {at} lines");
            }
        }
        let (found, written) = with_line(1, "你說：別再回頭看我");
        assert_eq!(found, written);
        let three = format!("{}\n攝影 某某\n燈光師 某某\n化妝 某某\n{}", SONG[..4].join("\n"), SONG[4..].join("\n"));
        assert_eq!(lyrics_in(&three), [""; 0], "no part of it is long enough");
        // Without a word about lyrics these are as well what somebody writes about a song, or a list of songs
        for line in ["他說：這是最後一次", "2026 最值得等待的聲音"] {
            assert_eq!(lyrics_in(&[&SONG[..6], &[line], &SONG[6..]].concat().join("\n")), [""; 0], "{line}");
        }
        let songs: Vec<String> = SONG.iter().map(|song| format!("{song}\n原唱：某某")).collect();
        for heading in ["", "歌詞\n"] {
            assert_eq!(lyrics_in(&format!("{heading}{}", songs.join("\n"))), [""; 0]);
        }
    }

    #[test]
    fn what_stands_at_the_edge_of_the_song_is_no_part_of_it() {
        for before in ["靠岸 某某\n詞曲：某某", "歌名 靠岸\n演唱者：某某", "Vocal 某某\nBass 某某", "靠岸 某某\n詞：某某\n曲：某某", "新的單曲終於來了。", "寫給離家的人\n希望你會喜歡。", "演唱 某甲\n原唱 某乙\n作詞 某丙\n作曲 某丁\n", "♩ 歌詞 Lyrics", "・歌詞 Lyrics・", "＿＿＿＿＿＿"] {
            assert_eq!(between(before, "").concat(), SONG.concat(), "{before}");
        }
        for after in ["演唱者：某某\n導演 某某", "口白：某某\n鋼琴 某某"] {
            assert_eq!(between("", after), SONG, "{after}");
        }
        assert_eq!(between("", "記得按讚分享\n開啟小鈴鐺"), SONG);
    }

    #[test]
    fn notations_of_lyrics_are_understood() {
        let every = |write: &dyn Fn(usize, &str) -> String| lyrics_in(&SONG.iter().enumerate().map(|(i, row)| write(i, row)).collect::<Vec<_>>().join("\n"));
        assert_eq!(every(&|i, row| format!("[{:02}:{:02}.00]{row}", i / 6, i % 6 * 10)), SONG);
        assert_eq!(every(&|i, row| format!("[{:02}:{:02}.00]{row}", i * 14 / 60, i * 14 % 60)), SONG);
        assert_eq!(every(&|i, row| format!("[{:02}:12] {row}", i * 4)), [""; 0], "songs of a long video");
        assert_eq!(every(&|i, row| format!("[{:02}:{:02}] {row}", i / 3, i % 3 * 20)), [""; 0], "a medley");
        assert_eq!(every(&|i, row| format!("{}：{row}", ["詞", "台北", "演員"][i % 3])), [""; 0]);
        assert_eq!(every(&|_, row| format!("{row}。")), [""; 0], "that is how a story is written");
        let parts = format!("[Verse 1: 王小明]\n{}\n\n【Chorus｜合唱】\n{}\n(Bridge)\n{}", SONG[..4].join("\n"), SONG[4..8].join("\n"), SONG[8..].join("\n"));
        assert_eq!(lyrics_in(&parts), SONG);
    }

    #[test]
    fn the_words_that_are_sung_are_shown_and_not_their_translation() {
        for original in [JAPANESE, KOREAN] {
            let (sung, translated) = (original.join("\n"), SONG.join("\n"));
            for (first, second) in [("【歌詞】", "【中文翻譯】"), ("", "中文翻譯"), ("歌詞", "[中文歌詞]"), ("日文歌詞", "中文歌詞"), ("Lyrics:", "翻譯：某某"), ("＜原文＞", "＜中譯＞"), ("", "Chinese Translation"), ("【歌詞】", "【中文】"), ("翻譯：某某\n", "中文翻譯"), ("中文翻譯：某某\n【歌詞】", "【中文翻譯】"), ("中文翻譯\n【歌詞】", "【中文翻譯】"), ("", "中国語"), ("", "中文翻譯 Chinese Translation")] {
                let above = if first.is_empty() { "" } else { "新歌" };
                assert_eq!(lyrics_in(&format!("{above}\n\n{first}\n{sung}\n\n{second}\n{translated}\n\n導演：某某")), original, "{first} {second}");
            }
            assert_eq!(lyrics_in(&format!("中文翻譯\n{translated}\n\n原文\n{sung}")), original, "the other way round");
            // A Chinese song for listeners in Japan or Korea
            for heading in ["日本語訳", "日文翻譯", "한국어 번역", "日本語歌詞", "【日文歌詞】", "日文翻譯：某某"] {
                assert_eq!(lyrics_in(&format!("{translated}\n\n{heading}\n{sung}")), SONG, "{heading}");
                assert_eq!(lyrics_in(&format!("【中文歌詞】\n{translated}\n\n{heading}\n{sung}")), SONG, "{heading}");
            }
            assert_eq!(lyrics_in(&format!("日本語訳\n{sung}\n\n歌詞\n{translated}")), SONG);
            let romanized = "yoake no mado ga mada kurai\n".repeat(12);
            assert_eq!(lyrics_in(&format!("【歌詞】\n{sung}\n\n【羅馬拼音】\n{romanized}\n【中文翻譯】\n{translated}")), original);
            assert_eq!(lyrics_in(&format!("中文翻譯 Chinese Translation\n{translated}\n\n原文 Original Lyrics\n{sung}")), original);
            for heading in ["日本語字幕", "日文字幕"] {
                assert_eq!(lyrics_in(&format!("{heading}\n{sung}\n\n中文歌詞\n{translated}")), SONG, "{heading}");
            }
            // People, or an introduction, with something else before the song
            for between in ["詞曲：某某", "https://example.com", "導演：某某\n\n【歌詞】"] {
                assert_eq!(lyrics_in(&format!("{sung}\n\n{between}\n{translated}")), SONG, "{between}");
            }
            assert_eq!(lyrics_in(&format!("{sung}\n\n【歌詞】\n{translated}")), SONG);
            assert_ne!(lyrics_in(&format!("{sung}\n{sung}\n\n中文翻譯\n{translated}")), SONG, "never the translation");
            // Without a heading it may as well be sung in both languages
            assert_eq!(lyrics_in(&format!("{sung}\n\n{translated}")), [original, SONG].concat());
            // Only a part of what is sung can be read: the translation alone would be the wrong lyrics
            assert_eq!(lyrics_in(&format!("{}\n\n【中文翻譯】\n{translated}", original[..6].join("\n"))), [""; 0]);
        }
        let staff = [KOREAN, KOREAN, KOREAN].concat().join("\n");
        assert_eq!(lyrics_in(&format!("{staff}\n\n中文歌詞\n{}", SONG.join("\n"))), SONG, "too many lines for the same song");
        let mut with_some_japanese = SONG.to_vec();
        with_some_japanese.splice(4..4, ["さよなら さよなら", "またあした"]);
        assert_eq!(lyrics_in(&with_some_japanese.join("\n")), with_some_japanese, "a Chinese song all the same");
        let english = "This is how it goes\n".repeat(12);
        assert_eq!(lyrics_in(&format!("{english}\n中文歌詞\n{}", SONG.join("\n"))), SONG, "the title tells whether they are sung");
        assert_eq!(lyrics_in(&JAPANESE.join("\n")), [""; 0], "without the translation nothing shows that these are lyrics");
    }

    #[test]
    fn a_heading_says_that_there_are_lyrics() {
        for heading in ["歌詞", "【歌詞】", "▎歌詞 Lyrics", "Lyrics:", "🎵 歌词 🎵", "歌詞 / Lyrics"] {
            assert!(has_heading(&format!("新歌\n{heading}\n清晨的窗")), "{heading}");
        }
        for text in ["", "新歌的歌詞寫得很好", "番茄炒蛋\n材料", "歌詞來源：https://example.com"] {
            assert!(!has_heading(text), "{text}");
        }
    }

    #[test]
    fn youtube_names_the_singer_of_a_record() {
        let names = |text: &str| names_in(text).map(|r| (r.title, r.artist));
        let written = "Provided to YouTube by Some Label Ltd.\n\n果实 · 陳粒 · 別人\n\n果实\n\n℗ Some Label Ltd.\n\nAuto-generated by YouTube.";
        assert_eq!(names(written), Some(("果实".into(), "陳粒".into())));
        assert_eq!(names("果实 · 陳粒"), None, "anybody can write that");
        assert_eq!(names("Provided to YouTube by Some Label Ltd.\n\n果实"), None);
        assert_eq!(names(""), None);
    }

    #[test]
    fn whatever_somebody_writes_is_read_in_no_time() {
        let started = std::time::Instant::now();
        for text in ["(".repeat(200_000), "男\n".repeat(100_000), "清晨 ".repeat(100_000), "清晨的窗\n感謝\n".repeat(50_000)] {
            lyrics_in(&text);
        }
        assert!(started.elapsed().as_secs() < 5);
    }
}

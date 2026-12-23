//! The lyrics that labels and singers write into the description of a music video, between the credits and the links.
//! There is no format for it, so this looks for many short Chinese lines in a row, and rather finds nothing than credits.

use crate::lyrics_service::{regex, MAX_LINES};
use crate::types::Reading;
use crate::util::js_len;

const MIN_CHINESE_LINES: usize = 10;
const MAX_LINE: usize = 60;
/// Four of five lines of a song are no longer than this; the sentences of a story are, and have commas.
const USUAL_LINE: usize = 19;

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Text,
    /// Speaks of music or thanks somebody: a credit, unless it stands between lines of the song.
    Doubtful,
    Other,
}

pub(super) fn is_chinese(row: &str) -> bool {
    regex!(r"\p{Han}").find_iter(row).take(2).count() == 2
}

/// "Verse 1", "(男)", "副歌:", "*": says who sings or which part comes, and is no line of the song.
fn is_part_name(row: &str) -> bool {
    regex!(r"(?i)^\W*(?:rap|verse|(?:pre-?|post-?)?chorus|bridge|hook|repeat|intro|outro|男|女|合|合唱|主歌|副歌|間奏|间奏|歌詞|歌词|lyrics?)?[\W\d]*$").is_match(row)
}

fn kind_of(row: &str) -> Row {
    let other = regex!(r"(?i)https?:|www\.|[@#©℗｜|【】《》▎▶❖❚_。；]|[:：]\s*\S|\d{4}(?:[^\d年]|$)|^\d{1,2}[\s.、)]|\b(?:OP|SP|ISRC|facebook|instagram|youtube|spotify|kkbox|official|video|director|produce[rd]?|production|mix(?:ing|ed)?|master(?:ing|ed)?|engineer|studio|vocals?|guitars?|bass|drums?|camera|editor|stylist|make-?up|records?|entertainment)\b");
    let credit = regex!(r"作詞|作词|作曲|填詞|填词|編曲|编曲|製作|制作|監製|监制|導演|导演|攝影|摄影|剪接|剪輯|剪辑|燈光師|灯光师|錄音|录音|混音|母帶|母带|後製|后期|美術|美术|化妝|化妆|髮型|发型|造型|吉他手|鼓手|貝斯|贝斯|鍵盤|键盘|弦樂|弦乐|和聲|和声|執行|执行|統籌|统筹|企劃|企划|助理|場地|场地|感謝|感谢|演出|主演|演員|演员|主唱|經紀|经纪|發行|发行|器材|設計|设计|公司|工作室|唱片|專輯|专辑|單曲|单曲|樂團|乐团|頻道|频道|訂閱|订阅|收聽|收听|數位平台|版權|版权|更多資訊|更多资讯|\d{4}年|製片|制片|調色|调色|場務|场务|場記|梳化|字幕|司機|司机|道具|監督|照明|撮影|録音|編集|衣装|衣裝|出演|^\p{Han}{2,4}\s+[A-Z][A-Za-z.'’]*[\s-][A-Za-z.,'’&\s-]*$");
    // "男：..." is a line of a duet
    let words = regex!(r"^[(（]?(?:男|女|合|合唱)[)）]?\s*[:：]\s*").replace(row, "");
    if js_len(row) > MAX_LINE || other.is_match(&words) {
        Row::Other
    } else if credit.is_match(row) {
        Row::Doubtful
    } else {
        Row::Text
    }
}

/// "王小明", "化妝 陳一二", "晴天": rows of names. A song has such short lines too, but not nearly only those.
fn is_name(row: &str) -> bool {
    regex!(r"^\p{Han}{2,4}(?:[\s、/]+\p{Han}{2,3})?$").is_match(row)
}

/// The lines of the song, or none.
pub(super) fn lyrics_in(description: &str) -> Vec<String> {
    let rows: Vec<(&str, Row)> = description.lines().map(str::trim).filter(|row| !is_part_name(row)).map(|row| (row, kind_of(row))).collect();
    let is_text = |i: usize| rows.get(i).is_some_and(|(_, kind)| *kind == Row::Text);
    let belongs = |i: usize| is_text(i) || (rows[i].1 == Row::Doubtful && i > 0 && is_text(i - 1) && is_text(i + 1));
    let kept: Vec<Option<&str>> = (0..rows.len()).map(|i| belongs(i).then_some(rows[i].0)).collect();
    let chinese = |run: &&[Option<&str>]| run.iter().flatten().filter(|row| is_chinese(row)).count();
    let song: Vec<&str> = kept.split(Option::is_none).max_by_key(chinese).unwrap_or_default().iter().flatten().copied().collect();

    let mut lengths: Vec<usize> = song.iter().map(|row| js_len(row)).collect();
    lengths.sort_unstable();
    let is_story = lengths.get(lengths.len() * 4 / 5).is_some_and(|l| *l > USUAL_LINE) && song.iter().filter(|row| row.contains('，')).count() * 10 > song.len() * 3;
    let is_list = song.iter().filter(|row| is_name(row)).count() * 10 > song.len() * 8;
    if is_story || is_list || song.iter().filter(|row| is_chinese(row)).count() < MIN_CHINESE_LINES {
        return Vec::new();
    }
    song.into_iter().take(MAX_LINES).map(String::from).collect()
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

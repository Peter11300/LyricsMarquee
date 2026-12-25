//! Simplified <-> Traditional Chinese with the same results as `chineseConversion.js`, which is OpenCC.
//!
//! The dictionaries (from opencc-js 1.4.2, see assets/opencc/README.md) stay the sorted text they are stored as; a longest match is a
//! binary search in it. Each is unpacked the first time it is needed.

use std::io::Read;
use std::sync::LazyLock;

/// "from to\n" lines sorted by `from`.
struct Dictionary {
    text: String,
    starts: Vec<u32>,
}

impl Dictionary {
    fn unpack(packed: &[u8]) -> Self {
        let mut text = String::new();
        flate2::read::GzDecoder::new(packed).read_to_string(&mut text).expect("the built-in dictionary");
        let mut at = 0;
        let starts = text
            .split_inclusive('\n')
            .map(|line| {
                let start = at;
                at += line.len() as u32;
                start
            })
            .collect();
        Dictionary { text, starts }
    }

    fn entry(&self, start: u32) -> (&str, &str) {
        let rest = &self.text[start as usize..];
        let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
        line.split_once(' ').unwrap_or((line, ""))
    }

    /// The longest `from` that `text` starts with: (its length, what it becomes).
    fn longest(&self, text: &str) -> Option<(usize, &str)> {
        let mut found = None;
        let mut candidates = &self.starts[..];
        for (at, c) in text.char_indices() {
            let end = at + c.len_utf8();
            let prefix = &text.as_bytes()[..end];
            // Keep the entries that begin with `prefix`: they are next to each other
            let first = candidates.partition_point(|&s| self.entry(s).0.as_bytes() < prefix);
            candidates = &candidates[first..];
            let count = candidates.partition_point(|&s| self.entry(s).0.as_bytes().starts_with(prefix));
            candidates = &candidates[..count];
            let Some(&shortest) = candidates.first() else { break };
            let (from, to) = self.entry(shortest);
            if from.len() == end {
                found = Some((end, to));
            }
        }
        found
    }

    /// Longest matches from the left; what matches nothing is passed on in one piece.
    fn pieces<'a>(&'a self, text: &'a str) -> Vec<(&'a str, Option<&'a str>)> {
        let mut pieces = Vec::new();
        let mut unmatched = 0;
        let mut at = 0;
        while at < text.len() {
            if let Some((length, to)) = self.longest(&text[at..]) {
                if unmatched < at {
                    pieces.push((&text[unmatched..at], None));
                }
                pieces.push((&text[at..at + length], Some(to)));
                at += length;
                unmatched = at;
            } else {
                at += unmatched_length(&text[at..]);
            }
        }
        if unmatched < text.len() {
            pieces.push((&text[unmatched..], None));
        }
        pieces
    }

    fn convert(&self, text: &str) -> String {
        self.pieces(text).into_iter().map(|(piece, to)| to.unwrap_or(piece)).collect()
    }
}

/// How many parts follow an ideographic description character.
fn description_parts(c: char) -> usize {
    match c {
        '\u{2ff2}'..='\u{2ff3}' => 3,
        '\u{2ff0}'..='\u{2fff}' => 2,
        _ => 0,
    }
}

/// OpenCC never converts inside a description like "⿰钅监": the length of what starts here and matches nothing.
/// A description that is cut off counts as its first character only.
fn unmatched_length(text: &str) -> usize {
    let first = text.chars().next().map_or(0, char::len_utf8);
    if text.chars().next().map_or(0, description_parts) == 0 {
        return first;
    }
    // Worked out from the back, so that a row of descriptions cannot overflow the stack
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut ends: Vec<Option<usize>> = vec![None; chars.len()];
    for i in (0..chars.len()).rev() {
        let parts = description_parts(chars[i].1);
        let mut next = i + 1;
        let complete = (0..parts).all(|_| {
            let exists = next < chars.len();
            if exists {
                next = ends[next].unwrap_or(next + 1);
            }
            exists
        });
        ends[i] = (parts > 0 && complete).then_some(next);
    }
    ends[0].map_or(first, |end| chars.get(end).map_or(text.len(), |&(at, _)| at))
}

macro_rules! dictionaries {
    ($($name:ident => $file:literal),*) => {
        $(static $name: LazyLock<Dictionary> =
            LazyLock::new(|| Dictionary::unpack(include_bytes!(concat!("../assets/opencc/", $file, ".gz"))));)*
    };
}

dictionaries!(
    NORMALIZE => "normalize",
    ST_PHRASES => "st_phrases",
    ST_CHARACTERS => "st_characters",
    TW_WORDING => "tw_wording",
    TW_VARIANTS => "tw_variants",
    TW_VARIANTS_BACK => "tw_variants_back",
    TS_PHRASES => "ts_phrases",
    TS_ALL => "ts_all"
);

/// Phrases first, and the characters for the rest; then `regional`, piece by piece as OpenCC does it: a regional
/// word must not match across two words.
fn from_simplified(text: &str, regional: &Dictionary) -> String {
    ST_PHRASES
        .pieces(&NORMALIZE.convert(text))
        .into_iter()
        .map(|(piece, phrase)| match phrase {
            Some(phrase) => regional.convert(phrase),
            None => regional.convert(&ST_CHARACTERS.convert(piece)),
        })
        .collect()
}

/// Simplified -> Traditional with Taiwan wording (OpenCC `s2twp`): 信息 → 資訊, 视频 → 影片.
pub fn to_traditional(text: &str) -> String {
    from_simplified(text, &TW_WORDING)
}

/// Simplified -> Traditional, characters only (`s2tw`): how a title is written on LRCLIB.
pub fn to_traditional_chars(text: &str) -> String {
    from_simplified(text, &TW_VARIANTS)
}

/// Kana, and characters that may be Chinese or Japanese.
fn count_scripts(row: &str) -> (usize, usize) {
    let is_kana = |c: char| ('\u{3041}'..='\u{3096}').contains(&c) || ('\u{30a1}'..='\u{30fa}').contains(&c);
    let is_han = |c: char| c == '々' || ('\u{3400}'..='\u{9fff}').contains(&c);
    row.chars().fold((0, 0), |(kana, han), c| (kana + is_kana(c) as usize, han + is_han(c) as usize))
}

/// What is changed in Chinese, but is also how Japanese is written (every character of JIS X 0208 that the dictionary changes).
const JAPANESE_TOO: &str = "万与丑个乱争于云亘仆从价会体余侠侭俣偬儿党内册写冲决况凄准凉凛几凭凶刹剥励区医占却厂厘厦厨厩厮参双叙台叶号吁吃后听咏咤咨咸唇嘘嘱国坏堕壮声夸奥学宝寝寿将尸尽届属屡岩岳峡峰干并广庄床弃弑弥弯当彦征径怜恋恒悦惧惨愿戯抛担挂挟据掴携数斗断无旧昵昼晋晒朴机杠条来杰枢栖档桧梦梼椁椢楼横欧残殴气没泪洒浅涌涛淀渊温游湾湿滞潜潴灯炉点烟熏状犹独狭猪猫献瑶瓮画畴疱痒痴盖盗眦砺碍礼祢祷禀禄禅秘称税窃笋筑筝箪粤粮粽网群耻肴胆脉脚脱芦苧苹范茎荐莅莱葱蒋薮蘖虚虫虱蚕蛎蛮蝉蝎装触誉跖践踪躯辞辟迩迹遥郁采里陦随隶雇静韵麦麸麹麺黄";

/// Has a character that only simplified Chinese has.
pub fn is_simplified(text: &str) -> bool {
    text.char_indices().filter(|(_, c)| *c >= '\u{3400}').any(|(at, c)| ST_CHARACTERS.longest(&text[at..at + c.len_utf8()]).is_some() && !JAPANESE_TOO.contains(c))
}

/// More than a の in place of 的, which is written in Chinese as well.
fn is_mostly_kana(text: &str) -> bool {
    let (kana, han) = count_scripts(text);
    kana * 4 > kana + han
}

/// Whether nearly all lines are Japanese. Some have no kana, and there may be credits or a verse in Chinese.
pub fn is_japanese(lyrics: &str) -> bool {
    let (chinese, others): (Vec<&str>, Vec<&str>) = lyrics.lines().filter(|row| count_scripts(row) != (0, 0)).partition(|row| is_simplified(row));
    let japanese = others.iter().filter(|row| is_mostly_kana(row)).count();
    japanese > 0 && japanese * 10 >= others.len() * 7 && japanese >= chinese.len() * 2
}

/// Like `to_traditional`, but Japanese keeps its own characters: 声 is no simplified 聲 there. A line may have both, as in
/// "声（声音）", and the lyrics of a Japanese song may begin with credits in Chinese.
pub fn lyrics_to_traditional(lyrics: &str) -> String {
    to_traditional_in(lyrics, is_japanese(lyrics))
}

/// A part of lyrics that are Japanese or not, which it may not show by itself.
pub fn to_traditional_in(text: &str, is_japanese: bool) -> String {
    let is_kept = |piece: &str| !is_simplified(piece) && (is_japanese || is_mostly_kana(piece));
    let is_between = |c: char| c.is_whitespace() || "()（）[]【】「」/／".contains(c);
    text.split_inclusive('\n').map(|row| {
        if count_scripts(row).0 == 0 && is_simplified(row) {
            return to_traditional(row);
        }
        row.split_inclusive(is_between).map(|piece| if is_kept(piece) { piece.into() } else { to_traditional(piece) }).collect()
    }).collect()
}

/// Traditional (Taiwan) -> Simplified (`tw2s`).
pub fn to_simplified(text: &str) -> String {
    TS_PHRASES
        .pieces(&NORMALIZE.convert(text))
        .into_iter()
        .map(|(piece, _)| TS_ALL.convert(&TW_VARIANTS_BACK.convert(piece)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAPANESE: &str = "[00:01.00]声が聞こえる\n[00:05.00]桜の国で\n[00:09.00]会いに来た\n[00:12.00]\n[00:15.00]Hello\n[00:18.00]永遠 国境\n[00:21.00]学んだことは";

    #[test]
    fn japanese_keeps_its_own_characters() {
        assert_eq!(lyrics_to_traditional(JAPANESE), JAPANESE);
        assert!(is_japanese(JAPANESE) && is_japanese("ありがとう") && !is_japanese("Hello") && !is_japanese(""));
        assert_eq!(lyrics_to_traditional("声音里的国家\n学会了"), "聲音裡的國家\n學會了");
        // Sung in both languages
        assert_eq!(lyrics_to_traditional("声音里的国家\r\n声が聞こえる\n我们的时间\n"), "聲音裡的國家\r\n声が聞こえる\n我們的時間\n");
        assert_eq!(lyrics_to_traditional("这是我の爱情"), "這是我の愛情", "written so in Chinese");
        assert_eq!(lyrics_to_traditional("沉默・告白・这样ー"), "沉默・告白・這樣ー", "signs that Chinese uses as well");
        assert_eq!(lyrics_to_traditional("我の爱"), "我の愛");
        // Half of it: neither all Japanese nor all Chinese
        let half = "声が聞こえる\n会いたい\n桜の下で\n声音\n学会了";
        assert!(!is_japanese(half));
        assert_eq!(lyrics_to_traditional(half), "声が聞こえる\n会いたい\n桜の下で\n聲音\n學會了");
    }

    #[test]
    fn chinese_in_a_japanese_song_is_converted() {
        let song = format!("[00:00.00]作词 : 某某\n[00:00.50]编曲 : 某某\n{JAPANESE}\n{JAPANESE}\n{JAPANESE}\n声が（我们的声音）\n国 / 时间");
        assert_eq!(to_traditional_in("我们来了 声声不息", true), "我們來了 聲聲不息", "the whole line, when nothing in it is Japanese");
        assert_eq!(to_traditional_in("声が 国境（时间）", true), "声が 国境（時間）");
        assert_eq!(lyrics_to_traditional(&song), format!("[00:00.00]作詞 : 某某\n[00:00.50]編曲 : 某某\n{JAPANESE}\n{JAPANESE}\n{JAPANESE}\n声が（我們的聲音）\n國 / 時間"));
        for japanese in ["国会 学来 声体 写号 点当 区医 旧辞 乱争 静麦 党断 随画 着独 装状 台宝 条里 后", "永遠の愛を歌う", "Hello 123", ""] {
            assert!(!is_simplified(japanese), "{japanese}");
        }
        for chinese in ["陈", "词", "们", "这", "时", "爱", "国语", "🎵 说"] {
            assert!(is_simplified(chinese), "{chinese}");
        }
        // Nearly all lines, or it is sung in both languages
        let song = |japanese: usize, other: usize| ["会いたい"].repeat(japanese).into_iter().chain(["学会了"].repeat(other)).collect::<Vec<_>>().join("\n");
        assert_eq!([(7, 3), (6, 4), (5, 5)].map(|(a, b)| is_japanese(&song(a, b))), [true, false, false]);
        let with_chinese = |rows: usize| format!("{}\n{}", song(7, 0), ["我们的时间"].repeat(rows).join("\n"));
        assert!(is_japanese(&with_chinese(3)) && !is_japanese(&with_chinese(4)));
    }
}

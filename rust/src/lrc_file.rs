//! A lyrics file of the user. It may come from anywhere, so it is made into a record like those of LRCLIB or refused.

use crate::chinese::is_japanese;
use crate::lyrics_service::{parse_lrc, regex, MAX_LINES};
use crate::util::{first_chars, js_trim};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

/// Word-by-word files of long songs have about a tenth of it.
const MAX_BYTES: usize = 512 * 1024;
const MAX_NAME: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It cannot be opened, or is no text.
    Unreadable,
    TooLarge,
    NoLyrics,
}

pub fn read(file: &Path) -> Result<Value, Problem> {
    let mut bytes = Vec::new();
    std::fs::File::open(file).and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)).map_err(|_| Problem::Unreadable)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    parse(&bytes, first_chars(&name, MAX_NAME))
}

fn parse(bytes: &[u8], name: &str) -> Result<Value, Problem> {
    if bytes.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    let text = decode(bytes).ok_or(Problem::Unreadable)?.replace("\r\n", "\n").replace('\r', "\n");
    let rows: Vec<Row> = text.split('\n').map(js_trim).filter(|row| !row.is_empty()).map(Row::read).collect();
    let is_note = |row: &Row| row.times.is_empty() && regex!(r"^\[[A-Za-z#_]+:.*\]$").is_match(&row.text);
    let tag = |name: &str| rows.iter().filter(|row| is_note(row)).flat_map(|row| row.text[1..row.text.len() - 1].split("][")).find_map(|note| {
        let (key, value) = note.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| js_trim(value))
    });
    let length = tag("length").and_then(|value| {
        let m = regex!(r"^([0-9]{1,3}):([0-9]{2})(?:[.:][0-9]+)?$").captures(value)?;
        Some(m[1].parse::<f64>().ok()? * 60.0 + m[2].parse::<f64>().ok()?).filter(|sec| *sec > 0.0)
    });
    // In milliseconds; above zero the lyrics come sooner
    let sooner = tag("offset").and_then(|value| value.parse::<i32>().ok()).filter(|ms| ms.abs() < 600_000).unwrap_or(0) as f64 / 1000.0;

    let sung: Vec<&Row> = rows.iter().filter(|row| !is_note(row)).collect();
    let timed = parse_lrc(&sung.iter().filter(|row| !row.times.is_empty()).map(|row| format!("{}{}\n", row.times, row.text)).collect::<String>());
    if rows.len() > MAX_LINES || timed.len() >= MAX_LINES {
        return Err(Problem::TooLarge);
    }
    // Some programs write [00:00.00] in front of every line, others only in front of the names of the makers. A
    // translation without a time below every line is common, and left out.
    let after_the_last = sung.iter().rev().take_while(|row| row.times.is_empty()).count();
    let is_spread = timed.last().zip(timed.first()).is_some_and(|(last, first)| last.time - first.time > 1.0);
    let has_times = is_spread && after_the_last * 2 < sung.len() && timed.iter().any(|line| !line.text.is_empty());
    let (kind, lyrics, is_japanese): (&str, Vec<String>, bool) = if has_times {
        // A translation with the same time as the line would hide it: they become one line
        let (mut lines, mut originals): (Vec<(f64, String)>, Vec<String>) = Default::default();
        for line in timed {
            match lines.last_mut() {
                Some((time, text)) if line.time - *time < 0.01 && !text.is_empty() => {
                    if !line.text.is_empty() && *text != line.text {
                        *text += &format!(" / {}", line.text);
                    }
                }
                _ => {
                    originals.push(line.text.clone());
                    lines.push((line.time, line.text));
                }
            }
        }
        let write = |(time, text): (f64, String)| {
            let ms = ((time - sooner).max(0.0) * 1000.0).round() as u64;
            format!("[{:02}:{:02}.{:03}]{text}", ms / 60_000, ms / 1000 % 60, ms % 1000)
        };
        ("syncedLyrics", lines.into_iter().map(write).collect(), is_japanese(&originals.join("\n")))
    } else {
        ("plainLyrics", sung.iter().map(|row| row.text.clone()).filter(|text| !text.is_empty()).collect(), false)
    };
    if lyrics.is_empty() {
        return Err(Problem::NoLyrics);
    }
    let name_in = |key| first_chars(tag(key).unwrap_or(""), MAX_NAME);
    Ok(json!({ "fileName": name, "trackName": name_in("ti"), "artistName": name_in("ar"), "duration": length, "isJapanese": is_japanese, kind: lyrics.join("\n") }))
}

struct Row {
    /// The tags in front, "" = none
    times: String,
    text: String,
}

impl Row {
    /// Times further back belong to single words, or tell where the line ends.
    fn read(row: &str) -> Self {
        let in_front = regex!(r"^(?:\[[0-9]{1,3}:[0-9]{2}(?:[.:][0-9]{1,3})?\]\s*)*").find(row).map_or(0, |m| m.end());
        let text = regex!(r"\[[0-9]{1,3}:[0-9]{2}(?:[.:][0-9]{1,3})?\]").replace_all(&row[in_front..], "");
        Self { times: row[..in_front].into(), text: js_trim(&text).into() }
    }
}

// ---- What the bytes mean ----

/// From before Unicode: one byte for a Latin letter, two for all others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldEncoding {
    /// Only single bytes: é and the like
    Western,
    Big5,
    Gbk,
    ShiftJis,
}

impl OldEncoding {
    /// The number Windows has for it.
    pub fn code_page(self) -> u32 {
        match self {
            OldEncoding::Western => 1252,
            OldEncoding::Big5 => 950,
            OldEncoding::Gbk => 936,
            OldEncoding::ShiftJis => 932,
        }
    }

    fn is_first_of_two(self, byte: u8) -> bool {
        match self {
            OldEncoding::Western => false,
            OldEncoding::Big5 | OldEncoding::Gbk => (0x81..=0xfe).contains(&byte),
            OldEncoding::ShiftJis => matches!(byte, 0x81..=0x9f | 0xe0..=0xfc),
        }
    }

    /// Characters are sorted by how often they are used, and the punctuation comes first.
    fn is_common(self, piece: &[u8]) -> bool {
        match (self, piece) {
            (OldEncoding::Big5, [0xa1..=0xc6, 0x40..=0x7e | 0xa1..=0xfe]) => true,
            (OldEncoding::Gbk, [0xa1..=0xa3 | 0xb0..=0xd7, 0xa1..=0xfe]) => true,
            (OldEncoding::ShiftJis, [0x81..=0x97, 0x40..=0xfc]) => true,
            _ => false,
        }
    }

    fn pieces(self, mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
        std::iter::from_fn(move || {
            let length = match bytes {
                [] => return None,
                [first, second, ..] if self.is_first_of_two(*first) && *second >= 0x40 => 2,
                _ => 1,
            };
            let (piece, rest) = bytes.split_at(length);
            bytes = rest;
            Some(piece)
        })
    }

    /// How much of the text would be what people write, 0 to 1.
    fn plausibility(self, bytes: &[u8]) -> f64 {
        let (common, all) = self.pieces(bytes).filter(|piece| !piece[0].is_ascii()).fold((0, 0), |(common, all), piece| (common + self.is_common(piece) as u32, all + 1));
        common as f64 / f64::from(all.max(1))
    }
}

#[cfg(windows)]
use crate::win::charset::character;
#[cfg(target_os = "macos")]
use crate::mac::charset::character;

// ponytail: Korean (EUC-KR) cannot be told from GBK this way and comes out as Chinese; counting letters would tell
fn from_old_encoding(bytes: &[u8]) -> Option<String> {
    let all = [OldEncoding::Big5, OldEncoding::Gbk, OldEncoding::ShiftJis];
    // "don’t" and "é" stand alone between plain letters, Chinese words do not
    let count = |is_it: fn(&u8) -> bool| bytes.iter().filter(|b| is_it(b)).count();
    let is_western = bytes.split(u8::is_ascii).all(|run| run.len() < 3) && count(|b| !b.is_ascii()) * 4 <= count(u8::is_ascii_alphabetic);
    let (encoding, plausibility) = if is_western {
        (OldEncoding::Western, 1.0)
    } else {
        all.map(|e| (e, e.plausibility(bytes))).into_iter().reduce(|best, next| if next.1 > best.1 { next } else { best })?
    };
    (plausibility >= 0.5).then(|| encoding.pieces(bytes).map(|piece| match piece {
        [letter] if letter.is_ascii() => char::from(*letter),
        _ => character(piece, encoding).unwrap_or(char::REPLACEMENT_CHARACTER),
    }).collect())
}

/// `None` when it is no text.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |bytes: &[u8], join: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|pair| join([pair[0], pair[1]])).collect::<Vec<_>>());
    let zeros = |odd: usize| bytes.iter().skip(odd).step_by(2).filter(|b| **b == 0).count();
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        // Without the mark in front, the times still have a zero next to every letter
        _ if zeros(1) * 8 > bytes.len() => wide(bytes, u16::from_le_bytes),
        _ if zeros(0) * 8 > bytes.len() => wide(bytes, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            let text = String::from_utf8_lossy(bytes);
            let (good, bad) = text.chars().filter(|c| !c.is_ascii()).fold((0, 0), |(good, bad), c| if c == char::REPLACEMENT_CHARACTER { (good, bad + 1) } else { (good + 1, bad) });
            // One damaged letter does not make it another encoding
            if bad * 10 <= good { text.into_owned() } else { from_old_encoding(bytes)? }
        }
    };
    let is_letter = |c: char| !c.is_control() || matches!(c, '\n' | '\r' | '\t');
    let odd = text.chars().filter(|c| !is_letter(*c) || *c == char::REPLACEMENT_CHARACTER).count();
    (odd * 20 <= text.chars().count()).then(|| text.chars().filter(|c| is_letter(*c)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics_service::format_lyrics;

    const SONG: &str = "[ti:晴天]\r\n[ar:周杰倫]\r\n[00:12.30]故事的小黃花\r\n[00:15.60]從出生那年就飄著\r\n";

    fn lines(bytes: &[u8]) -> Vec<(f64, String)> {
        let record = parse(bytes, "a.lrc").unwrap();
        format_lyrics(&record, &|s| s.into()).synced_lines.into_iter().map(|l| (l.time, l.text)).collect()
    }
    fn plain(text: &str) -> Vec<String> {
        let shown = format_lyrics(&parse(text.as_bytes(), "a.lrc").unwrap(), &|s| s.into());
        assert!(shown.synced_lines.is_empty(), "{shown:?}");
        shown.plain_lines
    }
    /// As old programs write it. The system knows the characters, so its own way back is asked for.
    fn encoded(text: &str, encoding: OldEncoding) -> Vec<u8> {
        text.chars().flat_map(|c| {
            if c.is_ascii() {
                return vec![c as u8];
            }
            let all = (0x81..=0xfeu8).flat_map(|a| (0x40..=0xfeu8).map(move |b| [a, b]));
            all.into_iter().find(|pair| encoding.is_first_of_two(pair[0]) && character(pair, encoding) == Some(c)).unwrap_or_else(|| panic!("{c} is not in {encoding:?}")).to_vec()
        }).collect()
    }

    #[test]
    fn every_usual_encoding_is_understood() {
        let expected = vec![(12.3, "故事的小黃花".to_string()), (15.6, "從出生那年就飄著".to_string())];
        let wide = |join: fn(u16) -> [u8; 2]| SONG.encode_utf16().flat_map(join).collect::<Vec<u8>>();
        let marked = |mark: &[u8], bytes: Vec<u8>| [mark, &bytes[..]].concat();
        let mut damaged = SONG.as_bytes().to_vec();
        damaged.extend([b'\n', 0xe6, 0x99]); // cut off in the middle of a letter
        for (name, bytes) in [
            ("UTF-8", SONG.as_bytes().to_vec()),
            ("UTF-8 with a mark", marked(&[0xef, 0xbb, 0xbf], SONG.as_bytes().to_vec())),
            ("UTF-8, damaged", damaged),
            ("UTF-16", marked(&[0xff, 0xfe], wide(u16::to_le_bytes))),
            ("UTF-16, the other way round", marked(&[0xfe, 0xff], wide(u16::to_be_bytes))),
            ("UTF-16 without a mark", wide(u16::to_le_bytes)),
            ("UTF-16 without a mark, the other way round", wide(u16::to_be_bytes)),
            ("Big5", encoded(SONG, OldEncoding::Big5)),
            ("GBK, traditional", encoded(SONG, OldEncoding::Gbk)),
        ] {
            assert_eq!(lines(&bytes), expected, "{name}");
        }
        let texts = [
            (OldEncoding::Gbk, "[00:01.00]从前从前有个人爱你很久\n[00:05.00]但偏偏风渐渐把距离吹得好远：好不容易，又能再多爱一天"),
            (OldEncoding::Big5, "[00:01.00]從前從前有個人愛你很久\n[00:05.00]但偏偏風漸漸把距離吹得好遠：好不容易，又能再多愛一天"),
            (OldEncoding::Big5, "[00:01.00]功蓋許\n[00:05.00]Hello"), // letters whose second half is a sign of its own
            (OldEncoding::ShiftJis, "[00:01.00]沈むように溶けてゆくように\n[00:05.00]二人だけの空が広がる夜に"),
            (OldEncoding::ShiftJis, "[00:01.00]カタカナ ソ 表 です\n[00:05.00]Hello"),
        ];
        assert_eq!(decode(b"[00:01.00]I don\x92t know why I love you\n[00:05.00]d\xe9j\xe0 vu \x85").as_deref(), Some("[00:01.00]I don’t know why I love you\n[00:05.00]déjà vu …"));
        for (encoding, text) in texts {
            assert_eq!(decode(&encoded(text, encoding)).as_deref(), Some(text), "{encoding:?}");
        }
    }

    #[test]
    fn known_bytes_are_known_letters() {
        assert_eq!(character(&[0xa4, 0xa4], OldEncoding::Big5), Some('中'));
        assert_eq!(character(&[0xd6, 0xd0], OldEncoding::Gbk), Some('中'));
        assert_eq!(character(&[0x82, 0xa0], OldEncoding::ShiftJis), Some('あ'));
        assert_eq!(character(&[0xb1], OldEncoding::ShiftJis), Some('ｱ'));
        for piece in [&[0xff][..], &[0x81], &[]] {
            assert_eq!(character(piece, OldEncoding::Big5), None, "{piece:?}");
        }
    }

    #[test]
    fn times_in_any_order_and_shifted_ones_come_out_right() {
        let text = "[length: 04:29]\n[offset:+500]\n[00:20.00]c\n[00:01.00][00:30.00]a\n[00:00.20]x\n[00:10.55]<00:10.55>b <00:11.00>b";
        let record = parse(text.as_bytes(), "歌.lrc").unwrap();
        let shown = format_lyrics(&record, &|s| s.into());
        let read: Vec<(f64, &str)> = shown.synced_lines.iter().map(|l| (l.time, l.text.as_str())).collect();
        assert_eq!(read, [(0.0, "x"), (0.5, "a"), (10.05, "b b"), (19.5, "c"), (29.5, "a")]);
        assert_eq!((shown.duration, record["fileName"].as_str()), (Some(269.0), Some("歌.lrc")));
        assert_eq!(lines(b"[offset:-1000]\n[100:01.5]a\n[00:01.00]b"), [(2.0, "b".into()), (6002.5, "a".into())]);
        assert_eq!(lines(b"[offset:-70000000]\n[00:01.00]b\n[00:05.00]c")[0].0, 1.0, "nobody means that");
        assert_eq!(lines(b"[offset:x]\n[length:y]\r[00:01.00]b\r[00:05.00]c").len(), 2, "tags that make no sense, and lines ended as on old Macs");
    }

    #[test]
    fn a_text_without_times_that_mean_anything_is_shown_as_text() {
        assert_eq!(plain("[ti:x]\n第一行\n\n 第二行 \n[Chorus]\n[x: y] z"), ["第一行", "第二行", "[Chorus]", "[x: y] z"]);
        assert_eq!(plain("[00:01.00]作詞：x\n[00:30.00]作曲：y\na\nb"), ["作詞：x", "作曲：y", "a", "b"]);
        assert_eq!(plain("[00:00.00]a\n[00:00.00]b"), ["a", "b"], "a time in front of every line, but always the same");
        assert_eq!(plain("[00:00.00]作詞：x\n[00:02.00]作曲：y\na\nb\nc"), ["作詞：x", "作曲：y", "a", "b", "c"], "only the makers have times");
    }

    #[test]
    fn a_translation_does_not_hide_the_song() {
        let read = |text: &str| lines(text.as_bytes()).into_iter().map(|(_, text)| text).collect::<Vec<_>>();
        assert_eq!(read("[00:01.00]a\n譯一\n[00:05.00]b\n譯二\n[00:09.00]c\n譯三"), ["a", "b", "c"], "without times: below every line");
        assert_eq!(read("[00:01.00]a\n[00:05.00]b\n[00:01.00]譯一\n[00:05.00]譯二\n[00:09.00]b\n[00:09.00]b"), ["a / 譯一", "b / 譯二", "b"], "with the same times");
        // Characters that both languages have are Japanese here
        let song = "[00:01.00]声が聞こえる\n[00:01.00]聽見聲音\n[00:05.00]国境 永遠\n[00:05.00]国境永远\n[00:09.00]会いたい\n[00:09.00]好想見你\n[00:12.00]声\n[00:12.00]聲音\n[00:15.00]君の名は\n[00:15.00]你的名字\n[00:18.00]さよなら\n[00:18.00]再見\n[00:21.00]ありがとう\n[00:21.00]謝謝";
        let shown = crate::lyrics_service::present_picked(&parse(song.as_bytes(), "a.lrc").unwrap(), &Default::default(), true);
        let shown: Vec<&str> = shown.synced_lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(shown[..5], ["声が聞こえる / 聽見聲音", "国境 永遠 / 國境永遠", "会いたい / 好想見你", "声 / 聲音", "君の名は / 你的名字"]);
    }

    #[test]
    fn times_of_single_words_make_no_other_lines() {
        assert_eq!(lines("[00:01.00]從[00:01.30]前[00:01.60]從[00:02.00]\n[00:03.00] [00:20.00] 前".as_bytes()), [(1.0, "從前從".to_string()), (3.0, "前".into()), (20.0, "前".into())]);
    }

    #[test]
    fn what_is_no_lyrics_is_refused() {
        for empty in ["", "\u{feff}", " \n\t\n", "[ti:x]\n[ar:y]", "[00:01.00]\n[00:05.00]"] {
            assert_eq!(parse(empty.as_bytes(), "a.lrc"), Err(Problem::NoLyrics), "{empty:?}");
        }
        let mut next = crate::testing::random(5);
        let noise: Vec<u8> = (0..5000).map(|_| next(255.0) as u8).collect();
        for binary in [&noise[..], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\0\0\0\x01\0\x08\x06\0\0\0", &[0; 100], &[0xff; 100], b"PK\x03\x04\x14\0\x06\0\x08\0\0\0!\0"] {
            assert_eq!(parse(binary, "a.lrc"), Err(Problem::Unreadable), "{:?}", &binary[..8]);
        }
        let rows = |count: usize| (0..count).map(|i| format!("[{:02}:{:02}.00]{i}\n", i / 60, i % 60)).collect::<String>();
        assert_eq!(lines(rows(MAX_LINES - 1).as_bytes()).len(), MAX_LINES - 1);
        assert_eq!(parse(rows(MAX_LINES + 1).as_bytes(), "a.lrc"), Err(Problem::TooLarge));
        assert_eq!(parse("a\n".repeat(MAX_LINES + 1).as_bytes(), "a.lrc"), Err(Problem::TooLarge));
        assert_eq!(parse(&vec![b'a'; MAX_BYTES + 1], "a.lrc"), Err(Problem::TooLarge));
        assert_eq!(parse(("[00:01.00]".repeat(MAX_LINES + 1) + "a").as_bytes(), "a.lrc"), Err(Problem::TooLarge));
    }

    #[test]
    fn a_file_is_read_and_nothing_else() {
        let dir = crate::user_file::tests::TempDir::new();
        let file = dir.0.join("晴天.lrc");
        std::fs::write(&file, SONG).unwrap();
        let record = read(&file).unwrap();
        let names = |record: &Value| ["fileName", "trackName", "artistName"].map(|key| record[key].as_str().unwrap().to_string());
        assert_eq!(names(&record), ["晴天.lrc", "晴天", "周杰倫"]);
        assert_eq!(names(&parse("[ti:晴天 [Live]][ar:周杰倫]\nx".as_bytes(), "a").unwrap()), ["a", "晴天 [Live]", "周杰倫"]);
        std::fs::write(&file, vec![b' '; MAX_BYTES * 2]).unwrap();
        assert_eq!(read(&file), Err(Problem::TooLarge));
        assert_eq!(read(&dir.0), Err(Problem::Unreadable), "a folder");
        assert_eq!(read(&dir.0.join("nothing.lrc")), Err(Problem::Unreadable));
    }
}

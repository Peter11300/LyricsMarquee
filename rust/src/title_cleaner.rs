//! Turns a messy video title into plain text that only contains the artist / song part:
//! look-alike symbols are unified, then film / drama names, production noise and hashtags are removed.
//!
//! A port of `titleCleaner.js` that has to give the same result for every input. The patterns are kept as they are
//! written there and rewritten by [`js::translate`]. JavaScript patterns without the `u` flag see UTF-16 units, so
//! the text is handled as [`js::units`] (one `char` per unit) and only turned back where the original looks at
//! whole characters.

use std::sync::LazyLock;

use regex::{Captures, Regex};

pub(crate) mod js {
    //! JavaScript string and pattern behaviour.
    use std::borrow::Cow;

    /// What `\s` and `trim()` take for white space, as the inside of a character class.
    const SPACES: &str = r"\x{9}-\x{D}\x{20}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";
    /// Stands in for one half of a surrogate pair: plane 16, which no pattern here treats specially.
    const HALF: u32 = 0x10_0000;

    pub fn is_space(c: char) -> bool {
        matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
    }

    pub fn trim(text: &str) -> &str {
        text.trim_matches(is_space)
    }

    /// One `char` per UTF-16 unit, so that `chars().count()` is the JavaScript `length`.
    pub fn units(text: &str) -> Cow<'_, str> {
        if text.chars().all(|c| c < '\u{10000}') {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len() * 2);
        for c in text.chars() {
            if c < '\u{10000}' {
                out.push(c);
            } else {
                let mut pair = [0u16; 2];
                out.extend(c.encode_utf16(&mut pair).iter().filter_map(|&half| char::from_u32(HALF + u32::from(half))));
            }
        }
        Cow::Owned(out)
    }

    /// The reverse of [`units`]. A pair that a pattern cut in two becomes U+FFFD.
    pub fn text(units: &str) -> String {
        let half = |c: char| (HALF + 0xd800..HALF + 0xe000).contains(&u32::from(c));
        if !units.chars().any(half) {
            return units.to_string();
        }
        let restored = units.chars().map(|c| if half(c) { (u32::from(c) - HALF) as u16 } else { c as u16 });
        char::decode_utf16(restored).map(|c| c.unwrap_or('\u{fffd}')).collect()
    }

    pub fn len(units: &str) -> usize {
        units.chars().count()
    }

    pub fn lower(units_text: &str) -> String {
        units(&text(units_text).to_lowercase()).into_owned()
    }

    /// Rewrites the source of a JavaScript pattern for the `regex` / `fancy-regex` crates. `ignore_case` is the `i`
    /// flag: without `u` it never matches a non-ASCII letter to an ASCII one (no long s, no Kelvin sign).
    pub fn translate(source: &str, ignore_case: bool) -> String {
        let mut out = String::with_capacity(source.len() * 3);
        let mut chars = source.chars();
        let mut in_class = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => escape(&mut chars, in_class, &mut out),
                '[' if !in_class => {
                    in_class = true;
                    out.push('[');
                }
                ']' if in_class => {
                    in_class = false;
                    out.push(']');
                }
                '[' | '&' | '~' if in_class => out.extend(['\\', c]),
                '.' if !in_class => out.push_str(r"[^\n\r\x{2028}\x{2029}]"),
                c if ignore_case && !in_class && c.is_ascii_alphabetic() => {
                    out.extend(['[', c.to_ascii_lowercase(), c.to_ascii_uppercase(), ']']);
                }
                c => out.push(c),
            }
        }
        out
    }

    fn escape(chars: &mut std::str::Chars<'_>, in_class: bool, out: &mut String) {
        let class = |out: &mut String, body: &str| {
            if in_class {
                out.push_str(body);
            } else {
                out.extend(["[", body, "]"]);
            }
        };
        match chars.next() {
            Some('s') => class(out, SPACES),
            Some('S') => out.extend(["[^", SPACES, "]"]),
            Some('d') => class(out, "0-9"),
            Some('w') => class(out, "0-9A-Za-z_"),
            Some('b') => out.push_str(r"(?-u:\b)"),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                out.extend([r"\x{", &hex, "}"]);
            }
            Some('/') => out.push('/'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
}

/// A compiled pattern from its JavaScript source; `i` after it is the flag.
macro_rules! js_regex {
    ($source:expr) => {
        js_regex!(@build $source, false)
    };
    ($source:expr, i) => {
        js_regex!(@build $source, true)
    };
    (@build $source:expr, $ignore_case:expr) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(&$crate::title_cleaner::js::translate(&$source, $ignore_case)).expect("pattern"));
        &*RE
    }};
}

/// The same for patterns that look ahead or behind.
macro_rules! js_fancy {
    ($source:expr) => {
        js_fancy!(@build $source, false)
    };
    ($source:expr, i) => {
        js_fancy!(@build $source, true)
    };
    (@build $source:expr, $ignore_case:expr) => {{
        static RE: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
            fancy_regex::RegexBuilder::new(&$crate::title_cleaner::js::translate(&$source, $ignore_case))
                .backtrack_limit(20_000_000)
                .build()
                .expect("pattern")
        });
        &*RE
    }};
}
pub(crate) use {js_fancy, js_regex};

/// Non-empty matches of a looking-around pattern, as byte ranges.
pub(crate) fn fancy_ranges(re: &fancy_regex::Regex, text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut at = 0;
    while at <= text.len() {
        let Ok(Some(found)) = re.find_from_pos(text, at) else { break };
        if found.end() == found.start() {
            break;
        }
        ranges.push((found.start(), found.end()));
        at = found.end();
    }
    ranges
}

/// `text` with every range replaced.
fn splice(text: &str, ranges: &[(usize, usize)], with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    for &(start, end) in ranges {
        out.push_str(&text[kept..start]);
        out.push_str(with);
        kept = end;
    }
    out.push_str(&text[kept..]);
    out
}

fn fancy_replace_all(re: &fancy_regex::Regex, text: &str, with: &str) -> String {
    splice(text, &fancy_ranges(re, text), with)
}

fn remove(re: &Regex, text: &str) -> String {
    re.replace(text, "").into_owned()
}

fn remove_all(re: &Regex, text: &str) -> String {
    re.replace_all(text, "").into_owned()
}

fn blank_all(re: &Regex, text: &str) -> String {
    re.replace_all(text, " ").into_owned()
}

// \b only works next to Latin letters, so CJK keywords sit outside it (otherwise "【動態歌詞】" never matches).
// Words that only ever describe the video ...
const HARD_NOISE: &str = r"official|music\s*video|m\/?v|p\/?v|lyrics?|pinyin|jyutping|romanized|hd|4k|uhd|hq|flac|visualizer|color\s*coded|engsub|remaster(?:ed)?|ost|cover(?:ed)?\s+by|english\s+translation";
// ... and words that are also used in song names ("Piano Man", "Live Forever")
const SOFT_NOISE: &str = r"audio|live|full\s*ver\.?|short\s*ver\.?|ver\.?|version|subs?|eng|chn|chi|jpn|rom|han|cc|topic|explicit|clean|acoustic|piano|cover|bgm|theme|teaser|performance|prod\.?";
const CJK_NOISE: &str = "超好[聽听]|新歌|新版|首播|單曲|单曲|動態歌詞|动态歌词|拼音|純享|纯享|完整版|官方|高音質|高音质|無損|无损|中字|字幕|歌詞|歌词|翻唱|現場|现场|原唱|가사|歌ってみた|踊ってみた|弾いてみた|주제가";

static NOISE_WORD_SOURCE: LazyLock<String> = LazyLock::new(|| format!(r"\b(?:{HARD_NOISE}|{SOFT_NOISE})\b|^\s*from\b|{CJK_NOISE}"));
static HARD_NOISE_SOURCE: LazyLock<String> = LazyLock::new(|| format!(r"\b(?:{HARD_NOISE})\b|{CJK_NOISE}"));
static ALL_NOISE_SOURCE: LazyLock<String> = LazyLock::new(|| format!(r"\b(?:{HARD_NOISE}|{SOFT_NOISE})\b|{CJK_NOISE}"));

pub(crate) fn noise_word_re() -> &'static Regex {
    js_regex!(NOISE_WORD_SOURCE, i)
}

// What kind of song it is within a film / drama. The name next to one of these is the work, not the song.
pub(crate) const THEME_WORDS: &str = r"(?:主題曲|主题曲|片尾曲|片頭曲|片头曲|插曲|印象曲|推廣曲|推广曲|宣傳曲|宣传曲|寄意曲|分手曲|片頭|片尾|主題歌|挿入歌|テーマ|オープニング|エンディング|\bOST\b|\bO\.S\.T\.?)";
const WORK_WORDS: &str = r"(?:電影|电影|電視劇|电视剧|連續劇|连续剧|劇集|剧集|影集|影視劇|影视剧|韓劇|韩剧|台劇|大戲|八點檔|動畫電影|アニメーション映画|アニメーション|動畫|动画|TV\s*アニメ|アニメ|映画|ドラマ|Movie|TV\s*Anime|Anime|Drama)";
const QUOTED: &str = r#"(?:《[^《》]*》|〈[^〈〉]*〉|「[^「」]*」|『[^『』]*』|"[^"]*"|\[[^\[\]]*\])"#;

fn theme_re() -> &'static Regex {
    js_regex!(THEME_WORDS, i)
}

fn work_re() -> &'static Regex {
    js_regex!(WORK_WORDS, i)
}

pub(crate) fn collapse_spaces(text: &str) -> String {
    text.split(js::is_space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

pub(crate) fn strip_platform_suffix(raw_title: &str) -> String {
    let suffix = js_regex!(r"\s*[-–—|•·]\s*(YouTube Music|YouTube|Spotify|SoundCloud|KKBOX|Apple Music|Bilibili|嗶哩嗶哩|哔哩哔哩)\s*$", i);
    let mut s = remove(js_regex!(r"^\(\d+\+?\)\s*"), js::trim(raw_title));
    for _ in 0..2 {
        s = js::trim(&remove(suffix, &s)).to_string();
    }
    s
}

fn unify_look_alikes(text: &str) -> String {
    let mut s = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{feff}' | '\u{fe0e}' | '\u{fe0f}' => {}
            '（' => s.push('('),
            '）' => s.push(')'),
            '［' => s.push('['),
            '］' => s.push(']'),
            '＜' => s.push('〈'),
            '＞' => s.push('〉'),
            '＆' => s.push('&'),
            '：' => s.push(':'),
            '“' | '”' | '＂' => s.push('"'),
            '‘' | '’' | '＇' => s.push('\''),
            '｜' | '│' | '┃' | '¦' | '∣' | '丨' => s.push('|'),
            '〖' => s.push('【'),
            '〗' => s.push('】'),
            c => s.push(c),
        }
    }
    let s = js_regex!(r"《\s*#").replace_all(&s, "《");
    s.replace('／', " / ").replace('－', "-")
}

/// A music note between two names separates them.
fn split_at_notes(text: &str) -> String {
    let named = js_regex!(r"[\p{L}\p{N}]");
    let letter = |c: char| named.is_match(c.encode_utf8(&mut [0; 4]));
    let ranges: Vec<_> = text
        .match_indices(['♪', '♫', '♬', '♩'])
        .map(|(at, note)| (at, at + note.len()))
        .filter(|&(start, end)| {
            text[..start].trim_end_matches(js::is_space).chars().next_back().is_some_and(letter)
                && text[end..].trim_start_matches(js::is_space).chars().next().is_some_and(letter)
        })
        .collect();
    splice(text, &ranges, " | ")
}

/// Full-width / decorative look-alikes -> one form, emoji and hashtags out. Takes and returns plain text.
fn unify_symbols(text: &str) -> String {
    let s = split_at_notes(&unify_look_alikes(text));
    let s = blank_all(js_regex!(r"[\p{Extended_Pictographic}♪♫♬♩★☆❤]"), &s);
    // a wide gap separates names: "王菲   容易受傷的女人"
    let wide = js_regex!(r"\s{3,}");
    let gaps: Vec<_> = wide.find_iter(&s).filter(|m| m.start() > 0 && m.end() < s.len()).map(|m| (m.start(), m.end())).collect();
    let s = splice(&s, &gaps, " | ");
    // "l" / "I" typed as a vertical bar
    let s = fancy_replace_all(js_fancy!(r"\sl\s|\s{2,}I\s{2,}|\sI\s(?=\s*(?:19|20)\d\d)"), &s, " | ");
    let s = js_regex!(r"\s_\s").replace_all(&s, " - ").into_owned();
    let s = fancy_replace_all(js_fancy!(r"(?<=[\u3400-\u9fff])MV(?=\s*[-–—])"), &s, "");
    let mut s = blank_all(js_regex!(r"(^|\s)@[\w.]+"), &s);
    // "宇翔YU XIANG I 搀扶 I 华语版": but never the English word in "I Knew I Loved You"
    if js_regex!(r"\sI\s").find_iter(&s).count() > 1 {
        s = fancy_replace_all(js_fancy!(r"\sI\s(?=[\u3400-\u9fff])|(?<=[\u3400-\u9fff])\sI\s"), &s, " | ");
    }
    // "The Chainsmokers - #SELFIE": the tag is the song itself
    let s = js_regex!(r"(^|\s[-–—]\s+)#([^\s#《》])").replace(&s, "${1}${2}");
    // "#李佳薇 《千年之恋》": a hashtag before the song mark is the singer; the ones after it are just tags
    let mark = s.find('《');
    js_regex!(r"#([^\s#《》]+)")
        .replace_all(&s, |tag: &Captures| match mark {
            Some(mark) if tag.get(0).is_some_and(|m| m.start() < mark) => format!("{} ", &tag[1]),
            _ => " ".to_string(),
        })
        .into_owned()
}

fn closer(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '【' => Some('】'),
        '『' => Some('』'),
        '「' => Some('」'),
        '«' => Some('»'),
        _ => None,
    }
}

/// Where the group opened at the start of `text` ends.
fn closing_at(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

fn is_noise_group(open: char, inner: &str) -> bool {
    let named = js_regex!(r"[\p{L}\p{N}]");
    // ( ) and [ ] hold notes; the other marks often hold the song, so there a word like "Live" alone proves nothing
    let is_note = if open == '(' || open == '[' {
        noise_word_re().is_match(inner)
    } else {
        js_regex!(HARD_NOISE_SOURCE, i).is_match(inner)
            || (noise_word_re().is_match(inner) && !named.is_match(&js::text(&remove_all(js_regex!(ALL_NOISE_SOURCE, i), inner))))
    };
    is_note || theme_re().is_match(inner) || (open == '(' && work_re().is_match(inner))
}

/// No title nests brackets this deep; what is further inside stays as it is instead of using up the stack.
const MAX_BRACKET_DEPTH: usize = 200;

/// Remove bracket groups (any nesting) whose content is noise or names a film / drama.
fn strip_noise_brackets(text: &str) -> String {
    strip_nested(text, 0)
}

fn strip_nested(text: &str, depth: usize) -> String {
    if depth == MAX_BRACKET_DEPTH {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(open) = text[at..].chars().next() {
        let width = open.len_utf8();
        let Some(close) = closer(open) else {
            out.push(open);
            at += width;
            continue;
        };
        let Some(end) = closing_at(&text[at..], open, close) else {
            out.push(' '); // unbalanced: drop the stray mark
            at += width;
            continue;
        };
        let inner = &text[at + width..at + end];
        if is_noise_group(open, inner) {
            out.push(' ');
        } else {
            out.push(open);
            out.push_str(&strip_nested(inner, depth + 1));
            out.push(close);
        }
        at += end + close.len_utf8();
    }
    out
}

// "... Chinese English Lyrics", "... Dance Performance Video": words of a song name ("Just Dance", "Lost in
// Translation") only count as noise together with a word that describes the video
const TRAILING_NOISE: &str = r"[\s\-–—:,.~/&|]*(?:\b(?:(?:(?:chinese|english|mandarin|cantonese|pinyin|romanized)[\s/+&]+)*(?:lyrics?\s*videos?|lyrics?)|(?:english|chinese|pinyin|歌詞|歌词)[\s/+&]+(?:english[\s/+&]+)?translation|(?:official\s+)?(?:music|lyric|live|animation|anime|collaboration)\s+(?:m\/?v|video|audio)|official\s+(?:(?:dance|performance)\s+)?(?:m\/?v|video|audio)|dance\s+practice(?:\s+video)?|official(?:\s+(?:audio|animation|anime))?|ost|m\/?v|p\/?v|pinyin|jyutping|hd|4k|hq|flac|full\s*version|visualizer)\b|官方|首播|完整版?|單曲|(?:HD|高清)版|高畫質|高清(?:音[質质])?|抖音版|\b\d{3}k\b|\bKTV\b|中英文?字幕|[經经]典情歌|動態歌詞|动态歌词|歌詞版?|歌词版?|字幕|拼音|無損音[樂质質]|无损音[乐质]|高音質|高音质|純享版?|纯享版?|粵語版?|粤语版?|國語版?|アニメ|가사|主題曲|主题曲|(?:中文|英文|日文)?翻唱(?:歌曲)?|(?:中英|中日|英文)?(?:翻譯|翻译))\s*$";

/// "ヤラララ / 緑仙 Cover": but "Break My Cover" is a song
fn strip_cjk_cover(text: &str) -> &str {
    let Some(found) = js_regex!(r"cover\s*$", i).find(text) else { return text };
    let before = text[..found.start()].trim_end_matches(js::is_space);
    let cjk = before.chars().next_back().is_some_and(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}'));
    if cjk {
        &text[..found.start()]
    } else {
        text
    }
}

pub(crate) fn strip_trailing_noise(text: &str) -> String {
    // "完整版——周传雄《...》", "... -華納official HQ官方版MV"
    let leading = js_regex!(r"^\s*(?:(?:完整版|官方|首播|純享|纯享|新歌|抖音|MV|主題[一二三四五])\s*[-–—:|]+\s*)+", i);
    let performed_by = js_regex!(r"\s+(?:(?:performed|cover(?:ed)?|sung)\s+by\s+|(?:歌|踊|弾)ってみた|in\s+the\s+live\s+lounge).*$", i);
    let mut s = remove(version_suffix_re(), &remove(performed_by, &remove(leading, &collapse_spaces(text))));
    for _ in 0..8 {
        let without = remove(js_regex!(TRAILING_NOISE, i), &s);
        let next = js::trim(strip_cjk_cover(&without)).to_string();
        if next == s || next.is_empty() {
            break;
        }
        s = next;
    }
    s
}

/// "Song - Remastered 2011", "Song - Live at Wembley": a version note, not a second name
fn version_suffix_re() -> &'static Regex {
    js_regex!(r#"\s+[-–—]\s+(?:(?:\d{4}\s+)?remaster(?:ed)?(?:\s+\d{4})?(?:\s+version)?|live(?:\s+(?:at|in|from|on)\b.*)?|radio\s+edit|single\s+version|album\s+version|acoustic(?:\s+version)?|from\s+["“].*)\s*$"#, i)
}

/// 電影《X》主題曲 / TVアニメ『X』第2クールED主題歌 / TV Anime "X"
///
/// The JavaScript pattern starts with `(?:(?<=[/|]\s*)[CJK]{1,6}?|[×x]\s*|\s*)`: the lookbehind has no fixed width,
/// so every position is tried by hand, in the same order.
fn blank_work_then_name(text: &str) -> String {
    static TAIL: LazyLock<String> = LazyLock::new(|| format!(r#"{WORK_WORDS}\s*{QUOTED}(?:[^《〈「『"\[|/]{{0,24}}?{THEME_WORDS}(?:曲|歌)?)*"#));
    static AFTER_BAR: LazyLock<String> = LazyLock::new(|| format!(r"^[\u4e00-\u9fff]{{1,6}}?{}", *TAIL));
    static ELSEWHERE: LazyLock<String> = LazyLock::new(|| format!(r"^(?:[×xX]\s*|\s*){}", *TAIL));
    if !work_re().is_match(text) {
        return text.to_string();
    }
    let mut ranges = Vec::new();
    let mut kept = 0;
    for (at, _) in text.char_indices() {
        if at < kept {
            continue;
        }
        let rest = &text[at..];
        let after_bar = text[..at].trim_end_matches(js::is_space).ends_with(['/', '|']);
        let found = after_bar.then(|| js_regex!(AFTER_BAR, i).find(rest)).flatten().or_else(|| js_regex!(ELSEWHERE, i).find(rest));
        if let Some(found) = found {
            kept = at + found.end();
            ranges.push((at, kept));
        }
    }
    splice(text, &ranges, " ")
}

/// Film, drama, album and show names.
fn remove_works(text: &str) -> String {
    static NAME_THEN_THEME: LazyLock<String> =
        LazyLock::new(|| format!(r"{QUOTED}\s*的?\s*(?:{WORK_WORDS})?\s*{THEME_WORDS}(?:\s*[/、]?\s*{THEME_WORDS})*"));
    // 《微微一笑很傾城片頭曲》: the theme word is inside the mark
    static THEME_INSIDE: LazyLock<String> = LazyLock::new(|| format!(r"《[^《》]*{THEME_WORDS}》"));
    let s = blank_work_then_name(text);
    let s = blank_all(js_regex!(NAME_THEN_THEME, i), &s);
    let s = blank_all(js_regex!(THEME_INSIDE, i), &s);
    // 2002年《X》專輯
    let s = blank_all(js_regex!(r"(?:(?:19|20)\d\d\s*年?\s*)《[^《》]*》\s*(?:專輯|专辑)?|《[^《》]*》\s*(?:專輯|专辑)|【[^【】]*(?:專輯|专辑)】"), &s);
    blank_all(js_regex!(r"《?\s*(?:我是)?歌手\s*(?:20\d\d|\d)?\s*》|SINGER\s*20\d\d|I\s*AM\s*A\s*SINGER\s*\d*", i), &s)
}

/// Everything that is not artist / song removed; "|" between segments is kept. Takes and returns [`js::units`].
pub(crate) fn clean_title(raw_title: &str) -> String {
    let unified = unify_symbols(&js::text(&strip_platform_suffix(raw_title)));
    // Whole brackets first: "【三立八點檔『炮仔聲』片頭曲】" without the name inside would look like a song
    let mut s = strip_noise_brackets(&js::units(&unified));
    s = remove(js_regex!(r#"\s*[-–—]\s*[^\s|《》〈〉【】「」『』"'()[\]]{0,6}official\s.*$"#, i), &s);
    let without_works = remove_works(&s);
    // Only trust the removal when something song-like is left
    if js_regex!(r"[\p{L}\p{N}]").is_match(&js::text(&remove_all(noise_word_re(), &without_works))) {
        s = without_works;
    }
    let s = blank_all(js_regex!(r"\(\s*\)|\[\s*\]|【\s*】|「\s*」|『\s*』"), &strip_noise_brackets(&s));
    let edges = js_regex!(r"^[\s\-–—:,、/]+|[\s–—:,、/]+$|\s+-$");
    s.split('|')
        .map(|segment| remove_all(edges, &strip_trailing_noise(segment)))
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

/// A title from a music player or typed by the user is already clean: only notes in brackets and version suffixes go.
pub(crate) fn clean_player_title(raw_title: &str) -> String {
    let s = collapse_spaces(&strip_platform_suffix(raw_title));
    let cleaned = remove(version_suffix_re(), &collapse_spaces(&strip_noise_brackets(&s)));
    if cleaned.is_empty() {
        s
    } else {
        cleaned
    }
}

/// Single clean string without the "| ..." tail (kept for callers that only need noise removal).
pub fn strip_noise(text: &str) -> String {
    let cleaned = clean_title(&js::units(text));
    js::text(&collapse_spaces(cleaned.split('|').next().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_cases_like_javascript() {
        assert_eq!(js::len(&js::units("a𝐎𠮷")), 5);
        assert_eq!(js::text(&js::units("a𝐎𠮷")), "a𝐎𠮷");
        assert!(js_regex!("ks", i).is_match("KS"));
        assert!(!js_regex!("ks", i).is_match("\u{212a}\u{17f}"));
        assert!(js_regex!(r"a\sb").is_match("a\u{feff}b") && !js_regex!(r"a\sb").is_match("a\u{85}b"));
    }
}

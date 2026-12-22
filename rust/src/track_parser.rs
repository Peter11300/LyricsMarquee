//! Smart parser for cleaning messy YouTube / browser / GSMTC / media-control titles into clean (artist, title)
//! candidates for accurate lyrics lookup. A port of `trackParser.js` with the same results.
//!
//! The public functions take plain text; everything private works on [`js::units`] (see `title_cleaner`).

use std::sync::LazyLock;

use regex::Regex;

use crate::title_cleaner::{
    clean_player_title, clean_title, collapse_spaces, fancy_ranges, js, js_fancy, js_regex, noise_word_re, strip_platform_suffix,
    strip_trailing_noise, THEME_WORDS,
};
use crate::types::Reading;

/// The reading used first and further readings, best first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub title: String,
    pub artist: String,
    pub alternates: Vec<Reading>,
}

const MAX_CANDIDATES: usize = 10;
const MAX_MUSIC_DURATION_SEC: f64 = 720.0; // 12 minutes

fn channel_noise_re() -> &'static Regex {
    // Uploaders that are a label, a TV channel or a lyrics channel rather than the singer
    js_regex!(r"(?:records?|music|vevo|official|channel|entertainment|tv|studio|labels?|lyrics?|smtown|1thek|jyp|first take|sessions?|network|anime|movies?|vibes?|唱片|音樂|音乐|娛樂|娱乐|官方|頻道|频道|歌詞|歌词|華研|チャンネル|公式)", i)
}

/// "| ..." parts that describe the video instead of naming the artist or the song
fn noise_segment_re() -> &'static Regex {
    js_regex!(r"\b(?:live\s+(?:at|in|from|ver|video)|20\d\d\s+live|sessions?|first take|singer|lyrics?|(?:chinese|mandarin|theme)\s+songs?|official|subs?|vocal|version|classic|tribute|cover\s+by|ost|mango\s*tv)\b|大團誕生|翻唱|愛奇藝|爱奇艺|[經经]典情歌|台劇|公視|公视|華語|华语|歌詞|歌词|女声|女聲|男声", i)
}

fn dedicated_source_re() -> &'static Regex {
    js_regex!(r"^(?:Spotify|Apple Music|KKBOX|SoundCloud|.*YT Music.*|.*Spotify Web.*)$", i)
}

fn music_signal_re() -> &'static Regex {
    js_regex!(r"(?:\bofficial\s*(?:music\s*)?video\b|\bofficial\s*audio\b|\blyric(?:s|\s*video)?\b|\bm\/?v\b|\bcover\b|\bost\b|-\s*topic\b|歌詞|歌词|純享|纯享|翻唱|主題曲|主题曲|片頭曲|片尾曲|插曲|主題歌|テーマ|歌ってみた|music\s*video)", i)
}

/// Players that supply a real artist tag, unlike a browser tab where it is the channel name.
pub fn is_music_player(source: &str) -> bool {
    dedicated_source_re().is_match(&js::units(source))
}

pub fn is_label_channel(name: &str) -> bool {
    channel_noise_re().is_match(&js::units(name))
}

/// Heuristically detect non-music videos (podcasts, vlogs, tutorials, movies, livestreams) on generic browser /
/// video players so LyricsMarquee won't waste LRCLIB quota or block video subtitles.
pub fn is_likely_non_music(raw_title: &str, raw_artist: &str, duration: Option<f64>, source: &str) -> bool {
    if is_music_player(source) {
        return false;
    }
    let title = js::units(raw_title);
    let combined = format!("{title} {}", js::units(raw_artist));
    // A film's theme song uploaded by the platform itself is still music
    let video_platform = js_regex!(r"(?:\bnetflix\b|\bdisney\+|prime\s*video|\bhbo\b|\btwitch\b|動畫瘋|愛奇藝|line\s*tv|friday影音|catchplay)", i);
    if video_platform.is_match(&combined) && !music_signal_re().is_match(&title) {
        return true;
    }
    if duration.is_some_and(|seconds| seconds > MAX_MUSIC_DURATION_SEC) {
        return true;
    }
    // Only apply keyword heuristics when there are no explicit music markers
    let keyword = js_regex!(r"(?:(?:\b(?:podcast|vlog|unboxing|tutorial|walkthrough|gameplay|playthrough|let'?s\s+play|livestream|trailer|teaser|review|reaction|episode|highlights?|interview|documentary|lecture|webinar|course|breaking\s+news)\b)|(?:\bep\.?\s*\d+\b|\bs\d{1,2}e\d{1,2}\b)|(?:開箱|教學|評測|實況|攻略|新聞|專訪|訪談|播客|精華|預告|影評|解說|劇透|紀錄片|演講|課程|直播|日常紀錄|第\s*\d+\s*[集話期]))", i);
    !music_signal_re().is_match(&combined) && keyword.is_match(&title)
}

/// Keeps the first of equal strings.
fn unique(list: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in list {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn unwrap_outer_brackets(text: &str) -> String {
    let s = collapse_spaces(text);
    let pairs = [('《', '》'), ('【', '】'), ('「', '」'), ('『', '』'), ('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')];
    for (open, close) in pairs {
        if s.starts_with(open) && s.ends_with(close) && js::len(&s) > 2 {
            return collapse_spaces(&s[open.len_utf8()..s.len() - close.len_utf8()]);
        }
    }
    s
}

/// Split a bilingual string like "艾怡良 Eve Ai" or "晴天 Sunny Day" or "Eve Ai 艾怡良" into distinct language
/// segments so matching works for either CJK or Latin names.
fn split_bilingual_parts(text: &str) -> Vec<String> {
    let s = collapse_spaces(text);
    if s.is_empty() {
        return Vec::new();
    }
    // The other name may start with a sign or an accented letter: "?te 壞特", "Beyoncé 碧昂絲"
    let cjk_first = js_regex!(r"^([\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af][\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*?)(\s*)([^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af\s()[\]][^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af()[\]]*)$");
    let latin_first = js_regex!(r"^([^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af()[\]]*[^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af()[\]\s])(\s*)([\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af][\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*)$");
    let split = if let Some(m) = cjk_first.captures(&s) {
        Some((collapse_spaces(&m[1]), !m[2].is_empty(), m[3].to_string(), true))
    } else {
        latin_first.captures(&s).map(|m| (collapse_spaces(&m[3]), !m[2].is_empty(), m[1].to_string(), false))
    };
    let Some((cjk, space, latin, cjk_came_first)) = split else { return vec![s] };
    if !js_regex!(r"\p{Script=Latin}").is_match(&js::text(&latin)) {
        return vec![s];
    }
    let latin = collapse_spaces(&latin);
    // A one-character name ("光 Light") needs the space, otherwise it is part of one word
    if js::len(&latin) < 2 || (js::len(&cjk) < 2 && !(space && cjk_came_first)) {
        return vec![s];
    }
    unique([s, cjk, latin])
}

fn has_cjk(text: &str) -> bool {
    js_regex!(r"[\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af]").is_match(text)
}

/// Split parts, most useful for a lyrics search first: CJK name for Chinese / Japanese, Latin name for Korean.
fn language_variants(text: &str) -> Vec<String> {
    let mut parts = split_bilingual_parts(text);
    if parts.is_empty() {
        return parts;
    }
    let full = parts.remove(0);
    let hangul = js_regex!(r"[\uac00-\ud7af]");
    let korean = parts.iter().any(|p| hangul.is_match(p));
    parts.sort_by_key(|p| has_cjk(p) == korean);
    parts.push(full);
    parts
}

/// "above the time(시간의 바깥)" -> every name that may appear in a lyrics database, best first.
fn names_of(text: &str) -> Vec<String> {
    // "with" only in brackets: "Stay With Me" is a song name
    let feat = js_regex!(r"\s*[(\[]\s*with\s+[^)\]]+[)\]]|\s+w[./]\s+.*$|\s*[(\[]?\s*\b(?:(?:feat|ft)\.\s*|(?:feat|ft|featuring)\s+)[^)\]]+[)\]]?", i);
    let edges = js_regex!(r"^[\s\-–—:,]+|[\s–—:,]+$");
    let featured = feat.replace_all(text, " ");
    let clean = unwrap_outer_brackets(&collapse_spaces(&edges.replace_all(&featured, "")));
    if clean.is_empty() {
        return Vec::new();
    }
    let outside = collapse_spaces(&js_regex!(r"[(\[][^()\[\]]*[)\]]").replace_all(&clean, " "));
    // Parentheses that hold a version note, so their content is never another name of the song
    let version_note = js_regex!(r"feat|ft\.|prod|from|ver|版|live|cover|remix|reloaded|mix|ost|part|\d{4}|^[國国粵粤台]$", i);
    let inside = js_regex!(r"[(\[]([^()\[\]]+)[)\]]")
        .captures_iter(&clean)
        .map(|m| collapse_spaces(&m[1]))
        .filter(|x| !x.is_empty() && !version_note.is_match(x));
    let mut list = language_variants(&outside);
    list.extend(inside.flat_map(|x| language_variants(&x)));
    if outside.is_empty() {
        list.push(clean.clone());
    }
    list.push(clean);
    unique(list.iter().map(|x| collapse_spaces(x)).filter(|x| !x.is_empty()))
}

/// Singers joined by "&", "x", "、" are indexed under the first one in most databases.
fn artists_of(text: &str) -> Vec<String> {
    let all = names_of(text);
    let joint = js_fancy!(r"\s*(?:&|、|,|×|(?<=[\u3400-\u9fff\u3040-\u30ff])\/|\s\/\s|\s[xX]\s|\svs\.?\s|\s\+\s)\s*");
    let cut = fancy_ranges(joint, text).first().map_or(text.len(), |&(start, _)| start);
    let first = collapse_spaces(&text[..cut]);
    if first.is_empty() || first == collapse_spaces(text) {
        return all;
    }
    unique(names_of(&first).into_iter().chain(all))
}

/// Every name of a song that may appear in a lyrics database, best first.
pub fn name_variants(text: &str) -> Vec<String> {
    names_of(&js::units(text)).iter().map(|x| js::text(x)).collect()
}

/// The same for a singer, or several of them.
pub fn artist_variants(text: &str) -> Vec<String> {
    artists_of(&js::units(text)).iter().map(|x| js::text(x)).collect()
}

/// 3-character names that start with a surname which rarely starts a song title. Only a hint for which side of
/// "A - B" is the singer; the lookup has the last word.
fn is_person_name(text: &str) -> bool {
    let name = js_regex!(r"^[陳陈林李王張张劉刘蔡楊杨鄭郑謝谢郭洪邱曾廖賴赖徐周葉叶蘇苏莊庄呂吕羅罗蕭萧潘簡简朱鍾钟蔣蒋彭詹胡施沈余盧卢梁趙赵顏颜柯翁魏孫孙戴范宋鄧邓杜傅侯曹薛卓馮冯董姚鄒邹韓韩譚谭袁崔古][\u4e00-\u9fff]{2}$");
    language_variants(text).first().is_some_and(|x| name.is_match(x))
}

/// "Uh huh - Ape 高愷蔚": a stage name with a three-character name behind it, next to a song without Chinese.
fn is_named_person(text: &str, song: &str) -> bool {
    !has_cjk(song) && js_regex!(r"^[A-Za-z][\w.]*\s+[高黃黄方江石夏白馬马金唐孔龔龚曲溫温][\u4e00-\u9fff]{2}$").is_match(text)
}

struct Dash {
    artist: String,
    title: String,
}

fn split_artist_title(text: &str) -> Option<Dash> {
    // "蘇宥蓉-心若下車": without spaces only when a CJK name touches the dash, so "Jay-Z" stays whole
    let m = [
        js_regex!(r"^(.+?)\s+[-–—]\s*(.+)$"),
        js_regex!(r"^(.+?)\s*[-–—]\s+(.+)$"),
        js_regex!(r"^([^-–—]*[\u3400-\u9fff\u3040-\u30ff])[-–—]([^-–—]{2,})$"),
        js_regex!(r"^([^-–—]{2,})[-–—]([\u3400-\u9fff\u3040-\u30ff][^-–—]*)$"),
    ]
    .iter()
    .find_map(|re| re.captures(text))?;
    let tags = js_fancy!(r"^(?:\s*(?:【[^【】]*】|\[[^\[\]]*\]))+(?=\s*\S)");
    let tag_end = fancy_ranges(tags, &m[1]).first().map_or(0, |&(_, end)| end);
    let left = strip_trailing_noise(&js_regex!(r"\s+cover$", i).replace(&m[1][tag_end..], ""));
    // a quoted line of the lyrics
    let quote = js_fancy!(r"(?<=\S)\s*(?:『[^『』]{10,}』|「[^「」]{10,}」).*$");
    let quote_start = fancy_ranges(quote, &m[2]).first().map_or(m[2].len(), |&(start, _)| start);
    let right = collapse_spaces(&m[2][..quote_start]);
    (!left.is_empty() && !right.is_empty()).then_some(Dash { artist: left, title: right })
}

/// Marks that always name a song come first; 【】「」[] are also used for quotes and side notes.
fn song_marks() -> [(bool, Regex2); 9] {
    [
        (true, Regex2::Plain(js_regex!(r"《([^《》]+)》"))),
        (true, Regex2::Plain(js_regex!(r"〈([^〈〉]+)〉"))),
        (false, Regex2::Plain(js_regex!(r"^「([^「」]+)」"))),
        (false, Regex2::Plain(js_regex!(r#"(?:^|[\s)\]】|])"([^"]+)""#))),
        (false, Regex2::Looking(js_fancy!(r"(?:^|[\s)\]】|])'((?:[^']|'(?=[a-zA-Z]))+)'(?![a-zA-Z])", i))),
        (false, Regex2::Plain(js_regex!(r"【([^【】]+)】"))),
        (false, Regex2::Plain(js_regex!(r"「([^「」]+)」"))),
        (false, Regex2::Plain(js_regex!(r"『([^『』]+)』"))),
        (false, Regex2::Plain(js_regex!(r"\[([^\[\]]{2,})\]"))),
    ]
}

#[derive(Clone, Copy)]
enum Regex2 {
    Plain(&'static Regex),
    Looking(&'static fancy_regex::Regex),
}

impl Regex2 {
    /// (start of the match, first group) of every match.
    fn matches<'t>(self, text: &'t str) -> Vec<(usize, &'t str)> {
        match self {
            Regex2::Plain(re) => re.captures_iter(text).filter_map(|m| Some((m.get(0)?.start(), m.get(1)?.as_str()))).collect(),
            Regex2::Looking(re) => re.captures_iter(text).map_while(Result::ok).filter_map(|m| Some((m.get(0)?.start(), m.get(1)?.as_str()))).collect(),
        }
    }
}

/// Is position `at` inside an open bracket? "『Zhi guang(《Que gu》 ...)』" only explains the title before it.
fn is_nested(before: &str) -> bool {
    [('(', ')'), ('[', ']'), ('『', '』'), ('「', '」'), ('【', '】')].iter().any(|&(open, close)| before.rfind(open) > before.rfind(close))
}

struct Marked {
    strong: bool,
    mark: Option<char>,
    title: String,
    before: String,
    after: String,
}

fn without_last_char(text: &str) -> &str {
    text.char_indices().next_back().map_or("", |(at, _)| &text[..at])
}

/// First marked song in `text`.
fn find_marked_song(text: &str) -> Option<Marked> {
    let mut opening = None;
    for (strong, re) in song_marks() {
        for (start, group) in re.matches(text) {
            let title = collapse_spaces(group);
            if title.is_empty() {
                continue;
            }
            let Some(open) = text[start..].find(group).map(|at| start + at) else { continue };
            // In front of the mark. (Without a mark JavaScript slices to -1: everything but the last character.)
            let mark = text[..open].chars().next_back();
            let head = if open == 0 { without_last_char(text) } else { without_last_char(&text[..open]) };
            if strong && is_nested(head) {
                continue;
            }
            let mut rest = text[open + group.len()..].chars();
            rest.next(); // the closing mark
            let found = Marked { strong, mark, title, before: collapse_spaces(head), after: collapse_spaces(rest.as_str()) };
            // 「Song」singer: this mark opens a title only to name the song
            let song_only = found.mark == Some('「') && found.before.is_empty();
            if song_only && !clean_singer(&js_regex!(r#"["'《〈【「『\[(].*$"#).replace(&found.after, "")).is_empty() {
                return Some(found);
            }
            // "【爆音】[...] シェリル「ライオン」": a weak mark that opens the title is usually a tag, look further first
            if strong || !found.before.is_empty() {
                return Some(found);
            }
            opening.get_or_insert(found);
        }
    }
    opening
}

fn same_name(a: &str, b: &str) -> bool {
    let strip = |v: &str| js_regex!(r"[\s\p{P}\p{S}]+").replace_all(&js::text(v).to_lowercase(), "").into_owned();
    let (x, y) = (strip(a), strip(b));
    if x.is_empty() || y.is_empty() {
        return false;
    }
    let shorter = crate::util::js_len(&x).min(crate::util::js_len(&y));
    x == y || (shorter >= 2 && (x.contains(&y) || y.contains(&x)))
}

/// Text in front of or behind the song that does not name anybody
fn not_a_singer_re() -> &'static Regex {
    static SOURCE: LazyLock<String> = LazyLock::new(|| format!(r"^(?:official|m/?v|p/?v|lyrics?|ost|官方|抖音|新歌|熱門|热门|經典|经典|{THEME_WORDS}|\s)+$"));
    js_regex!(SOURCE, i)
}

fn cut_fancy(re: &fancy_regex::Regex, text: String) -> String {
    match fancy_ranges(re, &text).first() {
        Some(&(start, end)) => format!("{}{}", &text[..start], &text[end..]),
        None => text,
    }
}

fn clean_singer(text: &str) -> String {
    let s = js_regex!(r"[!！。\s]+$").replace(text, "").into_owned();
    // "撕心裂肺的痛！黄霄雲"
    let s = cut_fancy(js_fancy!(r"^.*[!！。?？](?=.*[\u3400-\u9fff])"), s);
    // "悠禾演唱2026超火伤感情歌"
    let s = cut_fancy(js_fancy!(r"(?<=\S{2})(?:演唱|原唱)(?:(?:一首|19|20).*)?$"), s);
    let s = cut_fancy(js_fancy!(r"(?<=\S{2})\s*(?:全新|深情|高燃|傾情|倾情|温柔|溫柔)*(?:演绎|演繹|对唱|對唱|合唱|献唱|獻唱)$"), s);
    let s = js_regex!(r"^(?:\s*(?:【[^【】]*】|『[^『』]*』|\[[^\[\]]*\]))+").replace(&s, "");
    let s = collapse_spaces(&js_regex!(r"\s*[-–—]$").replace(&s, ""));
    let describes = noise_segment_re().is_match(&s) && !js_regex!(r"[\p{Script=Latin}]{2,}\s+[\p{Script=Latin}]{2,}").is_match(&js::text(&s));
    if s.is_empty() || js::len(&s) > 40 || s.contains('…') || not_a_singer_re().is_match(&s) || describes {
        return String::new();
    }
    s
}

/// "Palagi (Live at ...) - TJ Monterde", "群青(ぐんじょう) - YOASOBI": a note in front of the dash belongs to a song.
fn is_song_first(raw_title: &str) -> bool {
    js_regex!(r"^[^-–—]*[(（]([^()（）]*)[)）]\s*[-–—]\s*\S")
        .captures(raw_title)
        .is_some_and(|m| noise_word_re().is_match(&m[1]) || js_regex!(r"^[\u3040-\u30ff\s]+$").is_match(&m[1]))
}

#[derive(Default)]
struct Readings(Vec<Reading>);

impl Readings {
    fn add(&mut self, artist: &str, title: &str) {
        if !title.is_empty() {
            self.0.push(Reading { artist: artist.to_string(), title: title.to_string() });
        }
    }
}

/// What every segment of a title is read with.
struct Context<'a> {
    channel: &'a str,
    /// The channel, unless it is a label.
    singer: &'a str,
    song_first: bool,
    song_ends: bool,
}

impl Context<'_> {
    fn by_channel(&self, name: &str) -> bool {
        !self.channel.is_empty() && same_name(self.channel, name)
    }

    /// "A - B" in either order, the likelier one first.
    fn add_dash(&self, readings: &mut Readings, dash: &Dash) {
        // "... - Los! Los! Los! by 碧悠木"
        if let Some(credited) = js_regex!(r"^(.{2,}?)\s+by\s+(\S.*)$", i).captures(&dash.title) {
            readings.add(&credited[2], &credited[1]);
        }
        let flipped = !self.by_channel(&dash.artist)
            && (self.by_channel(&dash.title)
                || self.song_first
                || (is_person_name(&dash.title) && !is_person_name(&dash.artist))
                || is_named_person(&dash.title, &dash.artist));
        if flipped {
            readings.add(&dash.title, &dash.artist);
        }
        readings.add(&dash.artist, &dash.title);
        if !flipped {
            readings.add(&dash.title, &dash.artist);
        }
    }

    fn dash_of(&self, source: &str) -> Option<Dash> {
        // "back number-Blue Amber": without spaces only when the channel says where the singer ends
        let glued = !self.channel.is_empty() && js::lower(source).starts_with(&format!("{}-", js::lower(self.channel)));
        let mut dash = if glued {
            let rest: String = source.chars().skip(js::len(self.channel) + 1).collect();
            Some(Dash { artist: self.channel.to_string(), title: collapse_spaces(&rest) })
        } else {
            split_artist_title(source)
        }?;
        // "The Beatles - The Beatles - Let It Be"
        if let Some(rest) = dash.title.strip_prefix(&format!("{} - ", dash.artist)) {
            dash.title = rest.to_string();
        }
        Some(dash)
    }

    fn add_marked(&self, readings: &mut Readings, marked: &Marked, dash: Option<&Dash>, neighbour: &str) {
        let weak_dash = dash.filter(|_| !marked.strong);
        let strong_dash = dash.filter(|_| marked.strong);
        // "Opening FULL "Otonoke" by Creepy Nuts"
        let credit = js_regex!(r"^by\s+([^()\[\]【】|]+)", i).captures(&marked.after);
        let credited = credit.map_or_else(String::new, |m| clean_singer(&m[1]));
        if !credited.is_empty() {
            readings.add(&credited, &marked.title);
        }
        // "陳粒 - 果實『一句歌詞』": the text before a weak mark already is "Artist - Song", the mark is a quote
        // unless the dash only separates a series from its theme song: "... Opening FULL — Hitsujibungaku『Feel』"
        if let Some(dash) = weak_dash {
            if js_regex!(r"\b(?:opening|ending|op|ed|ost|theme)\b", i).is_match(&dash.artist) {
                readings.add(&dash.title, &marked.title);
            }
            self.add_dash(readings, dash);
        }
        let by = clean_singer(&marked.before);
        // "《烽月》劉宇寧", "《不得不爱》- Wilber Pan": the singer may follow the song
        let tail = js_regex!(r"^[-–—\s]+").replace(&marked.after, "");
        let after = clean_singer(&js_regex!(r#"["'《〈【「『\[(].*$"#).replace(&tail, ""));
        let follows = if marked.after.starts_with(['-', '–', '—']) { after.as_str() } else { "" };
        // "[Ado] \"Bad Apple!!\""
        let tag = js_regex!(r"^[【\[]([^【】\[\]]+)[】\]]$").captures(&marked.before);
        let tagged = tag.filter(|_| by.is_empty()).map_or_else(String::new, |m| clean_singer(&m[1]));
        // "体面分手『既然你不回头 那我就不挽留』": a long phrase with pauses is a lyric quote, the song is in front of it
        let is_quote = matches!(marked.mark, Some('『' | '「' | '"'))
            && dash.is_none()
            && js::len(&marked.title) >= 10
            && js_regex!(r"[，。、？！]|[\u3400-\u9fff]\s+[\u3400-\u9fff]").is_match(&marked.title);
        if is_quote && !by.is_empty() {
            readings.add(self.singer, &by);
        }
        if let Some(dash) = strong_dash {
            readings.add(&dash.artist, &marked.title);
        }
        let neighbour_singer = if [by.as_str(), follows, &tagged, self.singer, &after].iter().all(|x| x.is_empty()) {
            clean_singer(neighbour)
        } else {
            String::new()
        };
        let named = [by.as_str(), follows, &tagged, self.singer, &after, &neighbour_singer].into_iter().find(|x| !x.is_empty());
        readings.add(named.unwrap_or_default(), &marked.title);
        if by.is_empty() && !after.is_empty() {
            readings.add(&marked.title, &after);
        }
        if let Some(dash) = strong_dash {
            self.add_dash(readings, dash);
        }
    }

    fn read_segment(&self, readings: &mut Readings, segments: &[String], i: usize) {
        let mut segment = segments[i].clone();
        let neighbour = if i > 0 { segments.get(i - 1) } else { segments.get(i + 1) };
        let mut marked = find_marked_song(&segment);
        // "【EL6】ブリキノダンス / Element Sicks", "ダーリン / 須田景凪【Gero】": the weak mark is a tag next to a full "song / singer"
        if marked.as_ref().is_some_and(|m| !m.strong) {
            let untagged = collapse_spaces(&js_regex!(r"【[^【】]*】|\[[^\[\]]*\]").replace_all(&segment, " "));
            if !untagged.is_empty() && untagged != segment && js_regex!(r"\S\s+\/\s+\S").is_match(&untagged) {
                segment = untagged;
                marked = find_marked_song(&segment);
            }
        }
        let dash = match &marked {
            Some(m) if !m.before.is_empty() => self.dash_of(&js_regex!(r"\s*[-–—]$").replace(&m.before, "")),
            _ => self.dash_of(js_regex!(r"\s+\/\s+").split(&segment).next().unwrap_or_default()),
        };

        if let Some(marked) = &marked {
            self.add_marked(readings, marked, dash.as_ref(), neighbour.map_or("", String::as_str));
        } else if let Some(dash) = &dash {
            self.add_dash(readings, dash);
        } else {
            self.add_pair(readings, segments, &segment, i);
        }
    }

    /// "歌手｜歌名" or "歌名 / 歌手"
    fn add_pair(&self, readings: &mut Readings, segments: &[String], segment: &str, i: usize) {
        let slashes = js_fancy!(r"\s+\/\s+|(?<=[\u3400-\u9fff\u3040-\u30ff])\/|\/(?=[\u3400-\u9fff\u3040-\u30ff])");
        let mut slash = Vec::new();
        let mut kept = 0;
        for (start, end) in fancy_ranges(slashes, segment) {
            slash.push(&segment[kept..start]);
            kept = end;
        }
        slash.push(&segment[kept..]);
        let slash: Vec<String> = slash.into_iter().map(collapse_spaces).filter(|x| !x.is_empty()).collect();
        // "HOW THE WORLD GOES (Official MV) | A Message ...": a note ends the song, what follows is a description
        if i == 0 && self.song_ends && !self.singer.is_empty() && !segments.iter().any(|x| same_name(x, self.channel)) {
            readings.add(self.singer, segment);
            return;
        }
        let pair: &[String] = if slash.len() > 1 {
            &slash
        } else if i == 0 && segments.len() > 1 && find_marked_song(&segments[1]).is_none() {
            segments
        } else {
            return;
        };
        let channel_is_first = self.by_channel(&pair[0]);
        let channel_is_second = self.by_channel(&pair[1]);
        // "歌手｜歌名" is the usual order with "|", "歌名 / 歌手" with "/"
        let artist_first = channel_is_first || (!channel_is_second && slash.len() == 1);
        let (first, second) = if artist_first { (&pair[0], &pair[1]) } else { (&pair[1], &pair[0]) };
        readings.add(first, second);
        readings.add(second, first);
    }

    /// No structure at all: the uploader is the singer, or the words are "歌手 歌名" / "歌名 歌手"
    fn add_plain(&self, readings: &mut Readings, plain: &str) {
        let words: Vec<&str> = plain.split(' ').collect();
        let two_names = words.len() == 2 && words.iter().all(|w| has_cjk(w));
        let band_re = js_regex!(r"(?:樂團|乐团|樂隊|乐队|合唱團|合唱团)$");
        let band = two_names.then(|| words.iter().find(|w| band_re.is_match(w))).flatten();
        if let Some(band) = band {
            readings.add(band, words.iter().find(|w| *w != band).copied().unwrap_or_default());
        }
        // "정승환 (Jung Seung-Hwan) 너였다면 (If It Is You)"
        if let Some(named) = js_regex!(r"^(\S[^()]*)\(([^()]+)\)\s*(\S[^()]*)\(([^()]+)\)$").captures(plain) {
            readings.add(&format!("{}({})", &named[1], &named[2]), &format!("{}({})", &named[3], &named[4]));
        }
        // A singer's own channel: the whole title is the song. Any other channel: the singer must be in the title.
        if !two_names || !self.singer.is_empty() {
            readings.add(if self.singer.is_empty() { self.channel } else { self.singer }, plain);
        }
        if two_names {
            let swapped = is_person_name(words[1]) && !is_person_name(words[0]);
            let (a, b) = if swapped { (words[1], words[0]) } else { (words[0], words[1]) };
            readings.add(a, b);
            readings.add(b, a);
        }
    }
}

/// Possible readings of a cleaned title, most likely first. Every reading is only a search suggestion: the lyrics
/// lookup verifies it against the title before using it.
fn read_title(cleaned: &str, channel: &str, song_first: bool, song_ends: bool) -> Vec<Reading> {
    let mut readings = Readings::default();
    let singer = if channel_noise_re().is_match(channel) { "" } else { channel };
    let context = Context { channel, singer, song_first, song_ends };

    let all: Vec<String> = cleaned.split('|').map(collapse_spaces).filter(|x| !x.is_empty()).collect();
    let is_strong = |seg: &str| find_marked_song(seg).is_some_and(|m| m.strong);
    let names = |seg: &str| is_strong(seg) || split_artist_title(seg).is_some() || find_marked_song(seg).is_some_and(|m| !m.before.is_empty());
    let useful: Vec<String> = all
        .iter()
        .enumerate()
        .filter(|&(i, seg)| !(noise_segment_re().is_match(seg) && all.len() > 1) || names(seg) || (i == 0 && find_marked_song(seg).is_some()))
        .map(|(_, seg)| seg.clone())
        .collect();
    // "拍謝少年【噪音特區】演唱會 | 〈望時間會留〉": 《》〈〉 name the song wherever they are
    let only_channel = useful.len() == 1 && !channel.is_empty() && same_name(&useful[0], channel);
    let mut segments = if !useful.is_empty() && !only_channel { useful } else { all };
    segments.sort_by_cached_key(|seg| !is_strong(seg));

    for i in 0..segments.len() {
        context.read_segment(&mut readings, &segments, i);
    }
    if readings.0.is_empty() {
        context.add_plain(&mut readings, segments.first().map_or(cleaned, String::as_str));
    }
    if !singer.is_empty() {
        if let Some(title) = readings.0.first().map(|r| r.title.clone()) {
            readings.add(singer, &title);
        }
    }
    readings.0
}

fn is_cover(raw_title: &str) -> bool {
    js_regex!(r#"翻唱|歌ってみた|[女男][声聲]版|\bcover(?:ed)?\s*(?:by\b|[:：])|[(（[【][^)）\]】]*\bcover\b|["”'’」』》)\]】\u3040-\u9fff]\s*cover\b"#, i)
        .is_match(raw_title)
}

/// "Break My Cover" is a song, "(Cover by ...)", "『...』 Cover" and 翻唱 are not part of one.
pub fn is_cover_title(raw_title: &str) -> bool {
    is_cover(&js::units(raw_title))
}

/// Covers usually name the original singer, whose lyrics are the ones that exist
fn find_original_singer(raw_title: &str) -> String {
    [
        js_regex!(r"(?:原唱|original\s+(?:singer|artist)|originally\s+by|tribute\s+to)\s*[:：]?\s*([^()（）\[\]【】|｜#,，]{2,40})", i),
        js_regex!(r"翻唱\s*([\u3400-\u9fff]{2,4}?)(?:经典|經典|的|《)"),
        js_regex!(r"(?:^|[|｜\s])([\u3400-\u9fff]{2,4}?)(?:经典|經典)"),
    ]
    .iter()
    .find_map(|re| re.captures(raw_title))
    .map_or_else(String::new, |m| collapse_spaces(&m[1]))
}

/// A cover whose uploader also signs the title: "周传雄《寂寞沙洲冷》空灵女声版 #柯唯Chole" by "Chole (柯唯)"
fn cover_singer(raw_title: &str, channel: &str) -> String {
    // "Lyra·雲音 翻唱 | 《再回首》"
    if let Some(m) = js_regex!(r"^([^\s\-–—|｜《]{2,20})\s*翻唱").captures(raw_title) {
        return m[1].to_string();
    }
    if !is_cover(raw_title) || channel.is_empty() || channel_noise_re().is_match(channel) {
        return String::new();
    }
    artists_of(channel).into_iter().find(|name| js::len(name) >= 2 && raw_title.contains(name.as_str())).unwrap_or_default()
}

/// The readings in the order they are worth trying, each only once.
#[derive(Default)]
struct Candidates(Vec<Reading>);

impl Candidates {
    fn push(&mut self, artist: &str, title: &str) {
        let (artist_lower, title_lower) = (js::lower(artist), js::lower(title));
        let repeats_name = same_name(artist, title) && js::len(artist) > 2 && js::len(title) > 2 && artist_lower == title_lower;
        if title.is_empty() || repeats_name {
            return;
        }
        if !self.0.iter().any(|c| js::lower(&c.artist) == artist_lower && js::lower(&c.title) == title_lower) {
            self.0.push(Reading { artist: artist.to_string(), title: title.to_string() });
        }
    }
}

fn rank_readings(readings: &[Reading], raw_title: &str, channel: &str) -> Vec<Reading> {
    let expanded: Vec<(Vec<String>, Vec<String>)> = readings
        .iter()
        .map(|r| (if r.artist.is_empty() { vec![String::new()] } else { artists_of(&r.artist) }, names_of(&r.title)))
        .collect();
    let first = |list: &[String]| list.first().cloned().unwrap_or_default();
    let mut candidates = Candidates::default();
    let first_title = expanded.first().map(|(_, titles)| first(titles));
    let covering = cover_singer(raw_title, channel);
    if let (false, Some(title)) = (covering.is_empty(), &first_title) {
        candidates.push(&covering, title);
    }
    // Best names of every reading first, then the other-language names
    let original = find_original_singer(raw_title);
    for (i, (artists, titles)) in expanded.iter().enumerate() {
        candidates.push(&first(artists), &first(titles));
        if i == 0 && !original.is_empty() {
            candidates.push(&original, &first(titles));
        }
    }
    for (artists, titles) in &expanded {
        for artist in artists.iter().take(2) {
            for title in titles.iter().take(2) {
                candidates.push(artist, title);
            }
        }
    }
    if let (false, Some(title)) = (channel.is_empty(), &first_title) {
        candidates.push(channel, title);
    }
    candidates.0
}

/// A music player supplied a real artist tag: both names are taken as they are. `None` stands for the `undefined`
/// of the original, which differs from an empty text while repeats are dropped.
fn read_tagged(raw_title: &str, channel: &str) -> Parsed {
    let names = names_of(&clean_player_title(raw_title));
    let singers = artists_of(channel);
    let literal = collapse_spaces(&strip_platform_suffix(raw_title));
    let (name, singer) = (names.first().map(String::as_str), singers.first().map(String::as_str));
    let mut pairs: Vec<(Option<&str>, Option<&str>)> = Vec::new();
    for artist in singers.iter().take(2) {
        pairs.extend(names.iter().take(3).map(|title| (Some(artist.as_str()), Some(title.as_str()))));
    }
    pairs.push((singer, Some(&literal)));
    pairs.push((Some(channel), name));
    let reading = |&(artist, title): &(Option<&str>, Option<&str>)| Reading {
        artist: js::text(artist.unwrap_or_default()),
        title: js::text(title.unwrap_or_default()),
    };
    let alternates = pairs.iter().enumerate().filter(|&(n, pair)| !pairs[..n].contains(pair)).map(|(_, pair)| reading(pair)).collect();
    let best = reading(&(singer, name));
    Parsed { title: best.title, artist: best.artist, alternates }
}

/// Clean a raw artist + title pair (from Spotify / Apple Music / GSMTC / media-control / browser tab).
/// `trust_artist`: a music player supplied a real artist tag.
pub fn parse_track_metadata(title: &str, artist: &str, trust_artist: bool) -> Parsed {
    let (raw_title, raw_artist) = (js::units(title), js::units(artist));
    let topic = js_regex!(r"\s*-\s*Topic$", i);
    let channel = collapse_spaces(&topic.replace(&raw_artist, ""));
    if (trust_artist || topic.is_match(&raw_artist)) && !channel.is_empty() {
        return read_tagged(&raw_title, &channel);
    }
    let mut cleaned = clean_title(&raw_title);
    if cleaned.is_empty() {
        cleaned = collapse_spaces(&strip_platform_suffix(&raw_title));
    }
    // Lyrics channels sign their titles: "楊丞琳 - 雨愛 歌詞 lyrics SMDlyrics"
    let squeezed: String = channel.split(js::is_space).collect();
    let signed = [channel.as_str(), &squeezed]
        .into_iter()
        .find_map(|name| (!name.is_empty()).then(|| cleaned.strip_suffix(name)?.strip_suffix(' ')).flatten())
        .map(|rest| format!("{rest} "));
    if let Some(rest) = signed.filter(|_| channel_noise_re().is_match(&channel)) {
        cleaned = js_regex!(r"[\s/|]+$").replace(&strip_trailing_noise(&rest), "").into_owned();
    }
    let song_ends = js_regex!(r"^[^|｜]*[(（][^()（）]*\b(?:official|mv|video|lyrics?)\b[^()（）]*[)）]\s*[|｜]", i).is_match(&raw_title);
    let readings = read_title(&cleaned, &channel, is_song_first(&raw_title), song_ends);

    let mut candidates = rank_readings(&readings, &raw_title, &channel);
    let best = candidates.first().cloned().unwrap_or_else(|| Reading { artist: channel.clone(), title: cleaned.clone() });
    candidates.truncate(MAX_CANDIDATES);
    let plain = |r: Reading| Reading { artist: js::text(&r.artist), title: js::text(&r.title) };
    let best = plain(best);
    Parsed { title: best.title, artist: best.artist, alternates: candidates.into_iter().map(plain).collect() }
}

/// Manually searched lyrics belong to the song that was playing when the user searched. They stay while that song
/// (or nothing: paused, tab closed) is detected, and are released as soon as a different song starts, so the
/// following songs are detected automatically again. Keys are `artist::title` identity keys; "" means nothing is
/// playing.
pub fn manual_lock_released(locked: &str, current: &str) -> bool {
    !current.is_empty() && current != locked
}

//! Reading the two kinds of files with word-by-word lyrics.

use crate::lyrics_service::regex;
use crate::types::{Line, Word};
use crate::util::{is_js_space, js_trim};
use regex::Regex;

const MAX_LINES: usize = 1000;

fn decode(text: &str) -> String {
    regex!(r"(?i)&(?:#([0-9]+)|#x([0-9a-f]+)|([0-9A-Za-z_]+));").replace_all(text, |m: &regex::Captures| {
        let code = |i: usize, radix| m.get(i).and_then(|d| u32::from_str_radix(d.as_str(), radix).ok()).and_then(char::from_u32);
        let known = match m.get(3).map(|n| n.as_str()) {
            Some("amp") => Some('&'),
            Some("lt") => Some('<'),
            Some("gt") => Some('>'),
            Some("quot") => Some('"'),
            Some("apos") => Some('\''),
            Some(_) => None,
            None => code(1, 10).or_else(|| code(2, 16)),
        };
        known.map_or_else(|| m[0].to_string(), String::from)
    }).into_owned()
}

/// "1:02:03.25", "02:03.25", "3.25" or "3.25s" in seconds, NaN when it is something else.
fn parse_clock(value: Option<&str>) -> f64 {
    let Some(value) = value.filter(|v| regex!(r"^(?:[0-9]+:){0,2}[0-9]+(?:\.[0-9]+)?s?$").is_match(v)) else { return f64::NAN };
    value.trim_end_matches('s').split(':').fold(0.0, |sum, part| sum * 60.0 + part.parse::<f64>().unwrap_or(f64::NAN))
}

fn attribute<'a>(tag: &'a str, pattern: &Regex) -> Option<&'a str> {
    pattern.captures(tag).and_then(|m| m.get(1)).map(|v| v.as_str())
}

fn begin_and_end(tag: &str) -> (f64, f64) {
    (parse_clock(attribute(tag, regex!(r#"\sbegin="([^"]*)""#))), parse_clock(attribute(tag, regex!(r#"\send="([^"]*)""#))))
}

/// Words without surrounding spaces at both ends of the line; no words when their times make no sense.
fn make_line(time: f64, end: f64, raw_text: &str, raw_words: Vec<Word>) -> Line {
    let mut words: Vec<Word> = raw_words.into_iter().filter(|w| !w.text.is_empty()).collect();
    if let Some(first) = words.first_mut() {
        first.text = first.text.trim_start_matches(is_js_space).into();
    }
    if let Some(last) = words.last_mut() {
        last.text = last.text.trim_end_matches(is_js_space).into();
    }
    words.retain(|w| !w.text.is_empty());
    let usable = !words.is_empty() && words.iter().all(|w| w.time.is_finite() && w.end >= w.time) && words.windows(2).all(|w| w[1].time >= w[0].time);
    let text = if words.is_empty() { js_trim(raw_text).into() } else { words.iter().map(|w| w.text.as_str()).collect() };
    let start = if usable { words[0].time } else { time };
    let end = if end >= start { end } else if usable { words[words.len() - 1].end } else { start + 3.0 };
    Line { time: start, end: Some(end), text, words: usable.then_some(words) }
}

fn sort_lines(mut lines: Vec<Line>) -> Vec<Line> {
    lines.retain(|l| l.time.is_finite() && !l.text.is_empty());
    lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    lines
}

/// TTML as written by AMLL and Unison. Translations, romanisation and background vocals are left out.
/// Anybody can submit these files: every step takes time in proportion to the length, whatever is in them.
pub fn parse_ttml(ttml: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let Some((complete, _)) = ttml.rsplit_once("</p>") else { return lines };
    for piece in complete.split("</p>") {
        let Some(from) = piece.rfind("<p ").max(piece.rfind("<p\n")) else { continue };
        let Some(to) = piece[from..].find('>').map(|at| from + at) else { continue };
        if lines.len() >= MAX_LINES {
            return Vec::new();
        }
        let (plain, words) = read_paragraph(&piece[to + 1..]);
        let (time, end) = begin_and_end(&piece[from + 2..to]);
        lines.push(make_line(time, end, &plain, words));
    }
    sort_lines(lines)
}

struct Span {
    is_aside: bool,
    is_base: bool,
    time: f64,
    end: f64,
}

fn read_paragraph(inner: &str) -> (String, Vec<Word>) {
    let mut words: Vec<Word> = Vec::new();
    let mut plain = String::new();
    let mut open: Vec<Span> = Vec::new(); // spans we are inside of
    let mut asides = 0; // how many of them are something else than the lyrics
    let mut untimed = usize::MAX; // the word that takes its time from how it is read
    for part in regex!(r"<(/?)span(?-u:\b)([^<>]*)>|<br(?-u:\b)[^<>]*(>)|</?[A-Za-z][^<>]*>|([^<]+)").captures_iter(inner) {
        if let Some(attrs) = part.get(2).map(|a| a.as_str()) {
            if !part[1].is_empty() {
                asides -= open.pop().is_some_and(|s| s.is_aside) as usize;
            } else if !attrs.ends_with('/') {
                let has_role = attribute(attrs, regex!(r#"\sttm:role="([^"]*)""#)).is_some_and(|r| !r.is_empty());
                let ruby = attribute(attrs, regex!(r#"\stts:ruby="([^"]*)""#)).unwrap_or("");
                let is_reading = !matches!(ruby, "" | "container" | "baseContainer" | "base");
                if has_role || ruby == "container" {
                    untimed = usize::MAX; // the readings that follow belong to something else
                }
                let is_aside = has_role || is_reading;
                let (mut time, mut end) = begin_and_end(attrs);
                if let Some(word) = words.get_mut(untimed).filter(|_| is_reading && end >= time) {
                    word.time = word.time.min(time); // that of the first reading, as it was unknown
                    word.end = end;
                }
                if let Some(around) = open.last().filter(|_| ruby == "base" && !(end >= time)) {
                    (time, end) = (around.time, around.end);
                }
                asides += is_aside as usize;
                open.push(Span { is_aside, is_base: ruby == "base", time, end });
            }
            continue;
        }
        let text = match (part.get(3), part.get(4)) {
            _ if asides > 0 => continue,
            (Some(_), _) => " ".to_string(), // the line goes on below
            (_, Some(chars)) => decode(chars.as_str()),
            _ => continue, // a tag that says nothing about the words
        };
        if js_trim(&text).is_empty() && text.contains('\n') {
            continue; // line breaks between the tags of a formatted file
        }
        plain += &text;
        match (open.last(), words.last_mut()) {
            (Some(span), _) if span.time.is_finite() && span.end.is_finite() => words.push(Word { time: span.time, end: span.end, text }),
            (Some(Span { is_base: true, time, end, .. }), _) => {
                untimed = words.len();
                words.push(Word { time: *time, end: *end, text });
            }
            (_, Some(last)) => last.text += &text,
            _ => {}
        }
    }
    (plain, words)
}

/// A YAML text on one line; `None` for notations LRCLIB does not write (blocks, escapes).
fn yaml_text(value: &str) -> Option<String> {
    if regex!(r"^'(?:[^']|'')*'$").is_match(value) {
        return Some(value[1..value.len() - 1].replace("''", "'"));
    }
    (!value.starts_with(['"', '\'', '|', '>', '&', '*', '!'])).then(|| value.to_string())
}

#[derive(Default)]
struct Entry {
    text: String,
    start: Option<f64>,
    end: Option<f64>,
    words: Vec<Entry>,
}

/// LRCLIB's `lyricsfile`.
/// ponytail: reads exactly the YAML that LRCLIB writes and refuses the file otherwise; take a YAML package if it varies.
pub fn parse_lyricsfile(yaml: &str) -> Vec<Line> {
    read_entries(yaml).map(entries_to_lines).unwrap_or_default()
}

fn read_entries(yaml: &str) -> Option<Vec<Entry>> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut in_lines = false;
    for row in yaml.split('\n').map(|r| r.strip_suffix('\r').unwrap_or(r)) {
        if row.starts_with(|c| !is_js_space(c)) && !row.starts_with("- ") {
            in_lines = row == "lines:";
            continue;
        }
        if !in_lines || js_trim(row).is_empty() {
            continue;
        }
        if let Some(item) = regex!(r"^(\s*)- text: ?(.*)$").captures(row) {
            let entry = Entry { text: yaml_text(&item[2])?, ..Entry::default() };
            if entries.len() > MAX_LINES {
                return None;
            }
            if item[1].is_empty() {
                entries.push(entry);
            } else {
                entries.last_mut()?.words.push(entry);
            }
        } else if let (Some(number), Some(line)) = (regex!(r"^(\s+)(start_ms|end_ms): ([0-9]+)$").captures(row), entries.last_mut()) {
            let target = if number[1].len() > 2 { line.words.last_mut()? } else { line };
            let sec = number[3].parse::<f64>().ok()? / 1000.0;
            *(if &number[2] == "start_ms" { &mut target.start } else { &mut target.end }) = Some(sec);
        } else if !regex!(r"^\s+words:").is_match(row) {
            return None;
        }
    }
    Some(entries)
}

fn entries_to_lines(entries: Vec<Entry>) -> Vec<Line> {
    let starts: Vec<Option<f64>> = entries.iter().map(|e| e.start).collect();
    sort_lines(entries.into_iter().enumerate().map(|(i, line)| {
        let start_of = |time: Option<f64>| time.unwrap_or(f64::NAN);
        let last_start = start_of(line.words.last().map_or(line.start, |w| w.start));
        let end = line.end.or(starts.get(i + 1).copied().flatten()).unwrap_or(last_start + 1.0);
        let word_starts: Vec<Option<f64>> = line.words.iter().map(|w| w.start).collect();
        let words = line.words.into_iter().enumerate().map(|(j, w)| {
            let time = start_of(w.start);
            let until = if end < time { time } else { end }; // not `max`, which would hide an unknown end
            Word { time, end: w.end.or(word_starts.get(j + 1).copied().flatten()).unwrap_or(until), text: w.text }
        }).collect();
        make_line(start_of(line.start), end, &line.text, words)
    }).collect())
}

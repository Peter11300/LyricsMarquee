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

/// Traditional (Taiwan) -> Simplified (`tw2s`).
pub fn to_simplified(text: &str) -> String {
    TS_PHRASES
        .pieces(&NORMALIZE.convert(text))
        .into_iter()
        .map(|(piece, _)| TS_ALL.convert(&TW_VARIANTS_BACK.convert(piece)))
        .collect()
}

//! Judging word-by-word lyrics and fitting them to the recording that is playing.

use crate::lyrics_service::{normalize_for_compare, regex};
use crate::types::{Line, Lyrics, Word};
use crate::util::first_chars;
use std::collections::HashMap;

const MIN_LINES: usize = 5;
const MAX_UNITS_PER_WORD: f64 = 1.5; // above this, only whole phrases are timed
const MIN_UNITS_PER_WORD: f64 = 0.5; // below this, a script whose words we cannot count
const MIN_WORD_LINES: f64 = 0.8;
const MAX_OVERRUN_SEC: f64 = 5.0;

/// Chinese and Japanese are sung by the character, everything else by the word. Scripts without spaces cannot be counted.
fn count_units(text: &str) -> usize {
    regex!(r"[\p{Han}\p{Hiragana}\p{Katakana}]|[\p{L}\p{M}\p{N}'’&&[^\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}\p{Lao}\p{Khmer}\p{Myanmar}]]+").find_iter(text).count()
}

/// Many files are labelled word-by-word although each "word" is half a sentence.
pub fn is_word_level(lines: &[Line]) -> bool {
    let timed: Vec<&Vec<Word>> = lines.iter().filter_map(|l| l.words.as_ref()).collect();
    if timed.len() < MIN_LINES || (timed.len() as f64) < lines.len() as f64 * MIN_WORD_LINES {
        return false;
    }
    let (count, units) = timed.iter().flat_map(|w| w.iter()).fold((0, 0), |(n, sum), w| (n + 1, sum + count_units(&w.text)));
    (MIN_UNITS_PER_WORD..=MAX_UNITS_PER_WORD).contains(&(units as f64 / count as f64))
}

const MAX_OFFSET_SEC: f64 = 60.0;
const SAME_OFFSET_SEC: f64 = 1.0;
const MIN_FITTING: f64 = 0.4;
const MAX_MISSES_IN_A_ROW: usize = 3; // single lines differ between any two sources, a whole verse does not
const IGNORED_OFFSET_SEC: f64 = 0.7; // line times are often this inaccurate themselves

/// How the line starts: sources cut the same lyrics into lines of different length.
fn line_start(text: &str) -> String {
    let norm = normalize_for_compare(text);
    first_chars(&norm, if norm.is_ascii() { 10 } else { 4 }).into()
}

/// How many `true` stand next to each other at most.
fn longest_run(flags: impl Iterator<Item = bool>) -> usize {
    flags.fold((0, 0), |(longest, run), flag| {
        let run = if flag { run + 1 } else { 0 };
        (longest.max(run), run)
    }).0
}

/// The offset most lines agree on, with their number. `votes` = (line, offset), sorted by offset.
fn most_common(votes: &[(usize, f64)], line_count: usize) -> Option<(usize, f64)> {
    let mut in_window = vec![0usize; line_count];
    let (mut to, mut distinct, mut best) = (0, 0, None::<(usize, f64)>);
    for from in 0..votes.len() {
        while to < votes.len() && votes[to].1 - votes[from].1 <= SAME_OFFSET_SEC {
            distinct += (in_window[votes[to].0] == 0) as usize;
            in_window[votes[to].0] += 1;
            to += 1;
        }
        if best.is_none_or(|(count, _)| distinct > count) {
            best = Some((distinct, votes[from + (to - from) / 2].1));
        }
        in_window[votes[from].0] -= 1;
        distinct -= (in_window[votes[from].0] == 0) as usize;
    }
    best
}

/// Seconds to add to `lines` so that they run together with `base`, `None` when they are not the same recording.
pub fn find_offset(lines: &[Line], base: &[Line]) -> Option<f64> {
    let mut starts: HashMap<String, Vec<f64>> = HashMap::new();
    for line in base {
        let key = line_start(&line.text);
        if !key.is_empty() {
            starts.entry(key).or_default().push(line.time);
        }
    }
    let times_of: Vec<&[f64]> = lines.iter().map(|l| starts.get(&line_start(&l.text)).map_or(&[][..], Vec::as_slice)).collect();
    // Every pair of equal lines votes for an offset; repeated choruses vote for wrong ones too, but never as often
    let mut votes: Vec<(usize, f64)> = lines.iter().enumerate().flat_map(|(i, line)| times_of[i].iter().map(move |time| (i, time - line.time)))
        .filter(|(_, diff)| diff.abs() <= MAX_OFFSET_SEC).collect();
    votes.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (count, offset) = most_common(&votes, lines.len())?;
    let sung: Vec<&Line> = base.iter().filter(|l| !l.text.is_empty() && !l.text.contains([':', '：'])).collect(); // "作詞：…" is not sung
    if (count as f64) < (lines.len().min(sung.len()) as f64 * MIN_FITTING).max(4.0) {
        return None;
    }

    // Another arrangement: some verse is at another time. Only a part of the song: some verse is missing.
    let elsewhere = lines.iter().zip(&times_of).filter(|(_, times)| !times.is_empty())
        .map(|(line, times)| !times.iter().any(|time| (time - line.time - offset).abs() <= 2.0 * SAME_OFFSET_SEC));
    let missing = sung.iter().map(|s| !lines.iter().any(|l| l.time + offset - 2.0 <= s.time && s.time <= l.end.unwrap_or(l.time) + offset + 2.0));
    (longest_run(elsewhere) <= MAX_MISSES_IN_A_ROW && longest_run(missing) <= MAX_MISSES_IN_A_ROW).then_some(offset)
}

fn shift_lines(lines: &[Line], sec: f64) -> Vec<Line> {
    lines.iter().map(|l| Line {
        time: l.time + sec,
        end: l.end.map(|e| e + sec),
        text: l.text.clone(),
        words: l.words.as_ref().map(|words| words.iter().map(|w| Word { time: w.time + sec, end: w.end + sec, text: w.text.clone() }).collect()),
    }).collect()
}

/// The words of `line` in its converted `text` of another length. Words that became one ("互联" + "网") stay together.
fn cut_like_before(line: &Line, words: &[Word], text: &str, convert: &dyn Fn(&str) -> String) -> Vec<Word> {
    let mut result = Vec::new();
    let mut start = 0; // where the next word begins in the converted text
    let mut from = 0; // the first word not in the result yet
    let mut read = 0;
    for (i, word) in words.iter().enumerate() {
        read += word.text.len();
        let before = convert(&line.text[..read]);
        if before.len() > start && before.clone() + &convert(&line.text[read..]) == text {
            result.push(Word { time: words[from].time, end: word.end, text: text[start..before.len()].into() });
            start = before.len();
            from = i + 1;
        }
    }
    result
}

/// Convert the script of a line as a whole (the right character depends on its neighbours) and cut it up again.
pub fn convert_line(line: &Line, convert: &dyn Fn(&str) -> String) -> Line {
    let text = convert(&line.text);
    let words = line.words.as_ref().map(|words| {
        if text.chars().count() != line.text.chars().count() {
            return cut_like_before(line, words, &text, convert);
        }
        let mut rest = text.chars();
        words.iter().map(|w| Word { text: rest.by_ref().take(w.text.chars().count()).collect(), ..w.clone() }).collect()
    });
    Line { text, words, ..line.clone() }
}

/// The lines as they fit the recording that is playing. `base` = line lyrics already known to be right.
pub fn fit_lines(lines: &[Line], base: Option<&Lyrics>, duration: Option<f64>) -> Option<Vec<Line>> {
    if !is_word_level(lines) {
        return None;
    }
    let Some(known) = base.filter(|b| b.has_synced()) else {
        let too_long = duration.is_some_and(|d| lines.last().is_some_and(|l| l.time > d + MAX_OVERRUN_SEC));
        return (!too_long).then(|| lines.to_vec());
    };
    let offset = find_offset(lines, &known.synced_lines)?;
    Some(if offset.abs() <= IGNORED_OFFSET_SEC { lines.to_vec() } else { shift_lines(lines, offset) })
}

/// What the user chose, with the words for the lines that say the same. All others stay as they are: a corrected line, or
/// one with a translation behind it.
pub fn with_words(chosen: &[Line], words: &[Line]) -> Vec<Line> {
    // Sources only differ in signs, such as ' and ’
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    chosen.iter().map(|line| {
        let own = letters(&line.text);
        let same = words.iter().filter(|w| w.words.is_some() && !own.is_empty() && (w.time - line.time).abs() <= 2.0 * SAME_OFFSET_SEC && letters(&w.text) == own);
        match same.min_by(|a, b| (a.time - line.time).abs().total_cmp(&(b.time - line.time).abs())) {
            Some(found) => Line { time: line.time, ..found.clone() },
            None => line.clone(),
        }
    }).collect()
}

const BREAK_SEC: f64 = 5.0;

/// Empty lines for the parts without singing, as line lyrics have them; the last line would stay on screen otherwise.
pub fn with_breaks(lines: Vec<Line>) -> Vec<Line> {
    let nexts: Vec<f64> = lines.iter().skip(1).map(|l| l.time).collect();
    lines.into_iter().enumerate().flat_map(|(i, line)| {
        let end = line.words.as_ref().and_then(|w| w.last()).map(|w| w.end).or(line.end).unwrap_or(line.time);
        let pause = nexts.get(i).filter(|next| *next - end > BREAK_SEC).map(|next| Line { time: end + 1.0, end: Some(*next), ..Line::default() });
        std::iter::once(line).chain(pause)
    }).collect()
}

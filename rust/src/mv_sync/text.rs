//! Comparing titles and lyric lines the way the JavaScript version did.

use crate::util::js_len;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// What `\s` means in JavaScript, for use inside a character class.
const JS_SPACE: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{JS_SPACE}]+")).expect("fixed pattern"));
static NOT_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"[{JS_SPACE}\p{{P}}\p{{S}}]+")).expect("fixed pattern"));

/// Runs of white space become one space, none at the ends.
pub(crate) fn collapse_spaces(text: &str) -> String {
    SPACES.replace_all(text, " ").trim_matches(' ').to_string()
}

pub(crate) fn normalize_for_match(text: &str) -> String {
    NOT_TEXT.replace_all(&text.to_lowercase(), "").into_owned()
}

/// Pairs of neighbouring UTF-16 units.
fn bigrams(text: &str) -> HashSet<(u16, u16)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    units.windows(2).map(|w| (w[0], w[1])).collect()
}

/// 0 (nothing in common) to 1 (the same title).
pub fn compute_title_overlap(candidate: &str, query: &str) -> f64 {
    let a = normalize_for_match(candidate);
    let b = normalize_for_match(query);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if a.contains(&b) || b.contains(&a) {
        let (x, y) = (js_len(&a), js_len(&b));
        return 0.7 + (x.min(y) as f64 / x.max(y) as f64) * 0.25;
    }
    // Character bigram similarity (works for CJK and English without splitting into words)
    let (sa, sb) = (bigrams(&a), bigrams(&b));
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    (2 * sa.intersection(&sb).count()) as f64 / (sa.len() + sb.len()) as f64
}

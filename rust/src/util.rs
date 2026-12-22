//! Small helpers that behave like their JavaScript counterparts, so numbers and cache names match the Electron version.

use sha1::{Digest, Sha1};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// `Math.round`: halves go up, also below zero.
pub fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

pub fn round_to(x: f64, digits: i32) -> f64 {
    let factor = 10f64.powi(digits);
    js_round(x * factor) / factor
}

pub fn sha1_hex(text: &str) -> String {
    Sha1::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Length as JavaScript counts it. Thresholds like "at least 4 long" were tuned with it.
pub fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// White space as JavaScript sees it (`\s` and `trim`).
pub fn is_js_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// The first `count` characters.
pub fn first_chars(text: &str, count: usize) -> &str {
    text.char_indices().nth(count).map_or(text, |(at, _)| &text[..at])
}

/// `application/x-www-form-urlencoded`, as `URLSearchParams` writes it.
pub fn query_string(params: &[(&str, &str)]) -> String {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    const SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'*').remove(b'-').remove(b'.').remove(b'_').remove(b' ');
    let encode = |s: &str| utf8_percent_encode(s, SET).to_string().replace(' ', "+");
    params.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

/// `encodeURIComponent`
pub fn encode_component(text: &str) -> String {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    const SET: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~')
        .remove(b'*').remove(b'\'').remove(b'(').remove(b')');
    utf8_percent_encode(text, SET).to_string()
}

/// "2026-12-22T08:15:30.000Z" from Unix milliseconds.
pub fn iso_time(ms: f64) -> String {
    let total = (ms / 1000.0).floor() as i64;
    let (days, sec) = (total.div_euclid(86400), total.rem_euclid(86400));
    // Days since 0000-03-01, in eras of 400 years (Howard Hinnant's civil_from_days)
    let z = days + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + (month <= 2) as i64;
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", sec / 3600, sec / 60 % 60, sec % 60, ms.rem_euclid(1000.0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_like_javascript() {
        assert_eq!([2.5, -2.5, -2.6, 0.49999999999999994, 3.2].map(js_round), [3.0, -2.0, -3.0, 0.0, 3.0]);
        assert_eq!(round_to(1.005, 2), 1.0);
        assert_eq!(round_to(-12.345, 1), -12.3);
    }

    #[test]
    fn writes_addresses_like_javascript() {
        assert_eq!(query_string(&[("q", "周杰倫 晴天 (Live) & more~*'")]), "q=%E5%91%A8%E6%9D%B0%E5%80%AB+%E6%99%B4%E5%A4%A9+%28Live%29+%26+more%7E*%27");
        assert_eq!(encode_component("a b/('!~*)晴"), "a%20b%2F('!~*)%E6%99%B4");
    }

    #[test]
    fn cache_names_match_the_electron_version() {
        assert_eq!(sha1_hex("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn writes_times() {
        for (ms, text) in [(0.0, "1970-01-01T00:00:00.000Z"), (951782400000.0, "2000-02-29T00:00:00.000Z"), (1798761599999.0, "2026-12-31T23:59:59.999Z"), (1709251200500.0, "2024-03-01T00:00:00.500Z")] {
            assert_eq!(iso_time(ms), text);
        }
    }
}

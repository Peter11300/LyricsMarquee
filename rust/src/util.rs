//! Small helpers that behave like their JavaScript counterparts, so numbers and cache names match the Electron version.

use sha1::{Digest, Sha1};
use std::sync::LazyLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// What the clock of the computer says, in Unix milliseconds. It can be set at any time, also back: only for what is
/// kept in files, and to understand the times other programs tell.
pub fn clock_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// For everything that waits or moves: Unix milliseconds as well, but once the program runs they only go on evenly.
pub fn now_ms() -> f64 {
    static START: LazyLock<(Instant, f64)> = LazyLock::new(|| (Instant::now(), clock_ms()));
    START.1 + START.0.elapsed().as_secs_f64() * 1000.0
}

/// Whether something was written down less than `max_age` ago. One from the future was written with a wrong clock.
pub fn is_fresh(written_at: f64, max_age: f64) -> bool {
    (0.0..max_age).contains(&(clock_ms() - written_at))
}

/// Turns the times a player tells, which are those of the clock, into ours. Each is only looked at once: when the clock
/// is set while a song plays, its lyrics must not jump or stop.
#[derive(Default)]
pub struct Told(Option<(f64, f64)>);

impl Told {
    pub fn own_time(&mut self, told: f64) -> f64 {
        self.convert(told, clock_ms(), now_ms())
    }
    fn convert(&mut self, told: f64, clock: f64, now: f64) -> f64 {
        let known = self.0.filter(|(last, _)| *last == told).map(|(_, own)| own);
        let own = known.unwrap_or_else(|| now - (clock - told).max(0.0));
        self.0 = Some((told, own));
        own
    }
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

/// Of a file, as it is written in lists of checksums.
pub fn sha256_of(file: &std::path::Path) -> std::io::Result<String> {
    let mut hash = sha2::Sha256::new();
    std::io::copy(&mut std::fs::File::open(file)?, &mut Hasher(&mut hash))?;
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

struct Hasher<'a>(&'a mut sha2::Sha256);

impl std::io::Write for Hasher<'_> {
    fn write(&mut self, piece: &[u8]) -> std::io::Result<usize> {
        self.0.update(piece);
        Ok(piece.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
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
    fn a_clock_that_is_set_moves_no_lyrics() {
        let mut told = Told::default();
        let (clock, now) = (1e12, 1e12 + 5.0);
        assert_eq!(told.convert(clock - 3000.0, clock, now), now - 3000.0, "reported three seconds ago");
        for set in [-3600e3, 3600e3] {
            assert_eq!(told.convert(clock - 3000.0, clock + 900.0 + set, now + 900.0), now - 3000.0, "the same report again");
        }
        let later = clock - 3600e3 + 10_000.0; // with the clock set back
        assert_eq!(told.convert(later, later + 500.0, now + 10_500.0), now + 10_000.0);
        assert_eq!(told.convert(later + 1e6, later, now), now, "from the future");
    }

    #[test]
    fn our_own_time_agrees_with_the_clock_and_never_goes_back() {
        assert!((now_ms() - clock_ms()).abs() < 1000.0);
        let times: Vec<f64> = (0..1000).map(|_| now_ms()).collect();
        assert!(times.windows(2).all(|t| t[0] <= t[1]));
        assert!(is_fresh(clock_ms() - 50.0, 100.0) && !is_fresh(clock_ms() - 150.0, 100.0) && !is_fresh(clock_ms() + 5000.0, 100.0));
    }

    /// Deadlines and movements go wrong when the clock is set, which no other test would notice.
    #[test]
    fn nothing_else_looks_at_the_clock_of_the_computer() {
        fn look(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if entry.is_dir() {
                    look(&entry, found);
                } else if std::fs::read_to_string(&entry).is_ok_and(|code| code.contains(concat!("System", "Time"))) {
                    found.push(entry.file_name().unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let mut found = vec![];
        look(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert_eq!(found, ["util.rs"]);
    }

    /// Everything else waits and moves by `now_ms`. Here only what is kept in files, and `now_ms` itself to begin with.
    #[test]
    fn the_clock_is_only_asked_where_it_has_to_be() {
        let asked = |file: &str| {
            let code = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file)).unwrap();
            code.split("mod tests {").next().unwrap().matches("clock_ms()").count()
        };
        assert_eq!(["app/updates.rs", "storage.rs", "word_lyrics/mod.rs"].map(asked), [1, 1, 4]);
        assert_eq!(asked("util.rs"), 4, "its definition, the start of now_ms, is_fresh and Told");
        for file in ["app/mod.rs", "overlay.rs", "lyrics_service.rs", "win/mod.rs", "win/bar.rs", "win/media.rs", "mac/mod.rs", "mac/bar.rs", "mac/media.rs"] {
            assert_eq!(asked(file), 0, "{file}");
        }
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

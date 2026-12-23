//! Simplified <-> Traditional gives the answers that were written down (see golden/mod.rs).

mod golden;

use lyrics_marquee::chinese::{to_simplified, to_traditional, to_traditional_chars};

const DIRECTIONS: [(&str, fn(&str) -> String); 3] =
    [("to_traditional", to_traditional), ("to_traditional_chars", to_traditional_chars), ("to_simplified", to_simplified)];

#[test]
fn converts_as_before() {
    const FILE: &str = "chinese_cases.json.gz";
    let (cases, differences) = golden::compare(&golden::load(FILE), 1, |c| DIRECTIONS.map(|(_, convert)| convert(c[0].as_str().unwrap()).into()).into());
    golden::settle(FILE, &cases, &differences);
}

#[test]
fn traditional_text_is_not_cut_in_the_middle_of_a_word() {
    assert_eq!(to_traditional("拋出去"), "拋出去"); // not 丟擲去
    assert_eq!(to_traditional("導出去"), "導出去"); // not 匯出去
}

#[test]
fn nothing_to_convert_is_returned_as_it_is() {
    for (name, convert) in DIRECTIONS {
        assert_eq!(convert(""), "", "{name}");
        assert_eq!(convert("Hello 123 ♪"), "Hello 123 ♪", "{name}");
    }
}

#[test]
fn a_long_row_of_description_characters_does_not_overflow() {
    let row = "⿰".repeat(5_000) + "发";
    assert!(to_traditional(&row).starts_with('⿰'));
}

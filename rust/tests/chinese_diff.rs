//! Simplified <-> Traditional against what chineseConversion.js answers (tools/gen_chinese_fixtures.js).

use std::io::Read;

use lyrics_marquee::chinese::{to_simplified, to_traditional, to_traditional_chars};

const DIRECTIONS: [(&str, fn(&str) -> String); 3] =
    [("to_traditional", to_traditional), ("to_traditional_chars", to_traditional_chars), ("to_simplified", to_simplified)];

fn compare(packed: &[u8]) {
    let mut text = String::new();
    flate2::read::GzDecoder::new(packed).read_to_string(&mut text).expect("gzip");
    let cases: Vec<[String; 4]> = serde_json::from_str(&text).expect("json");
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let differences: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = cases
            .chunks(cases.len().div_ceil(threads))
            .map(|chunk| {
                scope.spawn(move || {
                    let mut found = Vec::new();
                    for case in chunk {
                        for ((name, convert), theirs) in DIRECTIONS.iter().zip(&case[1..]) {
                            let ours = convert(&case[0]);
                            if ours != *theirs {
                                found.push(format!("{name}({:?})\n  rust {ours:?}\n  js   {theirs:?}", case[0]));
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    let shown = differences.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
    assert!(differences.is_empty(), "{} differences in {} texts:\n{shown}", differences.len(), cases.len());
}

#[test]
fn converts_like_the_javascript_version() {
    compare(include_bytes!("fixtures/chinese_cases.json.gz"));
}

#[test]
fn converts_every_dictionary_word_like_the_javascript_version() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/target/chinese_big.json.gz");
    match std::fs::read(path) {
        Ok(packed) => compare(&packed),
        Err(_) => eprintln!("SKIPPED: no {path}; write it with `node rust/tools/gen_chinese_fixtures.js`"),
    }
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

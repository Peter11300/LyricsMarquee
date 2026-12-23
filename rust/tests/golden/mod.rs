//! Answers that were right when they were written down, first by the JavaScript version (up to 2.0.0), for thousands of
//! made-up and real inputs. They notice every change of a rule, also the ones nobody meant.
//!
//! After a rule was changed on purpose, run the tests once with the environment variable BLESS set to 1. They fail and
//! tell every answer that is different now, and the file is written anew. Read them, take the variable away, run the tests
//! again, and commit the file together with the rule.

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::PathBuf;

fn path(name: &str) -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", name].iter().collect()
}

pub fn load(name: &str) -> Value {
    let packed = std::fs::read(path(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut text = String::new();
    GzDecoder::new(&packed[..]).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Numbers may be written 1 or 1.0, and serde_json may read the last digit differently.
pub fn is_same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-6,
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| is_same(a, b)),
        _ => a == b,
    }
}

/// Works out the answers to all cases, each a list of inputs followed by the answers from `first` on, and compares.
/// Returns how the cases should be, and what is different.
pub fn compare(cases: &Value, first: usize, answer: impl Fn(&[Value]) -> Vec<Value> + Sync) -> (Value, Vec<String>) {
    let cases = cases.as_array().unwrap();
    assert!(cases.len() >= 1000, "only {} cases", cases.len());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let checked: Vec<(Value, Vec<String>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = cases.chunks(cases.len().div_ceil(threads)).map(|chunk| {
            scope.spawn(|| chunk.iter().map(|case| {
                let (inputs, known) = case.as_array().unwrap().split_at(first);
                let ours = answer(inputs);
                assert_eq!(ours.len(), known.len());
                let differences = ours.iter().zip(known).enumerate().filter(|(_, (ours, known))| !is_same(ours, known));
                let differences = differences.map(|(i, (ours, known))| format!("answer {i} to {}\n   now  {ours}\n   file {known}", Value::from(inputs))).collect();
                (Value::from([inputs, &ours].concat()), differences)
            }).collect::<Vec<_>>())
        }).collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    let (cases, differences): (Vec<Value>, Vec<Vec<String>>) = checked.into_iter().unzip();
    (cases.into(), differences.concat())
}

/// `cases` is what the file should contain by now.
pub fn settle(name: &str, cases: &Value, differences: &[String]) {
    if differences.is_empty() {
        return;
    }
    if std::env::var("BLESS").is_ok_and(|v| v == "1") {
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        packed.write_all(cases.to_string().as_bytes()).unwrap();
        std::fs::write(path(name), packed.finish().unwrap()).unwrap();
        // Not a success: cargo shows nothing of that, and somebody has to read it
        panic!("{name}: {} answers are written anew\n{}", differences.len(), differences.join("\n"));
    } else {
        panic!("{name}: {} answers are different. When that was meant, see tests/golden/mod.rs\n{}", differences.len(), differences[..differences.len().min(5)].join("\n"));
    }
}

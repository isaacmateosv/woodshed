//! Helpers shared by the parity tests: where the golden files live, the WAV reader and a
//! JSON differ that names every disagreeing path.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use serde_json::Value;
use woodshed_core::types::Part;

pub fn testdata() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata")
}

pub fn golden_dir() -> PathBuf {
    testdata().join("golden")
}

pub fn load_golden(name: &str) -> String {
    std::fs::read_to_string(golden_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub fn part_name(p: Part) -> &'static str {
    match p {
        Part::Lead => "lead",
        Part::Rhythm => "rhythm",
        Part::Bass => "bass",
    }
}

pub const PARTS: [Part; 3] = [Part::Lead, Part::Rhythm, Part::Bass];

/// 16-bit mono PCM as the web engine reads it back (`q / 32768`).
pub fn read_wav_i16(path: &Path) -> (Vec<i16>, u32) {
    let mut r = hound::WavReader::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let spec = r.spec();
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.bits_per_sample, 16);
    (r.samples::<i16>().map(|s| s.unwrap()).collect(), spec.sample_rate)
}

pub fn read_wav(path: &Path) -> (Vec<f32>, u32) {
    let (q, sr) = read_wav_i16(path);
    (q.iter().map(|&s| s as f32 / 32768.0).collect(), sr)
}

/// Paths where two documents differ (numbers compared exactly as doubles; text must match).
pub fn diffs(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => diffs(p, q, &format!("{path}.{k}"), out),
                    (p, q) => out.push(format!(
                        "{path}.{k}: {} vs {}",
                        p.map_or("absent".into(), |v| v.to_string()),
                        q.map_or("absent".into(), |v| v.to_string())
                    )),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("{path}: length {} vs {}", x.len(), y.len()));
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diffs(p, q, &format!("{path}[{i}]"), out);
            }
        }
        (Value::Number(x), Value::Number(y)) => {
            if x.as_f64() != y.as_f64() {
                out.push(format!("{path}: {x} vs {y}"));
            }
        }
        _ => {
            if a != b {
                out.push(format!("{path}: {a} vs {b}"));
            }
        }
    }
}

pub fn assert_same(label: &str, ours: &Value, want: &Value) {
    let mut out = Vec::new();
    diffs(ours, want, "", &mut out);
    assert!(out.is_empty(), "{label}: {} differences\n  {}", out.len(), out.iter().take(40).cloned().collect::<Vec<_>>().join("\n  "));
}

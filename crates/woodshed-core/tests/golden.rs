//! Parity with the TypeScript engine: the web build rendered three synthetic example tracks
//! (`testdata/example-*.wav`, original material) and recorded its own transcriptions of them
//! (`testdata/golden/*.transcription.json`). The Rust port must hear the same music.
//!
//! The FFT and float summation order differ between the two builds, so times get a small
//! tolerance; pitches, articulations, chord names and counts must match exactly.

use std::path::PathBuf;

use woodshed_core::transcribe::{TranscribeInput, transcribe};
use woodshed_core::types::{Part, Settings, Transcription};

fn testdata() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata")
}

pub fn read_wav(path: &std::path::Path) -> (Vec<f32>, u32) {
    let mut r = hound::WavReader::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let spec = r.spec();
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.bits_per_sample, 16);
    let x = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
    (x, spec.sample_rate)
}

fn golden(part: Part) -> Transcription {
    let name = format!("{}.transcription.json", part_name(part));
    let text = std::fs::read_to_string(testdata().join("golden").join(name)).unwrap();
    serde_json::from_str(&text).expect("golden transcription parses")
}

fn part_name(p: Part) -> &'static str {
    match p {
        Part::Lead => "lead",
        Part::Rhythm => "rhythm",
        Part::Bass => "bass",
    }
}

fn run(part: Part) -> Transcription {
    let (x, sr) = read_wav(&testdata().join(format!("example-{}.wav", part_name(part))));
    assert_eq!(sr, 22050);
    let input = TranscribeInput {
        samples: &x,
        settings: Settings::for_part(part),
        title: format!("example-{}", part_name(part)),
        id: format!("golden-{}", part_name(part)),
        created: 0.0,
    };
    transcribe(&input, &mut |_, _| {})
}

/// Collects every disagreement so one run shows the whole picture.
fn compare(ours: &Transcription, want: &Transcription) -> Vec<String> {
    let mut bad = Vec::new();
    let mut check = |ok: bool, msg: String| {
        if !ok {
            bad.push(msg);
        }
    };
    check((ours.duration - want.duration).abs() < 1e-9, format!("duration {} vs {}", ours.duration, want.duration));
    check((ours.tuning_cents - want.tuning_cents).abs() <= 2.0, format!("tuning {} vs {}", ours.tuning_cents, want.tuning_cents));
    check((ours.grid.bpm - want.grid.bpm).abs() <= 0.3, format!("bpm {} vs {}", ours.grid.bpm, want.grid.bpm));
    check(ours.grid.downbeat == want.grid.downbeat, format!("downbeat {} vs {}", ours.grid.downbeat, want.grid.downbeat));
    check(ours.grid.beats.len() == want.grid.beats.len(), format!("beats {} vs {}", ours.grid.beats.len(), want.grid.beats.len()));
    for (i, (a, b)) in ours.grid.beats.iter().zip(&want.grid.beats).enumerate() {
        check((a - b).abs() <= 0.012, format!("beat {i}: {a:.4} vs {b:.4}"));
    }

    check(ours.notes.len() == want.notes.len(), format!("notes {} vs {}", ours.notes.len(), want.notes.len()));
    for (i, (a, b)) in ours.notes.iter().zip(&want.notes).enumerate() {
        let tag = format!("note {i} (t {:.3})", b.t);
        check(a.p == b.p, format!("{tag}: pitch {} vs {}", a.p, b.p));
        check((a.t - b.t).abs() <= 0.012, format!("{tag}: onset {:.4} vs {:.4}", a.t, b.t));
        check((a.d - b.d).abs() <= 0.03, format!("{tag}: duration {:.4} vs {:.4}", a.d, b.d));
        check(a.art == b.art, format!("{tag}: articulation {:?} vs {:?}", a.art, b.art));
        check((a.bent().unwrap_or(0.0) - b.bent().unwrap_or(0.0)).abs() <= 0.26, format!("{tag}: bend {:?} vs {:?}", a.bend, b.bend));
        check(a.release == b.release && a.prebend == b.prebend, format!("{tag}: release/prebend {}/{} vs {}/{}", a.release, a.prebend, b.release, b.prebend));
        check(a.slide_in == b.slide_in && a.slide_out == b.slide_out, format!("{tag}: slides {:?}/{:?} vs {:?}/{:?}", a.slide_in, a.slide_out, b.slide_in, b.slide_out));
        check(a.vib.is_some() == b.vib.is_some(), format!("{tag}: vibrato {:?} vs {:?}", a.vib, b.vib));
        check(a.dive.is_some() == b.dive.is_some() && a.harm == b.harm, format!("{tag}: dive/harmonic differ"));
    }

    let (oc, wc) = (ours.chords.as_deref().unwrap_or(&[]), want.chords.as_deref().unwrap_or(&[]));
    check(oc.len() == wc.len(), format!("chords {} vs {}", oc.len(), wc.len()));
    for (i, (a, b)) in oc.iter().zip(wc).enumerate() {
        check(a.root == b.root && a.q == b.q && a.bass == b.bass, format!("chord {i}: {}{:?}/{:?} vs {}{:?}/{:?}", a.root, a.q, a.bass, b.root, b.q, b.bass));
        check((a.t - b.t).abs() <= 0.03, format!("chord {i}: at {:.3} vs {:.3}", a.t, b.t));
    }

    match (&ours.contour, &want.contour) {
        (Some(a), Some(b)) => {
            check(a.data.len() == b.data.len(), format!("contour length {} vs {}", a.data.len(), b.data.len()));
            let off = a.data.iter().zip(&b.data).filter(|(x, y)| (**x - **y).abs() > 5).count();
            // a frame or two may flip voicing at a note edge
            check(off * 100 <= a.data.len(), format!("contour: {off} of {} frames differ by > 5 cents", a.data.len()));
        }
        (None, None) => {}
        _ => check(false, "contour presence differs".into()),
    }

    let (os, ws) = (ours.strums.as_deref().unwrap_or(&[]), want.strums.as_deref().unwrap_or(&[]));
    check(os.len() == ws.len(), format!("strums {} vs {}", os.len(), ws.len()));
    for (i, (a, b)) in os.iter().zip(ws).enumerate() {
        check((a.t - b.t).abs() <= 0.012, format!("strum {i}: {:.3} vs {:.3}", a.t, b.t));
        check((a.a - b.a).abs() <= 0.08, format!("strum {i}: accent {:.2} vs {:.2}", a.a, b.a));
    }
    bad
}

fn assert_parity(part: Part) {
    let ours = run(part);
    let want = golden(part);
    if let Some(dir) = std::env::var_os("WOODSHED_GOLDEN_DUMP") {
        let path = PathBuf::from(dir).join(format!("{}.rust.json", part_name(part)));
        std::fs::write(path, serde_json::to_string_pretty(&ours).unwrap()).unwrap();
    }
    let bad = compare(&ours, &want);
    let dev = |f: &dyn Fn(&woodshed_core::types::Note) -> f64| {
        ours.notes.iter().zip(&want.notes).map(|(a, b)| (f(a) - f(b)).abs()).fold(0.0f64, f64::max) * 1000.0
    };
    eprintln!(
        "{}: {} notes, {} chords, {} strums; worst onset {:.2} ms, worst duration {:.2} ms, bpm {} vs {}",
        part_name(part),
        ours.notes.len(),
        ours.chords.as_ref().map_or(0, |c| c.len()),
        ours.strums.as_ref().map_or(0, |s| s.len()),
        dev(&|n| n.t),
        dev(&|n| n.d),
        ours.grid.bpm,
        want.grid.bpm
    );
    assert!(bad.is_empty(), "{} parity: {} differences\n  {}", part_name(part), bad.len(), bad.join("\n  "));
    // informational: on Linux the port is value-for-value identical to the web engine; other
    // platforms' libm may move a value by an ulp, which the tolerances above absorb
    let a = serde_json::to_value(&ours).unwrap();
    let b: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(testdata().join("golden").join(format!("{}.transcription.json", part_name(part)))).unwrap()).unwrap();
    eprintln!("{}: {} JSON values differ from the web engine", part_name(part), leaf_diffs(&a, &b));
    // the JSON must round-trip through the web schema
    let json = serde_json::to_string(&ours).unwrap();
    let back: Transcription = serde_json::from_str(&json).unwrap();
    assert_eq!(back.notes.len(), ours.notes.len());
}

#[test]
fn lead_matches_the_web_engine() {
    assert_parity(Part::Lead);
}

#[test]
fn rhythm_matches_the_web_engine() {
    assert_parity(Part::Rhythm);
}

#[test]
fn bass_matches_the_web_engine() {
    assert_parity(Part::Bass);
}

fn leaf_diffs(a: &serde_json::Value, b: &serde_json::Value) -> usize {
    use serde_json::Value::*;
    match (a, b) {
        (Object(x), Object(y)) => {
            let keys: std::collections::BTreeSet<&std::string::String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().map(|k| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => leaf_diffs(p, q),
                _ => 1,
            }).sum()
        }
        (Array(x), Array(y)) => x.iter().zip(y).map(|(p, q)| leaf_diffs(p, q)).sum::<usize>() + x.len().abs_diff(y.len()),
        (Number(x), Number(y)) => usize::from(x.as_f64() != y.as_f64()),
        _ => usize::from(a != b),
    }
}

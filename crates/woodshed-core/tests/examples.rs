//! The built-in examples must be the same music in both builds: the composed transcriptions
//! match the web engine's exactly, and the synthesised audio matches the 16-bit WAVs it wrote.
//! The audio check quantises the Rust render the way `web/tools/golden.ts` did, so any slip in
//! the Karplus–Strong, strum or drum ports shows up as a sample mismatch.

mod common;

use common::{PARTS, assert_same, load_golden, part_name, read_wav_i16, testdata};
use woodshed_core::demo::{example_audio, example_transcription};
use woodshed_core::js::jround;

#[test]
fn example_transcriptions_match_the_web_engine() {
    for part in PARTS {
        let ours = serde_json::to_value(example_transcription(part)).unwrap();
        let want: serde_json::Value =
            serde_json::from_str(&load_golden(&format!("{}.example.transcription.json", part_name(part)))).unwrap();
        assert_same(&format!("{} example transcription", part_name(part)), &ours, &want);
    }
}

fn quantise(audio: &[f32]) -> Vec<i16> {
    let pk = audio.iter().fold(0f64, |m, &v| m.max((v as f64).abs()));
    let g = if pk > 0.0 { 0.89 / pk } else { 1.0 };
    audio.iter().map(|&v| jround(v as f64 * g * 32767.0).clamp(-32768.0, 32767.0) as i16).collect()
}

fn check_audio(part: usize) {
    let part = PARTS[part];
    let (want, sr) = read_wav_i16(&testdata().join(format!("example-{}.wav", part_name(part))));
    let ours = quantise(&example_audio(part, sr as f64));
    assert_eq!(ours.len(), want.len(), "{}: length", part_name(part));
    let mut off = 0usize;
    let mut worst = (0i32, 0usize);
    for (i, (a, b)) in ours.iter().zip(&want).enumerate() {
        let d = (*a as i32 - *b as i32).abs();
        if d > 0 {
            off += 1;
        }
        if d > worst.0 {
            worst = (d, i);
        }
    }
    eprintln!("{}: {} of {} samples differ, worst {} LSB at {}", part_name(part), off, want.len(), worst.0, worst.1);
    // libm and V8 may round sin/exp/tanh a last bit differently: that can flip a 16-bit
    // rounding now and then, and nothing more
    assert!(worst.0 <= 2, "{}: a sample is off by {} LSB at {}", part_name(part), worst.0, worst.1);
    assert!(off * 1000 <= want.len(), "{}: {off} samples differ", part_name(part));
}

#[test]
fn lead_example_audio_matches() {
    check_audio(0);
}

#[test]
fn rhythm_example_audio_matches() {
    check_audio(1);
}

#[test]
fn bass_example_audio_matches() {
    check_audio(2);
}

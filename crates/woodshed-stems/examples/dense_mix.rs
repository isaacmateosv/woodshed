//! Writes a dense test mix and its true stems (44.1 kHz WAV): fuzz rhythm guitars doubled,
//! a lead line on top, synth bass and loud drums. Used to compare separation models.
//!   cargo run -p woodshed-stems --release --example dense_mix -- OUT_DIR

use woodshed_core::demo::{demo_drums, demo_strums, example_transcription};
use woodshed_core::fretboard::tuning_by_id;
use woodshed_core::strumsynth::{StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::types::{Instrument, Part};

fn write(path: &std::path::Path, x: &[f32]) {
    let spec = hound::WavSpec { channels: 1, sample_rate: 44100, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    x.iter().for_each(|v| w.write_sample(*v).unwrap());
    w.finalize().unwrap();
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    std::fs::create_dir_all(&out).unwrap();
    let sr = 44100.0;
    let bass_tr = example_transcription(Part::Bass);
    let lead_tr = example_transcription(Part::Lead);
    let dur = bass_tr.duration;
    let chords = bass_tr.chords.clone().unwrap();
    let ro = RenderOptions {
        from: Some(0.0),
        to: Some(dur),
        instrument: Instrument::Bass,
        drive: 0.6,
        sustain_db: 20.0,
        ..RenderOptions::new(sr)
    };
    let bass = render_notes(&bass_tr.notes, &ro);
    // two fuzz guitars, one a hair late (a double-tracked wall)
    let so = StrumRenderOptions { to: Some(dur), drive: 2.5, ..StrumRenderOptions::new(sr) };
    let g1 = render_strums(&chords, &demo_strums(&chords), &tuning_by_id("std"), &so);
    let mut late = demo_strums(&chords);
    late.iter_mut().for_each(|s| s.t += 0.012);
    let g2 = render_strums(&chords, &late, &tuning_by_id("std"), &StrumRenderOptions { drive: 3.0, ..so.clone() });
    let lo = RenderOptions { from: Some(0.0), to: Some(dur), drive: 1.2, ..RenderOptions::new(sr) };
    let lead = render_notes(&lead_tr.notes, &lo);
    let drums = demo_drums(sr, dur, 0.4);
    let n = [bass.len(), g1.len(), g2.len(), drums.len()].into_iter().min().unwrap();
    let at = |x: &[f32], i: usize| x.get(i).copied().unwrap_or(0.0);
    let bass: Vec<f32> = (0..n).map(|i| 0.45 * at(&bass, i)).collect();
    let other: Vec<f32> = (0..n).map(|i| 0.35 * at(&g1, i) + 0.35 * at(&g2, i) + 0.3 * at(&lead, i)).collect();
    let drums: Vec<f32> = (0..n).map(|i| 0.9 * at(&drums, i)).collect();
    let mix: Vec<f32> = (0..n).map(|i| bass[i] + other[i] + drums[i]).collect();
    let pk = mix.iter().fold(0f32, |m, v| m.max(v.abs()));
    let g = 0.95 / pk;
    for (name, x) in [("mix", &mix), ("bass", &bass), ("other", &other), ("drums", &drums)] {
        write(&out.join(format!("{name}.wav")), &x.iter().map(|v| v * g).collect::<Vec<_>>());
    }
    println!("{:.1} s written to {}", n as f64 / sr, out.display());
}

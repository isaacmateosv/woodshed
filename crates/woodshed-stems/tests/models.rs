//! Tests that need the real model files. They are not in the repository (30 MB each, third-party),
//! so these run only when WOODSHED_MODELS points at a folder holding them:
//!
//!   WOODSHED_MODELS=/path/to/models cargo test -p woodshed-stems --release -- --nocapture
//!
//! `WOODSHED_ORT_REF` may also point at onnxruntime reference tensors (NAME.in.f32 / NAME.out.f32)
//! for a direct numerical comparison of the inference engines.

use std::path::PathBuf;

use woodshed_stems::{ModelStore, Separator, Stem, spec};

fn store() -> Option<ModelStore> {
    std::env::var_os("WOODSHED_MODELS").map(|d| ModelStore::new(PathBuf::from(d)))
}

fn read_f32(p: PathBuf) -> Vec<f32> {
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

#[test]
fn tract_matches_onnxruntime() {
    let (Some(store), Some(refdir)) = (store(), std::env::var_os("WOODSHED_ORT_REF")) else {
        eprintln!("skipped: set WOODSHED_MODELS and WOODSHED_ORT_REF");
        return;
    };
    let s = spec(Stem::Bass);
    let sep = Separator::new(s, &store.load(s).unwrap()).unwrap();
    let refdir = PathBuf::from(refdir);
    let x = read_f32(refdir.join("bass.in.f32"));
    let want = read_f32(refdir.join("bass.out.f32"));
    let t = std::time::Instant::now();
    let got = sep.infer(x).unwrap();
    eprintln!("tract: {:.2} s per chunk", t.elapsed().as_secs_f64());
    let num: f64 = want.iter().zip(&got).map(|(a, b)| ((a - b) as f64).powi(2)).sum();
    let den: f64 = want.iter().map(|a| (*a as f64).powi(2)).sum();
    let snr = 10.0 * (den / num.max(1e-30)).log10();
    eprintln!("tract vs onnxruntime: {snr:.1} dB");
    assert!(snr > 60.0, "engines disagree: {snr:.1} dB");
}

/// SDR of an estimate against the truth, in dB.
fn sdr(truth: &[f32], est: &[f32]) -> f64 {
    let num: f64 = truth.iter().map(|v| (*v as f64).powi(2)).sum();
    let den: f64 = truth.iter().zip(est).map(|(a, b)| ((a - b) as f64).powi(2)).sum();
    10.0 * (num / den.max(1e-30)).log10()
}

#[test]
fn separates_the_example_bass() {
    let Some(store) = store() else {
        eprintln!("skipped: set WOODSHED_MODELS");
        return;
    };
    use woodshed_core::demo::{demo_drums, demo_strums, example_transcription};
    use woodshed_core::fretboard::tuning_by_id;
    use woodshed_core::strumsynth::{StrumRenderOptions, render_strums};
    use woodshed_core::synth::{RenderOptions, render_notes};
    use woodshed_core::types::{Instrument, Part};
    let sr = woodshed_stems::MODEL_SR as f64;
    let tr = example_transcription(Part::Bass);
    let o = RenderOptions {
        from: Some(0.0),
        to: Some(tr.duration),
        instrument: Instrument::Bass,
        drive: 0.0,
        sustain_db: 20.0,
        ..RenderOptions::new(sr)
    };
    let bass: Vec<f32> = render_notes(&tr.notes, &o).iter().map(|v| v * 0.5).collect();
    let chords = tr.chords.clone().unwrap();
    let so = StrumRenderOptions { to: Some(tr.duration), ..StrumRenderOptions::new(sr) };
    let gtr = render_strums(&chords, &demo_strums(&chords), &tuning_by_id("std"), &so);
    let drums = demo_drums(sr, tr.duration, 0.4);
    let n = bass.len().min(gtr.len()).min(drums.len());
    let rest: Vec<f32> = (0..n).map(|i| 0.35 * gtr[i] + 0.4 * drums[i]).collect();
    let mix: Vec<f32> = (0..n).map(|i| bass[i] + rest[i]).collect();
    let s = spec(Stem::Bass);
    let sep = Separator::new(s, &store.load(s).unwrap()).unwrap();
    let t = std::time::Instant::now();
    let [l, _r] = sep.separate(&mix, &mix, false, &mut |k, of| eprintln!("chunk {k}/{of}")).unwrap();
    eprintln!("separated {:.1} s of audio in {:.1} s", n as f64 / sr, t.elapsed().as_secs_f64());
    let before = sdr(&bass[..n], &mix);
    let after = sdr(&bass[..n], &l);
    let backing = woodshed_stems::minus(&mix, &l);
    eprintln!("bass SDR: mix {before:.1} dB -> stem {after:.1} dB; backing SDR {:.1} dB", sdr(&rest, &backing));
    assert!(after > before + 3.0, "separation did not help: {before:.1} -> {after:.1} dB");
}

/// HTDemucs in Rust + onnxruntime against PyTorch's own `demucs.apply.apply_model` (shifts=0,
/// overlap 0.25). `WOODSHED_HT_REF` holds mix.wav and the reference stems as SOURCE.npy
/// ([2, n] float32), made with PyTorch from the official checkpoint.
#[test]
fn htdemucs_matches_pytorch() {
    let (Some(store), Some(refdir)) = (store(), std::env::var_os("WOODSHED_HT_REF")) else {
        eprintln!("skipped: set WOODSHED_MODELS (with htdemucs installed) and WOODSHED_HT_REF");
        return;
    };
    let refdir = PathBuf::from(refdir);
    let rt = woodshed_stems::runtime_for_host().expect("onnxruntime build for this platform");
    let lib = store.verified_runtime(rt).unwrap();
    // the reference was made with the four-stem model; set WOODSHED_HT_6S=1 for a six-stem one
    let asset = if std::env::var_os("WOODSHED_HT_6S").is_some() { &woodshed_stems::HTDEMUCS } else { &woodshed_stems::HTDEMUCS_4 };
    let model = store.load(asset).unwrap();
    let mut core = woodshed_stems::demucs::OrtCore::new(&lib, &model, 0).unwrap();
    let mut wav = hound::WavReader::open(refdir.join("mix.wav")).unwrap();
    let ch = wav.spec().channels as usize;
    let all: Vec<f32> = wav.samples::<f32>().map(|v| v.unwrap()).collect();
    let l: Vec<f32> = all.iter().step_by(ch).copied().collect();
    let r: Vec<f32> = all.iter().skip(ch - 1).step_by(ch).copied().collect();
    let stems = woodshed_stems::demucs::separate(&mut core, &l, &r, &mut |_, _| {}).unwrap();
    for (s, name) in stems.sources.iter().enumerate() {
        let b = std::fs::read(refdir.join(format!("{name}.npy"))).unwrap();
        let hl = u16::from_le_bytes([b[8], b[9]]) as usize;
        let want: Vec<f32> = b[10 + hl..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        let n = want.len() / 2;
        for (c, got) in stems.stems[s].iter().enumerate() {
            let w = &want[c * n..(c + 1) * n];
            let num: f64 = w.iter().zip(got).map(|(a, b)| ((a - b) as f64).powi(2)).sum();
            let den: f64 = w.iter().map(|a| (*a as f64).powi(2)).sum();
            let snr = 10.0 * (den / num.max(1e-30)).log10();
            eprintln!("{name} channel {c}: {snr:.1} dB");
            assert!(snr > 60.0, "{name} channel {c} differs from PyTorch: {snr:.1} dB");
        }
    }
}

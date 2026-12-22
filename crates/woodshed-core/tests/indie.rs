//! Garage-rock / indie stress tests (the Strokes setup, written here, no recordings): two
//! guitars panned apart, one strumming eighth-note chords, the other a single-note riff in the
//! same register, a bass pumping eighths, a steady 4/4.

use woodshed_core::fretboard::tuning_by_id;
use woodshed_core::song::song_key;
use woodshed_core::strumsynth::{StrumDir, StrumEvent, StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::theory::Quality;
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe};
use woodshed_core::types::{Chord, ChordQuality, Instrument, Note, Part, Settings, Transcription};

type Line = Vec<(f64, f64, i32)>;

fn render(line: &[(f64, f64, i32)], inst: Instrument, gain: f64, drive: f64, tag: &str) -> Vec<f32> {
    let notes: Vec<Note> = line.iter().enumerate().map(|(i, &(t, d, p))| Note::new(format!("{tag}{i}"), t, d, p)).collect();
    let o = RenderOptions {
        from: Some(0.0),
        to: Some(line.iter().map(|l| l.0 + l.1).fold(1.0, f64::max) + 0.5),
        instrument: inst,
        drive,
        sustain_db: 14.0,
        gain,
        ..RenderOptions::new(ANALYSIS_SR)
    };
    render_notes(&notes, &o)
}

fn mix(parts: &[(&[f32], f32)]) -> Vec<f32> {
    let n = parts.iter().map(|p| p.0.len()).max().unwrap_or(0);
    (0..n).map(|i| parts.iter().map(|(p, g)| p.get(i).copied().unwrap_or(0.0) * g).sum()).collect()
}

fn run(samples: &[f32], part: Part) -> Transcription {
    let input = TranscribeInput { samples, settings: Settings::for_part(part), title: "indie".into(), id: "indie".into(), created: 0.0 };
    transcribe(&input, &mut |_, _| {})
}

fn recall(reference: &[(f64, f64, i32)], got: &[Note], tol: f64) -> f64 {
    reference.iter().filter(|&&(t, _, p)| got.iter().any(|n| (n.t - t).abs() < tol && n.p == p)).count() as f64
        / reference.len().max(1) as f64
}

fn invented(reference: &[(f64, f64, i32)], got: &[Note], tol: f64) -> f64 {
    got.iter().filter(|n| !reference.iter().any(|&(t, _, p)| (n.t - t).abs() < tol && n.p == p)).count() as f64 / got.len().max(1) as f64
}

struct Band {
    chords: Vec<Chord>,
    riff: Line,
    bass: Line,
    strum_gtr: Vec<f32>,
    riff_gtr: Vec<f32>,
    bass_audio: Vec<f32>,
}

/// A major-key verse at 150 BPM: A – C♯m – F♯m – E (a bar each), strummed in straight eighths,
/// all downstrokes; the riff guitar answers in eighths around the 9th–14th fret; the bass pumps
/// the root in eighths.
fn band() -> Band {
    use ChordQuality::*;
    let q = 60.0 / 150.0;
    let e = q / 2.0;
    let spec = [(9, Maj), (1, Min), (6, Min), (4, Maj)];
    let chords: Vec<Chord> = (0..16)
        .map(|k| {
            let mut c = Chord::new(0.3 + k as f64 * 4.0 * q, 4.0 * q, spec[k % 4].0, spec[k % 4].1);
            c.conf = 1.0;
            c
        })
        .collect();
    let strums: Vec<StrumEvent> = chords
        .iter()
        .flat_map(|c| {
            (0..8).map(move |k| StrumEvent { t: c.t + k as f64 * e, dir: StrumDir::Down, acc: Some(if k % 2 == 0 { 0.8 } else { 0.6 }) })
        })
        .collect();
    let end = chords.last().map_or(1.0, |c| c.t + c.d) + 0.5;
    let strum_gtr = render_strums(
        &chords,
        &strums,
        &tuning_by_id("std"),
        &StrumRenderOptions { to: Some(end), ..StrumRenderOptions::new(ANALYSIS_SR) },
    );
    // the riff: an eight-note cell per chord, chord tones and passing notes, mostly stepwise
    let cells: [[i32; 8]; 4] = [
        [69, 71, 73, 76, 73, 71, 69, 68],
        [68, 69, 71, 73, 71, 69, 68, 64],
        [66, 68, 69, 73, 69, 68, 66, 64],
        [64, 66, 68, 71, 68, 66, 64, 68],
    ];
    let mut riff: Line = Vec::new();
    for (k, c) in chords.iter().enumerate() {
        for (j, &p) in cells[k % 4].iter().enumerate() {
            riff.push((c.t + j as f64 * e, e * 0.85, p));
        }
    }
    let riff_gtr = render(&riff, Instrument::Guitar, 0.5, 0.5, "r");
    let mut bass: Line = Vec::new();
    for c in &chords {
        let root = 28 + (c.root - 4).rem_euclid(12);
        for j in 0..8 {
            bass.push((c.t + j as f64 * e, e * 0.8, root));
        }
    }
    let bass_audio = render(&bass, Instrument::Bass, 0.5, 0.2, "b");
    Band { chords, riff, bass, strum_gtr, riff_gtr, bass_audio }
}

#[test]
fn the_strokes_setup() {
    let b = band();
    let full = mix(&[(&b.strum_gtr, 1.0), (&b.riff_gtr, 1.0), (&b.bass_audio, 1.0)]);
    // the riff guitar's side of the stereo picture: hard-panned, a little of the rest bleeding in
    let riff_side = mix(&[(&b.strum_gtr, 0.15), (&b.riff_gtr, 1.0), (&b.bass_audio, 0.5)]);
    let lead = run(&full, Part::Lead);
    let lead_side = run(&riff_side, Part::Lead);
    let rhythm = run(&full, Part::Rhythm);
    let bass = run(&full, Part::Bass);
    let (lr, li) = (recall(&b.riff, &lead.notes, 0.04), invented(&b.riff, &lead.notes, 0.04));
    let (sr, si) = (recall(&b.riff, &lead_side.notes, 0.04), invented(&b.riff, &lead_side.notes, 0.04));
    let br = recall(&b.bass, &bass.notes, 0.05);
    let got = rhythm.chords.clone().unwrap_or_default();
    let agree =
        b.chords.iter().filter(|c| got.iter().any(|g| (g.t - c.t).abs() < 0.3 && g.root == c.root)).count() as f64 / b.chords.len() as f64;
    let key = song_key(&[&rhythm, &bass, &lead]);
    eprintln!(
        "riff from the mix: found {:.0}%, made up {:.0}% ({} notes, harmony {:?})",
        lr * 100.0,
        li * 100.0,
        lead.notes.len(),
        lead.harmony.as_ref().map(|h| h.len())
    );
    eprintln!("riff from its own side: found {:.0}%, made up {:.0}%", sr * 100.0, si * 100.0);
    eprintln!(
        "bass: found {:.0}%; chords: {:.0}% of bars; grid {:.1} BPM {}/4; key {:?}",
        br * 100.0,
        agree * 100.0,
        rhythm.grid.bpm,
        rhythm.grid.beats_per_bar,
        key
    );
    let k = key.expect("a key");
    assert_eq!((k.tonic, k.quality), (9, Quality::Major));
    assert!(agree >= 0.9, "chords {:.0}%", agree * 100.0);
    assert!(br >= 0.7, "bass from the mix found {:.0}%", br * 100.0);
    assert!(lead.harmony.is_none(), "a riff over chords is not a twin-guitar harmony");
}

/// The two sides of the Strokes setup: strumming guitar left, riff guitar right, bass and a
/// little of each guitar in both.
fn sides(b: &Band) -> (Vec<f32>, Vec<f32>) {
    let l = mix(&[(&b.strum_gtr, 1.0), (&b.riff_gtr, 0.12), (&b.bass_audio, 0.7)]);
    let r = mix(&[(&b.strum_gtr, 0.12), (&b.riff_gtr, 1.0), (&b.bass_audio, 0.7)]);
    (l, r)
}

#[test]
fn guitars_panned_apart_are_heard_one_side_at_a_time() {
    use woodshed_core::stereo::{PANNED, different_parts, side_share};
    let b = band();
    let (l, r) = sides(&b);
    if let Some(dir) = std::env::var_os("WOODSHED_PROG_DUMP") {
        // a stereo file to open in the app
        let spec =
            hound::WavSpec { channels: 2, sample_rate: ANALYSIS_SR as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(std::path::Path::new(&dir).join("panned.wav"), spec).expect("writes");
        let peak = l.iter().chain(r.iter()).fold(1e-9f32, |m, v| m.max(v.abs()));
        for i in 0..l.len().min(r.len()) {
            w.write_sample((l[i] / peak * 0.8 * 32767.0) as i16).expect("writes");
            w.write_sample((r[i] / peak * 0.8 * 32767.0) as i16).expect("writes");
        }
        w.finalize().expect("writes");
    }
    let share = side_share(&l, &r, ANALYSIS_SR);
    let (tl, tr) = (run(&l, Part::Lead), run(&r, Part::Lead));
    let (rl, rr) = (recall(&b.riff, &tl.notes, 0.04), recall(&b.riff, &tr.notes, 0.04));
    eprintln!(
        "side share {share:.2}; riff found on the left {:.0}%, on the right {:.0}% (made up {:.0}%)",
        rl * 100.0,
        rr * 100.0,
        invented(&b.riff, &tr.notes, 0.04) * 100.0
    );
    assert!(share > PANNED, "side share {share:.2}");
    assert!(different_parts(&tl.notes, &tr.notes), "the two sides play different parts");
    assert!(rr >= 0.85, "the riff from its own side: {:.0}%", rr * 100.0);
    assert!(invented(&b.riff, &tr.notes, 0.04) <= 0.15);
}

#[test]
fn a_centred_or_double_tracked_guitar_is_one_part() {
    use woodshed_core::stereo::{different_parts, side_share};
    let b = band();
    let centred = mix(&[(&b.strum_gtr, 1.0), (&b.riff_gtr, 1.0), (&b.bass_audio, 1.0)]);
    let share = side_share(&centred, &centred, ANALYSIS_SR);
    assert!(share < 0.01, "a mono mix: side share {share:.2}");
    // the riff played twice, once per side, a hair apart in time and level: one part
    let late: Vec<f32> = std::iter::repeat_n(0.0f32, (0.012 * ANALYSIS_SR) as usize).chain(b.riff_gtr.iter().copied()).collect();
    let l = mix(&[(&b.riff_gtr, 1.0), (&b.strum_gtr, 0.5), (&b.bass_audio, 0.7)]);
    let r = mix(&[(&late, 0.9), (&b.strum_gtr, 0.5), (&b.bass_audio, 0.7)]);
    let (tl, tr) = (run(&l, Part::Lead), run(&r, Part::Lead));
    eprintln!("double-tracked: side share {:.2}", side_share(&l, &r, ANALYSIS_SR));
    assert!(!different_parts(&tl.notes, &tr.notes), "a double-tracked riff is one part");
}

#[test]
#[ignore]
fn probe_bass() {
    let b = band();
    for (name, x) in [("alone", b.bass_audio.clone()), ("mix", mix(&[(&b.strum_gtr, 1.0), (&b.riff_gtr, 1.0), (&b.bass_audio, 1.0)]))] {
        let tr = run(&x, Part::Bass);
        eprintln!(
            "{name}: {} notes for {}; first {:?}",
            tr.notes.len(),
            b.bass.len(),
            tr.notes.iter().take(12).map(|n| (format!("{:.2}", n.t), format!("{:.2}", n.d), n.p, n.trem)).collect::<Vec<_>>()
        );
        eprintln!(
            "   long notes {:?}",
            tr.notes.iter().filter(|n| n.d > 0.3).map(|n| (format!("{:.2}", n.t), format!("{:.2}", n.d), n.p)).collect::<Vec<_>>()
        );
        eprintln!("   truth {:?}", b.bass.iter().take(12).map(|n| (format!("{:.2}", n.0), n.2)).collect::<Vec<_>>());
    }
}

#[test]
#[ignore]
fn probe_bass_envelope() {
    let e = 0.2;
    for p in [33, 30, 37, 45] {
        let line: Line = (0..8).map(|j| (0.3 + j as f64 * e, e * 0.8, p)).collect();
        let x = render(&line, Instrument::Bass, 0.5, 0.2, "x");
        // RMS in 10 ms frames over the second and third notes
        let fr = (0.01 * ANALYSIS_SR) as usize;
        let from = (0.45 * ANALYSIS_SR) as usize;
        let env: Vec<String> = (0..30)
            .map(|k| {
                let s = &x[from + k * fr..from + (k + 1) * fr];
                let r = (s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / s.len() as f64).sqrt();
                format!("{:.0}", 20.0 * r.max(1e-9).log10())
            })
            .collect();
        eprintln!("{p}: {}", env.join(" "));
    }
}

#[test]
#[ignore]
fn probe_example_bass() {
    use woodshed_core::demo::example_transcription;
    let truth: Line = example_transcription(Part::Bass).notes.iter().map(|n| (n.t, n.d, n.p)).collect();
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/example-bass.wav");
    let mut r = hound::WavReader::open(&path).unwrap();
    let x: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
    let now = run(&x, Part::Bass);
    let gold: Transcription =
        serde_json::from_str(&std::fs::read_to_string(path.with_file_name("golden/bass.transcription.json")).unwrap()).unwrap();
    for (name, tr) in [("before", &gold), ("now", &now)] {
        eprintln!(
            "{name}: {} notes for {}, found {:.0}%, made up {:.0}%",
            tr.notes.len(),
            truth.len(),
            recall(&truth, &tr.notes, 0.05) * 100.0,
            invented(&truth, &tr.notes, 0.05) * 100.0
        );
    }
}

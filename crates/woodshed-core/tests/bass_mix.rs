//! A bass line read from a full mix must not turn into the guitar solo when the bass drops out.
//!
//! The mix: eight bars of a bass line under a quiet guitar, then the bass stops and the guitar
//! plays a solo on its own (a common arrangement, and what broke on a real record). The bass
//! part must find the bass notes and stay quiet through the solo.

use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::transcribe::{ANALYSIS_SR, MIX_BASS_TOP, TranscribeInput, transcribe};
use woodshed_core::types::{Instrument, Note, Part, Settings};

fn line(notes: &[(f64, f64, i32)]) -> Vec<Note> {
    notes.iter().enumerate().map(|(i, &(t, d, p))| Note::new(format!("n{i}"), t, d, p)).collect()
}

fn render(notes: &[Note], bass: bool, to: f64, gain: f64) -> Vec<f32> {
    let o = RenderOptions {
        from: Some(0.0),
        to: Some(to),
        instrument: if bass { Instrument::Bass } else { Instrument::Guitar },
        drive: if bass { 0.0 } else { 0.5 },
        sustain_db: if bass { 20.0 } else { 14.0 },
        gain,
        ..RenderOptions::new(ANALYSIS_SR)
    };
    render_notes(notes, &o)
}

#[test]
fn a_bass_line_from_a_mix_stays_silent_through_a_guitar_solo_without_bass() {
    let total = 16.0;
    // E minor bass, eighth notes at 120 BPM, for 8 s: E1 E1 G1 A1 | B1 B1 A1 G1 ...
    let pattern = [28, 28, 31, 33, 35, 35, 33, 31];
    let bass: Vec<(f64, f64, i32)> = (0..32).map(|k| (k as f64 * 0.25, 0.22, pattern[k % 8])).collect();
    // the guitar: quiet chord tones under the bass, then a loud solo from 8 s, up to D5
    let comp: Vec<(f64, f64, i32)> = (0..8).map(|k| (k as f64, 0.9, 64 + (k % 2) * 3)).collect();
    let solo_pitches = [64, 67, 69, 71, 74, 72, 71, 69, 67, 64, 62, 64, 67, 69, 71, 69];
    let solo: Vec<(f64, f64, i32)> = solo_pitches.iter().enumerate().map(|(k, &p)| (8.2 + k as f64 * 0.45, 0.4, p)).collect();

    let b = render(&line(&bass), true, total, 0.7);
    let g1 = render(&line(&comp), false, total, 0.12);
    let g2 = render(&line(&solo), false, total, 0.6);
    let n = b.len().min(g1.len()).min(g2.len());
    let mix: Vec<f32> = (0..n).map(|i| b[i] + g1[i] + g2[i]).collect();

    let input =
        TranscribeInput { samples: &mix, settings: Settings::for_part(Part::Bass), title: "mix".into(), id: "mix".into(), created: 0.0 };
    let tr = transcribe(&input, &mut |_, _| {});

    let in_solo: Vec<&Note> = tr.notes.iter().filter(|n| n.t > 8.3).collect();
    assert!(in_solo.len() <= 1, "the solo leaked into the bass line: {:?}", in_solo.iter().map(|n| (n.t, n.p)).collect::<Vec<_>>());
    assert!(tr.notes.iter().all(|n| (n.p as f64) <= MIX_BASS_TOP), "no bass note above C4 from a mix");

    // the bass itself: most of its notes are found, with the right pitch class
    let found = bass.iter().filter(|&&(t, _, p)| tr.notes.iter().any(|n| (n.t - t).abs() < 0.06 && (n.p - p).rem_euclid(12) == 0)).count();
    assert!(found * 10 >= bass.len() * 7, "only {found} of {} bass notes found", bass.len());
}

#[test]
fn a_stem_keeps_the_whole_bass_range() {
    // a bass solo up to G4 (fret 24 on the G string) is real on a stem
    let notes: Vec<(f64, f64, i32)> =
        [55, 60, 62, 64, 67, 64, 62, 60].iter().enumerate().map(|(k, &p)| (0.3 + k as f64 * 0.4, 0.35, p)).collect();
    let x = render(&line(&notes), true, 4.0, 0.7);
    let settings = Settings { stem: true, ..Settings::for_part(Part::Bass) };
    let tr = transcribe(&TranscribeInput { samples: &x, settings, title: "stem".into(), id: "stem".into(), created: 0.0 }, &mut |_, _| {});
    let high = tr.notes.iter().filter(|n| n.p > 60).count();
    assert!(high >= 2, "the high notes of a bass solo are kept on a stem: {:?}", tr.notes.iter().map(|n| n.p).collect::<Vec<_>>());
}

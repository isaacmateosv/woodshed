//! Twin guitars: two leads in parallel thirds or sixths (the Iron Maiden sound) must come out as
//! two lines, Guitar 1 on top and Guitar 2 below; one guitar alone must not grow a second line.

use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe};
use woodshed_core::types::{Instrument, Note, Part, Settings, Transcription};

/// E natural minor, two octaves up from E4
const SCALE: [i32; 15] = [64, 66, 67, 69, 71, 72, 74, 76, 78, 79, 81, 83, 84, 86, 88];

fn render(line: &[(f64, f64, i32)], gain: f64, pan_seed: u64) -> Vec<f32> {
    let notes: Vec<Note> = line.iter().enumerate().map(|(i, &(t, d, p))| Note::new(format!("n{pan_seed}-{i}"), t, d, p)).collect();
    let o = RenderOptions {
        from: Some(0.0),
        to: Some(line.last().map_or(1.0, |l| l.0 + l.1 + 0.5)),
        instrument: Instrument::Guitar,
        drive: 0.6,
        sustain_db: 14.0,
        gain,
        ..RenderOptions::new(ANALYSIS_SR)
    };
    render_notes(&notes, &o)
}

/// A gallop-flavoured melody on scale degrees, eighth notes at 140 BPM, with a breath between
/// four-bar phrases.
fn melody() -> Vec<(f64, f64, usize)> {
    let degrees = [7, 6, 5, 4, 5, 6, 7, 9, 8, 7, 6, 5, 4, 3, 4, 5, 7, 7, 6, 5, 4, 5, 6, 4];
    let step = 60.0 / 140.0 / 2.0;
    degrees.iter().enumerate().map(|(k, &d)| (0.3 + k as f64 * step + if k >= 12 { 0.7 } else { 0.0 }, step * 0.9, d)).collect()
}

fn transcribe_mix(mix: &[f32]) -> Transcription {
    let input =
        TranscribeInput { samples: mix, settings: Settings::for_part(Part::Lead), title: "twin".into(), id: "twin".into(), created: 0.0 };
    transcribe(&input, &mut |_, _| {})
}

fn mix_of(a: &[f32], b: &[f32]) -> Vec<f32> {
    (0..a.len().max(b.len())).map(|i| a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)).collect()
}

/// Share of the reference line's notes found (onset within 60 ms, exact pitch) in `got`.
fn found(reference: &[(f64, f64, i32)], got: &[Note]) -> f64 {
    let hit = reference.iter().filter(|&&(t, _, p)| got.iter().any(|n| (n.t - t).abs() < 0.06 && n.p == p)).count();
    hit as f64 / reference.len() as f64
}

fn twin(interval_degrees: usize, lower_gain: f64) -> (Vec<(f64, f64, i32)>, Vec<(f64, f64, i32)>, Transcription) {
    let m = melody();
    // keep both lines inside the scale table: shift the melody up for wide intervals
    let up = interval_degrees.saturating_sub(3);
    let upper: Vec<(f64, f64, i32)> = m.iter().map(|&(t, d, k)| (t, d, SCALE[k + up])).collect();
    let lower: Vec<(f64, f64, i32)> = m.iter().map(|&(t, d, k)| (t, d, SCALE[k + up - interval_degrees])).collect();
    let mix = mix_of(&render(&upper, 0.5, 1), &render(&lower, 0.5 * lower_gain, 2));
    let tr = transcribe_mix(&mix);
    (upper, lower, tr)
}

#[test]
fn twin_leads_in_thirds_become_two_lines() {
    let (upper, lower, tr) = twin(2, 1.0);
    let h = tr.harmony.as_deref().unwrap_or(&[]);
    let (fu, fl) = (found(&upper, &tr.notes), found(&lower, h));
    eprintln!("thirds: upper {:.0}% lower {:.0}% ({} lead, {} harmony notes)", fu * 100.0, fl * 100.0, tr.notes.len(), h.len());
    assert!(fu >= 0.75, "Guitar 1 (upper) found {:.0}%", fu * 100.0);
    assert!(fl >= 0.75, "Guitar 2 (lower) found {:.0}%", fl * 100.0);
}

#[test]
fn a_quieter_second_guitar_is_still_heard() {
    let (_, lower, tr) = twin(2, 0.6);
    let fl = found(&lower, tr.harmony.as_deref().unwrap_or(&[]));
    eprintln!("quieter harmony: lower {:.0}%", fl * 100.0);
    assert!(fl >= 0.6, "Guitar 2 found {:.0}%", fl * 100.0);
}

#[test]
fn twin_leads_in_sixths_become_two_lines() {
    let (upper, lower, tr) = twin(5, 1.0);
    let h = tr.harmony.as_deref().unwrap_or(&[]);
    let (fu, fl) = (found(&upper, &tr.notes), found(&lower, h));
    eprintln!("sixths: upper {:.0}% lower {:.0}%", fu * 100.0, fl * 100.0);
    assert!(fu >= 0.7 && fl >= 0.7, "upper {:.0}% lower {:.0}%", fu * 100.0, fl * 100.0);
}

#[test]
fn one_guitar_alone_has_no_harmony() {
    let m = melody();
    let line: Vec<(f64, f64, i32)> = m.iter().map(|&(t, d, k)| (t, d, SCALE[k])).collect();
    let tr = transcribe_mix(&render(&line, 0.6, 3));
    let h = tr.harmony.unwrap_or_default();
    assert!(h.is_empty(), "a single guitar grew a harmony of {} notes", h.len());
    assert!(found(&line, &tr.notes) >= 0.8);
}

#[test]
fn ringing_arpeggios_are_not_a_second_guitar() {
    // one guitar, chord tones let ring over each other (thirds apart, the trap): Em, C, G, D
    let chords = [[64, 67, 71, 76], [60, 64, 67, 72], [67, 71, 74, 79], [62, 66, 69, 74]];
    let mut line = Vec::new();
    for (c, ch) in chords.iter().enumerate() {
        for (k, &p) in ch.iter().chain(ch.iter().rev().skip(1)).enumerate() {
            line.push((0.3 + c as f64 * 1.75 + k as f64 * 0.25, 1.0, p));
        }
    }
    let tr = transcribe_mix(&render(&line, 0.6, 4));
    let h = tr.harmony.unwrap_or_default();
    assert!(h.len() * 4 <= line.len(), "ringing arpeggios read as a second guitar: {} of {} notes", h.len(), line.len());
}

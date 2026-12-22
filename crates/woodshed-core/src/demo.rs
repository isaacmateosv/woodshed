//! Built-in examples, one per part: original material written for this app (no song is quoted).
//! Their lessons come straight from the written notes; their audio is synthesised so playback,
//! slow-down, scoring and the analysis itself can be tried before using a real track. They are
//! also the engine's synthetic ground truth.

use crate::fretboard::tuning_by_id;
use crate::js::{fixed, jround};
use crate::strumsynth::{StrumDir, StrumEvent, StrumRenderOptions, render_strums};
use crate::synth::{Lcg, RenderOptions, render_notes};
use crate::types::{
    Articulation, BeatGrid, Chord, ChordQuality, Instrument, Note, Part, Settings, StrumHit, Transcription, VibKind, Vibrato,
};

pub const DEMO_BPM: f64 = 100.0;
const B: f64 = 60.0 / DEMO_BPM;
const STD: [i32; 6] = [40, 45, 50, 55, 59, 64];
const OFF: f64 = 0.4;

#[derive(Clone, Copy)]
enum Extra {
    None,
    Bend { bend: f64, prebend: bool, release: bool },
    Vib { rate: f64, depth: f64 },
    Dive(f64),
}

struct Spec {
    beat: f64,
    beats: f64,
    string: usize,
    fret: i32,
    art: Articulation,
    extra: Extra,
}

fn spec() -> Vec<Spec> {
    use Articulation::*;
    let s = |beat: f64, beats: f64, string: usize, fret: i32| Spec { beat, beats, string, fret, art: Pick, extra: Extra::None };
    let sa =
        |beat: f64, beats: f64, string: usize, fret: i32, art: Articulation| Spec { beat, beats, string, fret, art, extra: Extra::None };
    let sx =
        |beat: f64, beats: f64, string: usize, fret: i32, art: Articulation, extra: Extra| Spec { beat, beats, string, fret, art, extra };
    let vib = |rate: f64, depth: f64| Extra::Vib { rate, depth };
    let mut v = vec![
        // phrase 1, "the cry": bend ♭7 to the root, then a box-1 answer
        sx(0.0, 1.4, 4, 8, Pick, Extra::Bend { bend: 2.0, prebend: false, release: true }),
        s(1.5, 0.5, 4, 5),
        s(2.0, 0.25, 5, 5),
        sa(2.25, 0.25, 5, 8, Hammer),
        sa(2.5, 0.25, 5, 5, Pull),
        s(2.75, 0.25, 4, 8),
        sx(3.0, 0.9, 4, 5, Pick, vib(5.5, 0.5)),
        // phrase 2, a falling triplet sequence (3-note groups stepping down the scale)
        s(4.0, 1.0 / 3.0, 5, 8),
        s(4.0 + 1.0 / 3.0, 1.0 / 3.0, 5, 5),
        s(4.0 + 2.0 / 3.0, 1.0 / 3.0, 4, 8),
        s(5.0, 1.0 / 3.0, 5, 5),
        s(5.0 + 1.0 / 3.0, 1.0 / 3.0, 4, 8),
        s(5.0 + 2.0 / 3.0, 1.0 / 3.0, 4, 5),
        s(6.0, 1.0 / 3.0, 4, 8),
        s(6.0 + 1.0 / 3.0, 1.0 / 3.0, 4, 5),
        s(6.0 + 2.0 / 3.0, 1.0 / 3.0, 3, 7),
        s(7.0, 1.0 / 3.0, 4, 5),
        s(7.0 + 1.0 / 3.0, 1.0 / 3.0, 3, 7),
        s(7.0 + 2.0 / 3.0, 1.0 / 3.0, 3, 5),
        sx(8.0, 1.3, 3, 2, Pick, vib(5.5, 0.45)),
        // phrase 3, slide into the 5th, then a tapped triplet figure
        s(9.5, 0.5, 3, 7),
        sx(10.0, 0.95, 3, 9, Slide, vib(6.0, 0.4)),
    ];
    for k in 0..4 {
        let k = k as f64;
        v.push(sa(11.0 + k / 2.0, 1.0 / 6.0, 5, 12, Tap));
        v.push(sa(11.0 + k / 2.0 + 1.0 / 6.0, 1.0 / 6.0, 5, 5, Pull));
        v.push(sa(11.0 + k / 2.0 + 2.0 / 6.0, 1.0 / 6.0, 5, 8, Hammer));
    }
    v.extend([
        sx(13.0, 1.6, 5, 5, Pull, vib(5.0, 0.7)),
        // phrase 4, pre-bend release, walk down, dive to finish
        sx(16.0, 0.9, 3, 7, Pick, Extra::Bend { bend: 2.0, prebend: true, release: true }),
        s(17.0, 0.5, 3, 5),
        s(17.5, 0.5, 2, 7),
        s(18.0, 0.25, 2, 5),
        sa(18.25, 0.25, 2, 7, Hammer),
        sx(18.5, 2.2, 2, 7, Pick, Extra::Dive(7.0)),
    ]);
    v
}

/// The demo lick (A minor pentatonic, 100 BPM, standard tuning), fingered as composed.
pub fn demo_notes(offset: f64) -> Vec<Note> {
    spec()
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut n = Note::new(format!("d{i}"), fixed(offset + s.beat * B, 4), fixed(s.beats * B * 0.92, 4), STD[s.string] + s.fret);
            n.vel = 0.8;
            n.conf = 1.0;
            n.art = s.art;
            n.string = Some(s.string);
            n.fret = Some(s.fret);
            match s.extra {
                Extra::None => {}
                Extra::Bend { bend, prebend, release } => {
                    n.bend = Some(bend);
                    n.prebend = prebend;
                    n.release = release;
                }
                Extra::Vib { rate, depth } => n.vib = Some(Vibrato { rate, depth, kind: VibKind::Finger }),
                Extra::Dive(d) => n.dive = Some(d),
            }
            n
        })
        .collect()
}

fn add(out: &mut [f32], i: usize, v: f64) {
    out[i] = (out[i] as f64 + v) as f32;
}

/// Simple backing for the lead demo: root bass + hats + kick.
pub fn demo_backing(sr: f64, seconds: f64, offset: f64) -> Vec<f32> {
    let n = (seconds * sr).ceil() as usize;
    let mut out = vec![0f32; n];
    let roots = [45, 45, 48, 48, 50, 50, 52, 45]; // A A C C D D E A (bass, per 2 beats)
    let mut rng = Lcg(99);
    let mut beat = 0usize;
    while offset + beat as f64 * B < seconds {
        let t0 = offset + beat as f64 * B;
        let root = roots[(beat / 2) % roots.len()] - 12;
        let f = 440.0 * 2f64.powf((root as f64 - 69.0) / 12.0);
        let s0 = jround(t0 * sr) as usize;
        let len = jround(B * 0.9 * sr) as usize;
        let mut j = 0;
        while j < len && s0 + j < n {
            let jf = j as f64;
            let env = (-jf / (0.35 * sr)).exp();
            add(
                &mut out,
                s0 + j,
                0.32 * env
                    * (((2.0 * std::f64::consts::PI * f * jf) / sr).sin() + 0.3 * ((4.0 * std::f64::consts::PI * f * jf) / sr).sin()),
            );
            j += 1;
        }
        for half in [0.0, 0.5] {
            let h0 = jround((t0 + half * B) * sr) as usize;
            let mut j = 0;
            while (j as f64) < 0.04 * sr && h0 + j < n {
                add(&mut out, h0 + j, 0.05 * rng.next() * (-(j as f64) / (0.008 * sr)).exp());
                j += 1;
            }
        }
        if beat.is_multiple_of(2) {
            let mut j = 0;
            while (j as f64) < 0.12 * sr && s0 + j < n {
                let jf = j as f64;
                add(
                    &mut out,
                    s0 + j,
                    0.4 * (2.0 * std::f64::consts::PI * (55.0 - 25.0 * jf / (0.12 * sr)) * jf / sr).sin() * (-jf / (0.05 * sr)).exp(),
                );
                j += 1;
            }
        }
        beat += 1;
    }
    out
}

/// Am F C G
pub const DEMO_PROGRESSION: [(i32, ChordQuality); 4] =
    [(9, ChordQuality::Min), (5, ChordQuality::Maj), (0, ChordQuality::Maj), (7, ChordQuality::Maj)];

/// `passes` times through the loop, one chord per bar, 4/4 at DEMO_BPM.
pub fn demo_chords(offset: f64, passes: usize) -> Vec<Chord> {
    let bar = 4.0 * B;
    (0..passes * DEMO_PROGRESSION.len())
        .map(|k| {
            let (root, q) = DEMO_PROGRESSION[k % DEMO_PROGRESSION.len()];
            let mut c = Chord::new(fixed(offset + k as f64 * bar, 4), fixed(bar, 4), root, q);
            c.conf = 1.0;
            c
        })
        .collect()
}

/// "Down, down-up, up-down-up" on eighth notes: beats 1, 2, 2&, 3&, 4, 4&.
pub const DEMO_STRUM: [(f64, StrumDir); 6] =
    [(0.0, StrumDir::Down), (1.0, StrumDir::Down), (1.5, StrumDir::Up), (2.5, StrumDir::Up), (3.0, StrumDir::Down), (3.5, StrumDir::Up)];

pub fn demo_strums(chords: &[Chord]) -> Vec<StrumEvent> {
    let mut out = Vec::new();
    for c in chords {
        for (beat, dir) in DEMO_STRUM {
            out.push(StrumEvent { t: fixed(c.t + beat * B, 4), dir, acc: Some(if beat % 1.0 == 0.0 { 0.8 } else { 0.4 }) });
        }
    }
    out
}

/// Root-note bass following the chords (a quarter-note pulse).
pub fn demo_chord_bass(sr: f64, seconds: f64, chords: &[Chord]) -> Vec<f32> {
    let n = (seconds * sr).ceil() as usize;
    let mut out = vec![0f32; n];
    for c in chords {
        for beat in 0..4 {
            let t0 = c.t + beat as f64 * B;
            let m = 28 + (c.root - 4 + 12) % 12 + 12; // E2..D#3 register
            let f = 440.0 * 2f64.powf((m as f64 - 69.0) / 12.0);
            let s0 = jround(t0 * sr) as usize;
            let len = jround(B * 0.85 * sr) as usize;
            let mut j = 0;
            while j < len && s0 + j < n {
                let jf = j as f64;
                let env = (-jf / (0.4 * sr)).exp() * (jf / 40.0).min(1.0);
                let tau = 2.0 * std::f64::consts::PI;
                add(
                    &mut out,
                    s0 + j,
                    0.3 * env
                        * (((tau * f * jf) / sr).sin()
                            + 0.5 * ((4.0 * std::f64::consts::PI * f * jf) / sr).sin()
                            + 0.25 * ((6.0 * std::f64::consts::PI * f * jf) / sr).sin()),
                );
                j += 1;
            }
        }
    }
    out
}

fn bass_root(root: i32) -> i32 {
    match root {
        9 => 33,
        5 => 29,
        0 => 36,
        7 => 31,
        r => 28 + (r - 4 + 12) % 12,
    }
}

/// Per bar: root, root-fifth, octave, fifth and a half-step approach into the next root.
pub fn demo_bass_line(chords: &[Chord]) -> Vec<Note> {
    let mut out = Vec::new();
    let mut id = 0;
    for (k, c) in chords.iter().enumerate() {
        let r = bass_root(c.root);
        let next = chords.get(k + 1).unwrap_or(&chords[0]);
        let nr = bass_root(next.root);
        let line = [(0.0, 1.0, r), (1.0, 0.5, r), (1.5, 0.5, r + 7), (2.0, 1.0, r + 12), (3.0, 0.5, r + 7), (3.5, 0.5, nr - 1)];
        for (beat, len, p) in line {
            let mut n = Note::new(format!("b{id}"), fixed(c.t + beat * B, 4), fixed(len * B * 0.9, 4), p);
            id += 1;
            n.vel = 0.85;
            n.conf = 1.0;
            n.art = Articulation::Pick;
            out.push(n);
        }
    }
    out
}

/// Drums only (kick on 1 and 3, snare on 2 and 4, eighth-note hats).
pub fn demo_drums(sr: f64, seconds: f64, offset: f64) -> Vec<f32> {
    let n = (seconds * sr).ceil() as usize;
    let mut out = vec![0f32; n];
    let mut rng = Lcg(7);
    let mut beat = 0usize;
    while offset + beat as f64 * B < seconds {
        let t0 = offset + beat as f64 * B;
        let s0 = jround(t0 * sr) as usize;
        for half in [0.0, 0.5] {
            let h0 = jround((t0 + half * B) * sr) as usize;
            let mut hp = 0.0;
            let mut j = 0;
            while (j as f64) < 0.05 * sr && h0 + j < n {
                let nz = rng.next();
                add(&mut out, h0 + j, 0.06 * (nz - hp) * (-(j as f64) / (0.01 * sr)).exp());
                hp = nz;
                j += 1;
            }
        }
        if beat.is_multiple_of(2) {
            let mut j = 0;
            while (j as f64) < 0.15 * sr && s0 + j < n {
                let jf = j as f64;
                add(
                    &mut out,
                    s0 + j,
                    0.45 * (2.0 * std::f64::consts::PI * (60.0 - 28.0 * jf / (0.15 * sr)) * jf / sr).sin() * (-jf / (0.06 * sr)).exp(),
                );
                j += 1;
            }
        } else {
            let mut j = 0;
            while (j as f64) < 0.18 * sr && s0 + j < n {
                let jf = j as f64;
                let v = (0.16 * rng.next() + 0.1 * (2.0 * std::f64::consts::PI * 190.0 * jf / sr).sin()) * (-jf / (0.045 * sr)).exp();
                add(&mut out, s0 + j, v);
                j += 1;
            }
        }
        beat += 1;
    }
    out
}

fn example_grid(duration: f64) -> BeatGrid {
    let mut beats = Vec::new();
    let mut t = OFF;
    while t - B > -B * 0.5 {
        t -= B;
    }
    while t < duration + B {
        beats.push(fixed(t, 4));
        t += B;
    }
    let first = beats.iter().position(|b| (b - OFF).abs() < 1e-3).unwrap_or(0);
    BeatGrid::new(DEMO_BPM, beats, first % 4, 4, 1.0)
}

/// The lead example's backing: i – ♭III – IV – V – i in A minor, as its bass plays it.
fn lead_chords() -> Vec<Chord> {
    let cyc = [
        (9, ChordQuality::Min, 4.0),
        (0, ChordQuality::Maj, 4.0),
        (2, ChordQuality::Maj, 4.0),
        (4, ChordQuality::Five, 2.0),
        (9, ChordQuality::Min, 2.0),
    ];
    let mut out = Vec::new();
    let mut beat = 0.0;
    let mut k = 0;
    while beat < 22.0 {
        let (root, q, len) = cyc[k % cyc.len()];
        let mut c = Chord::new(fixed(OFF + beat * B, 4), fixed(len * B, 4), root, q);
        c.conf = 1.0;
        out.push(c);
        beat += len;
        k += 1;
    }
    out
}

pub fn example_title(part: Part) -> &'static str {
    match part {
        Part::Lead => "Example lick: A minor pentatonic",
        Part::Rhythm => "Example loop: four chords, one strum",
        Part::Bass => "Example bass line: root, fifth, octave",
    }
}

fn part_id(part: Part) -> &'static str {
    match part {
        Part::Lead => "lead",
        Part::Rhythm => "rhythm",
        Part::Bass => "bass",
    }
}

/// The composed transcription of an example: the lesson's ground truth.
pub fn example_transcription(part: Part) -> Transcription {
    let chords = if part == Part::Lead { lead_chords() } else { demo_chords(OFF, 2) };
    let mut notes = match part {
        Part::Lead => demo_notes(OFF),
        Part::Bass => demo_bass_line(&chords),
        Part::Rhythm => vec![],
    };
    let end = chords.iter().map(|c| c.t + c.d).chain(notes.iter().map(|n| n.t + n.d)).fold(f64::NEG_INFINITY, f64::max) + 0.6;
    let settings = Settings::for_part(part);
    // the lead example keeps its composed fingering (box 1); the bass line is fingered by the engine
    for n in notes.iter_mut() {
        if part == Part::Lead {
            n.locked = true;
        } else {
            n.string = None;
            n.fret = None;
        }
    }
    let strums = if part == Part::Rhythm {
        Some(demo_strums(&chords).iter().map(|s| StrumHit { t: s.t, a: s.acc.unwrap_or(0.6) }).collect())
    } else {
        None
    };
    Transcription {
        v: 1,
        id: format!("example-{}", part_id(part)),
        title: example_title(part).into(),
        created: 0.0,
        settings,
        duration: fixed(end, 3),
        tuning_cents: 0.0,
        grid: example_grid(end),
        pulse: None,
        notes,
        contour: None,
        chords: Some(chords),
        strums,
        harmony: None,
    }
}

/// The example "recording" at sample rate `sr`.
pub fn example_audio(part: Part, sr: f64) -> Vec<f32> {
    let tr = example_transcription(part);
    let dur = tr.duration;
    let n = (dur * sr).ceil() as usize;
    let mut out = vec![0f32; n];
    let mix = |out: &mut Vec<f32>, x: &[f32], g: f64| {
        for i in 0..n.min(x.len()) {
            out[i] = (out[i] as f64 + g * x[i] as f64) as f32;
        }
    };
    let chords = tr.chords.as_deref().unwrap_or(&[]);
    let strum_opts = StrumRenderOptions { to: Some(dur), ..StrumRenderOptions::new(sr) };
    match part {
        Part::Lead => {
            let o = RenderOptions { from: Some(0.0), to: Some(dur), ..RenderOptions::new(sr) };
            mix(&mut out, &render_notes(&tr.notes, &o), 0.8);
            mix(&mut out, &demo_backing(sr, dur, OFF), 0.9);
        }
        Part::Rhythm => {
            mix(&mut out, &render_strums(chords, &demo_strums(chords), &tuning_by_id("std"), &strum_opts), 0.9);
            mix(&mut out, &demo_chord_bass(sr, dur, chords), 0.6);
            mix(&mut out, &demo_drums(sr, dur, OFF), 0.8);
        }
        Part::Bass => {
            let o = RenderOptions {
                from: Some(0.0),
                to: Some(dur),
                instrument: Instrument::Bass,
                drive: 0.0,
                sustain_db: 20.0,
                ..RenderOptions::new(sr)
            };
            mix(&mut out, &render_notes(&tr.notes, &o), 1.0);
            mix(&mut out, &render_strums(chords, &demo_strums(chords), &tuning_by_id("std"), &strum_opts), 0.35);
            mix(&mut out, &demo_drums(sr, dur, OFF), 0.7);
        }
    }
    out
}

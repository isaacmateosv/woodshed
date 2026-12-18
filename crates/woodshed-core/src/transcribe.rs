//! Audio -> Transcription. A pure function over mono samples at [`ANALYSIS_SR`]. The part decides
//! what is followed: the lead line, the bass line, or the chords and strums.

use crate::chords::{DEFAULT_CHORD_OPTIONS, downbeat_from_chords, recognize_chords};
use crate::dsp::{FilterKind, biquad};
use crate::js::fixed;
use crate::notes::{ContourInput, DEFAULT_SEGMENT_OPTIONS, refine_articulation, segment};
use crate::pitch::{
    DEFAULT_TRACK_OPTIONS, Side, analyse_frames, default_params, drop_accompaniment, extend_tails, filter_contours, prefer_sub_octave,
    track_lead,
};
use crate::strums::{detect_strums, strum_candidates};
use crate::tempo::track_beats;
use crate::types::{Articulation, CONTOUR_STEP, Contour, Instrument, Note, Part, Settings, SlideOut, Transcription};

pub const ANALYSIS_SR: f64 = 22050.0;

pub struct TranscribeInput<'a> {
    /// mono, [`ANALYSIS_SR`]
    pub samples: &'a [f32],
    pub settings: Settings,
    pub title: String,
    pub id: String,
    /// creation time in ms since the epoch (passed in so the core stays clock-free)
    pub created: f64,
}

/// A pluck landing with a strum can pull the pitch track off for 30-40 ms before it settles. That
/// blip is the attack of the note after it, not a note of its own: fold it in.
pub fn merge_attack_blips(notes: &mut Vec<Note>) -> usize {
    let mut merged = 0;
    let mut i = 0usize;
    while i + 1 < notes.len() {
        let (a, b) = (&notes[i], &notes[i + 1]);
        if !(a.locked || b.locked) && a.d < 0.06 && b.t - (a.t + a.d) < 0.025 && b.d > 2.0 * a.d {
            let a = notes[i].clone();
            let b = &mut notes[i + 1];
            let lead = b.t - a.t;
            b.t = a.t;
            b.d = fixed(b.d + lead, 4);
            b.art = if matches!(a.art, Articulation::Tap | Articulation::Hammer | Articulation::Pull) { Articulation::Pick } else { a.art };
            if let Some(cont) = b.cont.as_mut() {
                let pad = crate::js::jround(lead / 0.02).max(0.0) as usize;
                let mut v = vec![0.0; pad];
                v.extend_from_slice(cont);
                *cont = v;
            }
            b.vel = a.vel.max(b.vel);
            notes.remove(i);
            merged += 1;
            // the merged note now sits at i: test it against the one after it
            continue;
        }
        i += 1;
    }
    merged
}

/// Bass: the long analysis window smears an instant note change into a ~90 ms glide, which reads
/// as a bend. A one- or two-semitone "bend" that settles and stays is a new note on a bass.
pub fn split_bass_bends(notes: &mut Vec<Note>) -> usize {
    let mut split = 0;
    let mut i = 0usize;
    while i < notes.len() {
        let n = &notes[i];
        let Some(bend) = n.bent() else {
            i += 1;
            continue;
        };
        if n.prebend || n.release || n.locked || n.cont.is_none() {
            i += 1;
            continue;
        }
        let b = crate::js::jround(bend);
        if !(1.0..=2.0).contains(&b) {
            i += 1;
            continue;
        }
        let cont = n.cont.as_ref().unwrap();
        let k = cont.iter().position(|v| *v >= b * 0.5);
        let Some(k) = k else {
            i += 1;
            continue;
        };
        if k == 0 || k + 2 >= cont.len() {
            i += 1;
            continue;
        }
        let ts = n.t + k as f64 * CONTOUR_STEP;
        let mut second = n.clone();
        second.id = format!("{}s", n.id);
        second.t = fixed(ts, 4);
        second.d = fixed(n.t + n.d - ts, 4);
        second.p = n.p + b as i32;
        second.art = Articulation::Pick;
        second.cont = Some(cont[k..].iter().map(|v| fixed(v - b, 2)).collect());
        second.bend = None;
        second.slide_in = None;
        let first = &mut notes[i];
        first.d = fixed(ts - first.t, 4);
        if let Some(c) = first.cont.as_mut() {
            c.truncate(k);
        }
        first.bend = None;
        first.vib = None;
        first.slide_out = None;
        notes.insert(i + 1, second);
        split += 1;
        i += 1;
    }
    split
}

/// Transcribe one part of a clip. `progress` receives a stage label and a 0..1 fraction.
pub fn transcribe(input: &TranscribeInput, progress: &mut dyn FnMut(&str, f64)) -> Transcription {
    let settings = &input.settings;
    let part = settings.part();
    let mut x0: Vec<f32> = input.samples.to_vec();
    let mut pk = 0.0f64;
    for v in &x0 {
        pk = pk.max((*v as f64).abs());
    }
    if pk > 0.0 {
        for v in x0.iter_mut() {
            *v = (*v as f64 / pk) as f32;
        }
    }
    // keep the low end for the bass line and the chords' bass notes; cut it for a lead line
    let mut x_low = x0.clone();
    biquad(&mut x_low, FilterKind::Highpass, 30.0, ANALYSIS_SR, std::f64::consts::FRAC_1_SQRT_2);
    if part != Part::Bass {
        // (the web engine filters x0 in place here, so strums also see the 90 Hz high-pass)
        biquad(&mut x0, FilterKind::Highpass, 90.0, ANALYSIS_SR, std::f64::consts::FRAC_1_SQRT_2);
    }
    let x_pitch: &[f32] = if part == Part::Bass { &x_low } else { &x0 };

    let instrument = if part == Part::Bass { Instrument::Bass } else { Instrument::Guitar };
    let mut params = default_params(instrument, ANALYSIS_SR);
    params.salience = part != Part::Rhythm;
    let listen = if part == Part::Rhythm { "Listening for attacks" } else { "Listening to the spectrum" };
    progress(listen, 0.0);
    let scale = if part == Part::Rhythm { 0.4 } else { 0.65 };
    let fd = analyse_frames(x_pitch, &params, &mut |f| progress(listen, f * scale));
    let hop = params.hop as f64 / params.sr;
    let t0 = params.win as f64 / 2.0 / params.sr;
    progress("Feeling the beat", 0.66);
    let mut grid = track_beats(&fd.flux, &fd.flux_low, hop, t0, None);
    let duration = x0.len() as f64 / ANALYSIS_SR;

    let mut notes: Vec<Note> = Vec::new();
    let mut tuning_cents = 0.0;
    let mut contour: Option<Contour> = None;
    if part != Part::Rhythm {
        progress(if part == Part::Bass { "Following the bass line" } else { "Following the lead line" }, 0.7);
        let mut tr = track_lead(&fd, &DEFAULT_TRACK_OPTIONS);
        if part == Part::Bass {
            prefer_sub_octave(&fd, &mut tr);
        }
        filter_contours(&mut tr, 8, 0.22);
        drop_accompaniment(&mut tr, hop, if part == Part::Bass { Side::Above } else { Side::Below });
        extend_tails(&fd, &mut tr, 3.0);
        progress("Finding notes and techniques", 0.8);
        let seg_in =
            ContourInput { midi: &tr.midi, energy: &tr.energy, bright: Some(&tr.bright), strength: &tr.strength, flux: &fd.flux, hop, t0 };
        let mut seg = segment(&seg_in, &DEFAULT_SEGMENT_OPTIONS);
        refine_articulation(&mut seg.notes, Some(&seg.evidence));
        if part == Part::Bass {
            // no whammy bar on a bass: a long fall is a slide down
            for n in seg.notes.iter_mut() {
                if n.dive.is_some() {
                    n.dive = None;
                    n.slide_out = Some(SlideOut::Down);
                }
            }
            merge_attack_blips(&mut seg.notes);
            split_bass_bends(&mut seg.notes);
            for n in seg.notes.iter_mut() {
                if n.art == Articulation::Tap {
                    n.art = Articulation::Hammer;
                }
            }
        }
        tuning_cents = seg.tuning_cents;
        let step = 4usize;
        let data: Vec<i32> =
            seg.corrected.iter().step_by(step).map(|v| if v.is_nan() { 0 } else { crate::js::jround(v * 100.0) as i32 }).collect();
        contour = Some(Contour { hop: hop * step as f64, data });
        notes = seg.notes;
    }

    progress("Hearing the harmony", 0.88);
    let (chords, _tune) = recognize_chords(&x_low, ANALYSIS_SR, &grid, duration, &DEFAULT_CHORD_OPTIONS);
    // the harmony knows where the bar starts better than the kick does
    if let Some(db) = downbeat_from_chords(&grid, &chords) {
        grid.downbeat = db;
    }

    let mut strums = None;
    if part == Part::Rhythm {
        progress("Finding the strums", 0.94);
        strums = Some(detect_strums(&x0, ANALYSIS_SR, &chords, &strum_candidates(&fd.flux_mid, hop, t0)));
    }
    progress("Done", 1.0);
    let mut settings = settings.clone();
    settings.part = Some(part);
    settings.instrument = instrument;
    Transcription {
        v: 1,
        id: input.id.clone(),
        title: input.title.clone(),
        created: input.created,
        settings,
        duration,
        tuning_cents,
        grid,
        notes,
        contour,
        chords: Some(chords),
        strums,
    }
}

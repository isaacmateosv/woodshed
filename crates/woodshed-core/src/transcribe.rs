//! Audio -> Transcription. A pure function over mono samples at [`ANALYSIS_SR`]. The part decides
//! what is followed: the lead line, the bass line, or the chords and strums.

use crate::beats;
use crate::chords::{DEFAULT_CHORD_OPTIONS, downbeat_from_chords, eighth_meter, meter_from_chords, recognize_chords};
use crate::dsp::{FilterKind, biquad};
use crate::engines::{BeatEngine, Engines, NoteEngine, checked};
use crate::fretboard::tuning_by_id;
use crate::harmony::{DEFAULT_HARMONY_OPTIONS, find_harmony};
use crate::js::fixed;
use crate::notes::{ContourInput, DEFAULT_SEGMENT_OPTIONS, refine_articulation, segment};
use crate::pitch::{
    DEFAULT_TRACK_OPTIONS, Side, analyse_frames, bass_presence, default_params, drop_accompaniment, drop_where_no_bass, extend_tails,
    filter_contours, prefer_sub_octave, track_lead,
};
use crate::plan::{NotePlan, Plan, plan};
use crate::referee;
use crate::scout::{Scene, scout};
use crate::strums::{detect_strums, strum_candidates};
use crate::tempo::{steady_pulse, track_beats};
use crate::types::{Articulation, CONTOUR_STEP, Contour, Instrument, Note, Part, Settings, SlideOut, Transcription};

pub const ANALYSIS_SR: f64 = 22050.0;

/// The highest bass note read from a full mix (C4). See [`transcribe`].
pub const MIX_BASS_TOP: f64 = 60.0;
/// On a full mix, a bass contour must sound where the sustained low band is within this many dB
/// of the track's loud bass passages ([`crate::pitch::bass_presence`]).
pub const MIX_BASS_FLOOR_DB: f32 = -15.0;

pub struct TranscribeInput<'a> {
    /// mono, [`ANALYSIS_SR`]
    pub samples: &'a [f32],
    pub settings: Settings,
    pub title: String,
    pub id: String,
    /// creation time in ms since the epoch (passed in so the core stays clock-free)
    pub created: f64,
}

/// A short pitch overshoot at the end of a note can look like an extra
/// hammer/pull pair. Require a falling envelope, a fresh attack on the next
/// note and a reversal between two substantially longer, reliable neighbours.
fn reject_pitch_spurs(notes: &mut Vec<Note>, evidence: &std::collections::HashMap<String, crate::notes::Evidence>) {
    let mut reject = Vec::new();
    for (i, group) in notes.windows(3).enumerate() {
        let [a, n, b] = group else { unreachable!() };
        let step = n.p - a.p;
        if n.art == Articulation::Legato
            && !n.locked
            && n.bent().is_none()
            && n.slide_in.is_none()
            && n.slide_out.is_none()
            && n.trem.is_none()
            && n.d < 0.045
            && n.conf < 0.55
            && a.d.min(b.d) >= 0.12
            && a.conf.min(b.conf) >= 0.6
            && step.abs() == 1
            && (b.p - a.p) == -step
            && (n.t - a.end()).abs() < 0.03
            && (b.t - n.end()).abs() < 0.03
            && evidence.get(&n.id).is_some_and(|e| e.rise <= 0.0)
            && evidence.get(&b.id).is_some_and(|e| e.rise >= 3.0)
        {
            reject.push(i + 1);
        }
    }
    if !reject.is_empty() {
        let mut i = 0;
        let mut rejected = reject.into_iter().peekable();
        notes.retain(|_| {
            let keep = rejected.next_if_eq(&i).is_none();
            i += 1;
            keep
        });
    }
}

/// A fading note or a bass partial can keep the pitch tracker voiced after the lead
/// has stopped. Look for upper partials of the tracked pitch itself, so a drum hit
/// elsewhere in the spectrum cannot turn that residue into a fretting instruction.
fn clean_lead(notes: &mut Vec<Note>, frames: &ContourInput, lowest: i32) {
    let Some(bright) = frames.bright else { return };
    let frame = |t: f64| (((t - frames.t0) / frames.hop).round() as usize).min(frames.energy.len());
    notes.retain(|n| {
        if n.locked
            || n.conf >= 0.3
            || n.d >= 0.1
            || n.bent().is_some()
            || n.art == Articulation::Slide
            || n.slide_in.is_some()
            || n.slide_out.is_some()
        {
            return true;
        }
        if n.p < lowest {
            return false;
        }
        let span = frame(n.t)..frame(n.end());
        let peak = |x: &[f32]| x[span.clone()].iter().copied().fold(f32::NEG_INFINITY, f32::max);
        peak(bright) >= peak(frames.energy) - 15.0
    });
}

#[test]
fn only_weak_short_lead_residue_without_upper_partials_is_rejected() {
    let frames = ContourInput {
        midi: &[57.0; 24],
        energy: &[-10.0; 24],
        bright: Some(&[-32.0; 24]),
        strength: &[0.0; 24],
        flux: &[0.0; 24],
        hop: 0.005,
        t0: 0.0,
    };
    let mut weak = Note::new("weak", 0.0, 0.06, 57);
    weak.conf = 0.15;
    let mut notes = vec![weak.clone(); 5];
    notes[1].conf = 0.8;
    notes[2].d = 0.12;
    notes[3].bend = Some(1.0);
    notes[4].locked = true;
    let expected = notes[1..].to_vec();
    clean_lead(&mut notes, &frames, 40);
    assert_eq!(notes, expected);
    let mut notes = vec![weak];
    clean_lead(&mut notes, &ContourInput { bright: Some(&[-19.0; 24]), ..frames }, 40);
    assert_eq!(notes.len(), 1, "a quiet attack with its own partials survives");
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

/// Bass: a note picked again at the same pitch (root notes pumped in eighths, the backbone of
/// punk and garage rock) leaves only a short gap, which the long analysis window smears into one
/// held note. A sharper loudness envelope (12 ms frames of the low band) still shows each
/// re-pick as a dip and a rise; the note is cut at every rise that follows a clear dip.
pub fn split_repeats(notes: &mut Vec<Note>, x: &[f32], sr: f64) -> usize {
    const FRAME: usize = 256;
    const HOP: usize = 128;
    const DIP_DB: f64 = 6.0;
    const MIN_PART: f64 = 0.08;
    // the low band up to just above the note, steeply, so strummed chords above it do not fill
    // the gaps (below the guitar's lowest string for most bass notes); one envelope per cutoff
    let envelope = |cut: f64| -> Vec<f64> {
        let mut low = x.to_vec();
        for _ in 0..3 {
            biquad(&mut low, FilterKind::Lowpass, cut, sr, std::f64::consts::FRAC_1_SQRT_2);
        }
        let n_fr = if low.len() > FRAME { (low.len() - FRAME) / HOP + 1 } else { 0 };
        (0..n_fr)
            .map(|k| {
                let s = &low[k * HOP..k * HOP + FRAME];
                let r = (s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / FRAME as f64).sqrt();
                20.0 * r.max(1e-9).log10()
            })
            .collect()
    };
    const CUTS: [f64; 3] = [100.0, 160.0, 250.0];
    let mut envs: [Option<Vec<f64>>; 3] = [None, None, None];
    let hop = HOP as f64 / sr;
    let frame_at = |t: f64| ((t * sr - FRAME as f64 / 2.0) / HOP as f64).round().max(0.0) as usize;
    let time_of = |k: usize| (k * HOP + FRAME / 2) as f64 / sr;
    let reach = (0.06 / hop).round() as usize;
    let min_frames = (MIN_PART / hop).round() as usize;
    let mut out: Vec<Note> = Vec::with_capacity(notes.len());
    let mut splits = 0;
    for n in notes.drain(..) {
        if n.d < 2.0 * MIN_PART || n.bent().is_some() || n.slide_in.is_some() || n.trem.is_some() {
            out.push(n);
            continue;
        }
        let f0 = 440.0 * 2f64.powf((n.p as f64 - 69.0) / 12.0);
        let which = CUTS.iter().position(|&c| c >= 1.25 * f0).unwrap_or(CUTS.len() - 1);
        let env: &Vec<f64> = envs[which].get_or_insert_with(|| envelope(CUTS[which]));
        let (a, b) = (frame_at(n.t), frame_at(n.t + n.d).min(env.len()));
        let mut cuts: Vec<usize> = Vec::new();
        let mut k = a + min_frames;
        while k + min_frames < b {
            let lo = env[k];
            let before = env[k.saturating_sub(reach)..k].iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let after_end = (k + reach + 1).min(env.len());
            let after = env[k + 1..after_end].iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let is_min = env[k - 1] >= lo && env[k + 1] >= lo;
            if is_min && before - lo >= DIP_DB && after - lo >= DIP_DB {
                // the new attack: where the level has climbed most of the way back
                let mut j = k + 1;
                while j + 1 < after_end && env[j] < lo + 0.7 * (after - lo) {
                    j += 1;
                }
                let j = j.saturating_sub(1).max(k);
                if cuts.last().is_none_or(|&c| j - c >= min_frames) && j - a >= min_frames && b - j >= min_frames {
                    cuts.push(j);
                }
                k = j + min_frames;
                continue;
            }
            k += 1;
        }
        if cuts.is_empty() {
            out.push(n);
            continue;
        }
        let mut starts = vec![n.t];
        starts.extend(cuts.iter().map(|&c| time_of(c)));
        let end = n.t + n.d;
        for (i, &t) in starts.iter().enumerate() {
            let t1 = starts.get(i + 1).copied().unwrap_or(end);
            let mut part = n.clone();
            if i > 0 {
                part.id = format!("{}p{}", n.id, i);
                part.art = Articulation::Pick;
                part.slide_in = None;
            }
            if i + 1 < starts.len() {
                part.slide_out = None;
                part.vib = None;
            }
            part.t = fixed(t, 4);
            part.d = fixed((t1 - t) * if i + 1 < starts.len() { 0.9 } else { 1.0 }, 4);
            part.cont = n.cont.as_ref().map(|c| {
                let s0 = (((t - n.t) / CONTOUR_STEP).round() as usize).min(c.len());
                let s1 = (((t1 - n.t) / CONTOUR_STEP).round() as usize).clamp(s0, c.len());
                c[s0..s1].to_vec()
            });
            out.push(part);
        }
        splits += cuts.len();
    }
    *notes = out;
    splits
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

/// How a transcription came about.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub scene: Scene,
    /// what was done in the end
    pub plan: Plan,
    /// what was meant to be done and could not be, and why
    pub fell_back: Vec<String>,
}

/// Transcribe one part of a clip with Woodshed's own listener. `progress` receives a stage label
/// and a 0..1 fraction.
pub fn transcribe(input: &TranscribeInput, progress: &mut dyn FnMut(&str, f64)) -> Transcription {
    transcribe_with(input, &mut Engines::default(), progress).0
}

/// Transcribe one part with the engines at hand: the scout looks at the recording, the planner
/// picks who listens, the referee combines what they hear. An engine that fails, or that hears
/// different music altogether, is left out; the built-in answer is always there.
pub fn transcribe_with(input: &TranscribeInput, engines: &mut Engines, progress: &mut dyn FnMut(&str, f64)) -> (Transcription, Report) {
    let part = input.settings.part();
    let scene = scout(input.samples, ANALYSIS_SR);
    let mut notes = engines.notes.iter_mut().find(|e| part != Part::Rhythm && e.plays(part));
    let chosen = plan(&scene, notes.as_ref().map(|e| e.id()), engines.beats.as_ref().map(|e| e.id()));
    let mut report = Report { scene, plan: chosen, fell_back: vec![] };
    let mut team = Team { notes: None, beats: None, report: &mut report };
    if let Some(e) = notes.as_mut() {
        team.notes = Some(&mut ***e);
    }
    if let Some(e) = engines.beats.as_mut() {
        team.beats = Some(&mut **e);
    }
    let tr = listen(input, &mut team, progress);
    (tr, report)
}

/// Check automatic separation against the same passage from the original mix.
/// A quiet guitar in a band may be correct. Only retry a lead stem at least
/// 20 dB below the mix, and only switch if the pitch evidence also improves.
pub fn transcribe_checked(
    input: &TranscribeInput,
    mix: Option<&[f32]>,
    engines: &mut Engines,
    progress: &mut dyn FnMut(&str, f64),
) -> (Transcription, Report) {
    let Some(mix) = mix.filter(|m| {
        input.settings.stem
            && input.settings.part() == Part::Lead
            && m.len().abs_diff(input.samples.len()) <= 2
            && weak_stem(input.samples, m)
    }) else {
        return transcribe_with(input, engines, progress);
    };
    let (stem, report) = transcribe_with(input, engines, &mut |s, f| progress(s, f * 0.5));
    let original = TranscribeInput {
        samples: mix,
        settings: Settings { stem: false, ..input.settings.clone() },
        title: input.title.clone(),
        id: input.id.clone(),
        created: input.created,
    };
    let (full, mut alternative) =
        transcribe_with(&original, engines, &mut |_, f| progress("Checking the lead against the mix", 0.5 + f * 0.5));
    if prefer_mix(&stem.notes, &full.notes) {
        alternative.fell_back.push("the weak guitar stem because the original mix had a clearer lead".into());
        (full, alternative)
    } else {
        (stem, report)
    }
}

fn weak_stem(stem: &[f32], mix: &[f32]) -> bool {
    let energy = |v: &[f32]| v.iter().map(|&s| (s as f64).powi(2)).sum::<f64>();
    energy(stem) < 0.01 * energy(mix)
}

fn prefer_mix(stem: &[Note], mix: &[Note]) -> bool {
    let clear = |ns: &[Note]| ns.iter().filter(|n| n.conf >= 0.65).map(|n| n.d).sum::<f64>();
    let (s, m) = (clear(stem), clear(mix));
    // Require a substantial gain in confident seconds AND fragmentation or
    // loss of sustained playing. A short quiet passage alone is inconclusive.
    m >= s + 0.5 && m >= 1.5 * s && (stem.len() > mix.len() * 3 / 2 || s < 0.5 * m)
}

/// The engines picked for one recording.
struct Team<'a> {
    notes: Option<&'a mut dyn NoteEngine>,
    beats: Option<&'a mut dyn BeatEngine>,
    report: &'a mut Report,
}

/// The notes as the plan wants them, or why the built-in ones stand.
fn second_opinion(e: &mut dyn NoteEngine, how: NotePlan, x: &[f32], own: &[Note]) -> Result<Vec<Note>, String> {
    let heard = checked(e.notes(x, ANALYSIS_SR)?, x.len() as f64 / ANALYSIS_SR)?;
    match how {
        NotePlan::Builtin => Ok(own.to_vec()),
        NotePlan::Agree(_) => referee::agree(own, &heard),
        NotePlan::Lead(_) => referee::lead(own, &heard),
    }
}

fn listen(input: &TranscribeInput, team: &mut Team, progress: &mut dyn FnMut(&str, f64)) -> Transcription {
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
    // a seven-string (or a guitar tuned way down) plays below the usual floor: listen that low
    let lowest = tuning_by_id(&settings.tuning).strings.first().copied().unwrap_or(40) as f64;
    // keep the low end for the bass line and the chords' bass notes; cut it for a lead line
    let mut x_low = x0.clone();
    biquad(&mut x_low, FilterKind::Highpass, 30.0, ANALYSIS_SR, std::f64::consts::FRAC_1_SQRT_2);
    if part != Part::Bass {
        // (the web engine filters x0 in place here, so strums also see the 90 Hz high-pass)
        // (lower for a seven-string's low B, so its fundamental survives)
        let cut = if lowest < 38.0 { 0.85 * 440.0 * 2f64.powf((lowest - 69.0) / 12.0) } else { 90.0 };
        biquad(&mut x0, FilterKind::Highpass, cut, ANALYSIS_SR, std::f64::consts::FRAC_1_SQRT_2);
    }
    let x_pitch: &[f32] = if part == Part::Bass { &x_low } else { &x0 };

    let instrument = if part == Part::Bass { Instrument::Bass } else { Instrument::Guitar };
    let mut params = default_params(instrument, ANALYSIS_SR);
    params.midi_lo = params.midi_lo.min(lowest - 1.0);
    params.salience = part != Part::Rhythm;
    if part == Part::Bass && !settings.stem {
        // In a full mix, the loudest line above C4 is a guitar or a voice, not the bass. A stem
        // keeps the whole range for real bass solos.
        params.midi_hi = MIX_BASS_TOP;
    }
    let listen = if part == Part::Rhythm { "Listening for attacks" } else { "Listening to the spectrum" };
    progress(listen, 0.0);
    let scale = if part == Part::Rhythm { 0.4 } else { 0.65 };
    let fd = analyse_frames(x_pitch, &params, &mut |f| progress(listen, f * scale));
    let hop = params.hop as f64 / params.sr;
    let t0 = params.win as f64 / 2.0 / params.sr;
    progress("Feeling the beat", 0.66);
    let duration = x0.len() as f64 / ANALYSIS_SR;
    let mut heard = None;
    if let Some(e) = team.beats.as_mut() {
        match e.listen(input.samples, ANALYSIS_SR).and_then(|a| beats::decode(&a, duration)) {
            Ok(g) => heard = Some(g),
            Err(why) => {
                team.report.fell_back.push(format!("{}: {why}", e.id()));
                team.report.plan.beats = None;
            }
        }
    }
    // the engine marks the bar line itself
    let barred = heard.is_some();
    let mut grid = heard.unwrap_or_else(|| track_beats(&fd.flux, &fd.flux_low, hop, t0, None));

    let mut notes: Vec<Note> = Vec::new();
    let mut tuning_cents = 0.0;
    let mut contour: Option<Contour> = None;
    let mut harmony: Option<Vec<Note>> = None;
    if part != Part::Rhythm {
        progress(if part == Part::Bass { "Following the bass line" } else { "Following the lead line" }, 0.7);
        let mut tr = track_lead(&fd, &DEFAULT_TRACK_OPTIONS);
        if part == Part::Bass {
            prefer_sub_octave(&fd, &mut tr);
            if !settings.stem {
                // where the bass drops out of a mix, the tracker would follow the solo instead
                drop_where_no_bass(&bass_presence(&fd), &mut tr, MIX_BASS_FLOOR_DB);
            }
        }
        filter_contours(&mut tr, 8, 0.22);
        drop_accompaniment(&mut tr, hop, if part == Part::Bass { Side::Above } else { Side::Below });
        extend_tails(&fd, &mut tr, 3.0);
        progress("Finding notes and techniques", 0.8);
        let seg_in =
            ContourInput { midi: &tr.midi, energy: &tr.energy, bright: Some(&tr.bright), strength: &tr.strength, flux: &fd.flux, hop, t0 };
        let mut seg = segment(&seg_in, &DEFAULT_SEGMENT_OPTIONS);
        if part == Part::Lead {
            reject_pitch_spurs(&mut seg.notes, &seg.evidence);
            clean_lead(&mut seg.notes, &seg_in, lowest as i32);
        }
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
            split_repeats(&mut seg.notes, &x_low, ANALYSIS_SR);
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
        if let Some(e) = team.notes.as_mut() {
            progress("Asking for a second opinion", 0.82);
            match second_opinion(&mut **e, team.report.plan.notes, input.samples, &notes) {
                Ok(v) => notes = v,
                Err(why) => {
                    team.report.fell_back.push(format!("{}: {why}", e.id()));
                    team.report.plan = plan(&team.report.scene, None, team.report.plan.beats);
                }
            }
        }
        if part == Part::Lead {
            progress("Listening for a second guitar", 0.85);
            let h = find_harmony(&fd, &mut notes, t0, tuning_cents, &DEFAULT_HARMONY_OPTIONS);
            if !h.lower.is_empty() {
                harmony = Some(h.lower);
            }
        }
    }

    progress("Hearing the harmony", 0.88);
    let (chords, _tune) = recognize_chords(&x_low, ANALYSIS_SR, &grid, duration, &DEFAULT_CHORD_OPTIONS);
    // the harmony knows how long the bar is, and where it starts, better than the kick does
    let mut chords = chords;
    let mut eighths = false;
    if let Some(m) = meter_from_chords(&grid, &chords) {
        grid.beats_per_bar = m;
        grid.downbeat %= m;
    } else if let Some((g, c)) =
        eighth_meter(&grid, &chords, &fd.flux, hop, t0, &|g| recognize_chords(&x_low, ANALYSIS_SR, g, duration, &DEFAULT_CHORD_OPTIONS).0)
    {
        // an uneven bar (7/8 as 2+2+3): counted in eighths, the chords heard on them
        grid = g;
        chords = c;
        eighths = true;
    }
    if !eighths
        && !barred
        && let Some(db) = downbeat_from_chords(&grid, &chords)
    {
        grid.downbeat = db;
    }

    let mut strums = None;
    if part == Part::Rhythm {
        crate::chords::check_held_grip(&x_low, ANALYSIS_SR, &mut chords, &tuning_by_id(&settings.tuning));
        progress("Finding the strums", 0.94);
        strums = Some(detect_strums(&x0, ANALYSIS_SR, &chords, &strum_candidates(&fd.flux_mid, hop, t0)));
    }
    let pulse = if !barred {
        steady_pulse(&fd.flux, &fd.flux_low, hop, t0, &grid)
    } else if grid.beat_unit == 4 {
        Some(beats::evened(&grid))
    } else {
        None
    };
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
        pulse: pulse.map(Box::new),
        grid,
        notes,
        contour,
        chords: Some(chords),
        strums,
        harmony,
    }
}

#[cfg(test)]
mod listening_tests {
    use super::*;
    use crate::notes::Evidence;

    #[test]
    fn keep_grace_notes_with_an_attack_and_protect_edits() {
        let mut short = Note::new("short", 0.2, 0.035, 61);
        short.art = Articulation::Legato;
        short.conf = 0.49;
        let run = |n: Note, rise: f64| {
            let mut line = vec![Note::new("a", 0.0, 0.2, 60), n, Note::new("b", 0.25, 0.2, 59)];
            let evidence = [("short".into(), Evidence { os: 10.0, rise }), ("b".into(), Evidence { os: 10.0, rise: 5.0 })].into();
            reject_pitch_spurs(&mut line, &evidence);
            line.len()
        };
        assert_eq!(run(short.clone(), -1.5), 2);
        assert_eq!(run(short.clone(), 4.0), 3);
        assert_eq!(run(Note { locked: true, ..short.clone() }, -1.5), 3);
        assert_eq!(run(Note { bend: Some(1.0), ..short }, -1.5), 3);
    }

    #[test]
    fn a_quiet_stem_alone_is_not_a_reason_to_replace_it() {
        assert!(!weak_stem(&[0.0; 8], &[0.0; 8]));
        assert!(!weak_stem(&[0.2; 8], &[1.0; 8]));
        assert!(weak_stem(&[0.06; 8], &[1.0; 8]));
        let line = vec![Note::new("held", 0.0, 3.0, 58)];
        let pieces = vec![Note::new("fragment", 0.0, 0.1, 58); 16];
        assert!(prefer_mix(&pieces, &line));
        assert!(!prefer_mix(&line, &pieces));
        assert!(!prefer_mix(&line, &line));
        assert!(!prefer_mix(&[], &pieces[..1]));
    }
}

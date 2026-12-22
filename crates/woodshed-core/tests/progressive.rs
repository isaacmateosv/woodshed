//! Progressive-metal stress tests: what a Dream Theater song throws at the analysis. Fast
//! alternate-picked runs, sextuplets and sweeps, harmonised runs, guitar and keys in unison,
//! chromatic passages, odd meters, tempo and key changes, seven-string guitar and six-string bass.
//! The material is written here (no recordings): it reproduces the difficulty, not any song.

use woodshed_core::chordlesson::build_chord_lesson;
use woodshed_core::fretboard::{assign_fingering, fingering_problems, tuning_by_id};
use woodshed_core::song::{key_sections, song_key, song_story_in};
use woodshed_core::strumsynth::{StrumDir, StrumEvent, StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::theory::Quality;
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe};
use woodshed_core::types::{BeatGrid, Chord, ChordQuality, Instrument, Note, Part, Settings, Transcription};

type Line = Vec<(f64, f64, i32)>;

fn render(line: &[(f64, f64, i32)], inst: Instrument, gain: f64, tag: &str) -> Vec<f32> {
    let notes: Vec<Note> = line.iter().enumerate().map(|(i, &(t, d, p))| Note::new(format!("{tag}{i}"), t, d, p)).collect();
    let o = RenderOptions {
        from: Some(0.0),
        to: Some(line.iter().map(|l| l.0 + l.1).fold(1.0, f64::max) + 0.5),
        instrument: inst,
        drive: if inst == Instrument::Guitar { 0.6 } else { 0.2 },
        sustain_db: 14.0,
        gain,
        ..RenderOptions::new(ANALYSIS_SR)
    };
    render_notes(&notes, &o)
}

fn mix(parts: &[&[f32]]) -> Vec<f32> {
    let n = parts.iter().map(|p| p.len()).max().unwrap_or(0);
    (0..n).map(|i| parts.iter().map(|p| p.get(i).copied().unwrap_or(0.0)).sum()).collect()
}

fn run(samples: &[f32], part: Part, tuning: &str) -> Transcription {
    run_stem(samples, part, tuning, false)
}

fn run_stem(samples: &[f32], part: Part, tuning: &str, stem: bool) -> Transcription {
    let mut settings = Settings::for_part(part);
    settings.tuning = tuning.into();
    settings.stem = stem;
    let input = TranscribeInput { samples, settings, title: "prog".into(), id: "prog".into(), created: 0.0 };
    transcribe(&input, &mut |_, _| {})
}

/// Share of the reference notes found: onset within `tol` seconds and the exact pitch.
fn recall(reference: &[(f64, f64, i32)], got: &[Note], tol: f64) -> f64 {
    let hit = reference.iter().filter(|&&(t, _, p)| got.iter().any(|n| (n.t - t).abs() < tol && n.p == p)).count();
    hit as f64 / reference.len().max(1) as f64
}

/// Share of transcribed notes that match nothing in the reference (made-up notes).
fn invented(reference: &[(f64, f64, i32)], got: &[Note], tol: f64) -> f64 {
    let bad = got.iter().filter(|n| !reference.iter().any(|&(t, _, p)| (n.t - t).abs() < tol && n.p == p)).count();
    bad as f64 / got.len().max(1) as f64
}

/// Fingers the transcription on `tuning` and returns the auditor's complaints.
fn playable(tr: &Transcription, tuning: &str) -> Vec<String> {
    let t = tuning_by_id(tuning);
    let mut notes = tr.notes.clone();
    assign_fingering(&mut notes, &t);
    let mut out = fingering_problems(&notes, &t);
    if let Some(h) = &tr.harmony {
        let mut h = h.clone();
        assign_fingering(&mut h, &t);
        out.extend(fingering_problems(&h, &t));
    }
    out
}

/// One note per step from `start`, through the pitches given.
fn line_of(pitches: &[i32], start: f64, step: f64) -> Line {
    pitches.iter().enumerate().map(|(k, &p)| (start + k as f64 * step, step * 0.92, p)).collect()
}

/// E minor, three notes per string from the low E: E F♯ G, A B C, D E F♯, G A B, B C D, E F♯ G
const E_MINOR_3NPS: [i32; 18] = [40, 42, 43, 45, 47, 48, 50, 52, 54, 55, 57, 59, 59, 60, 62, 64, 66, 67];

fn up_and_down(lo: i32, scale: &[i32]) -> Vec<i32> {
    let mut v: Vec<i32> = scale.iter().map(|p| p + lo).collect();
    v.dedup();
    let down: Vec<i32> = v.iter().rev().skip(1).copied().collect();
    v.extend(down);
    v
}

fn report(name: &str, reference: &[(f64, f64, i32)], tr: &Transcription, tol: f64) -> (f64, f64) {
    let (r, i) = (recall(reference, &tr.notes, tol), invented(reference, &tr.notes, tol));
    eprintln!("{name}: {} notes in, {} out, found {:.0}%, made up {:.0}%", reference.len(), tr.notes.len(), r * 100.0, i * 100.0);
    (r, i)
}

/// With WOODSHED_PROG_DUMP=dir, writes the test audio there to open in the app.
fn dump(name: &str, x: &[f32]) {
    let Some(dir) = std::env::var_os("WOODSHED_PROG_DUMP") else { return };
    let spec =
        hound::WavSpec { channels: 1, sample_rate: ANALYSIS_SR as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(std::path::Path::new(&dir).join(format!("{name}.wav")), spec).expect("writes");
    let peak = x.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    for v in x {
        w.write_sample((v / peak * 0.8 * 32767.0) as i16).expect("writes");
    }
    w.finalize().expect("writes");
}

// ---------------------------------------------------------------- lead lines

#[test]
fn alternate_picked_sixteenths_at_180_bpm() {
    // twelve notes a second up two octaves of E minor and back, from the 12th fret register
    let line = line_of(&up_and_down(12, &E_MINOR_3NPS), 0.4, 60.0 / 180.0 / 4.0);
    let tr = run(&render(&line, Instrument::Guitar, 0.5, "a"), Part::Lead, "std");
    let (r, i) = report("16ths @180", &line, &tr, 0.04);
    assert!(r >= 0.8, "found {:.0}%", r * 100.0);
    assert!(i <= 0.15, "made up {:.0}%", i * 100.0);
    let bad = playable(&tr, "std");
    assert!(bad.is_empty(), "{bad:?}");
    assert!(tr.harmony.is_none(), "one guitar grew a second line");
}

#[test]
fn sextuplets_at_140_bpm() {
    // fourteen notes a second: a descending six-note pattern sequenced down the scale (a
    // Petrucci-style cell: 6 notes, step down one scale degree, repeat)
    let scale: Vec<i32> = [0, 2, 3, 5, 7, 8, 10, 12, 14, 15, 17, 19, 20, 22, 24].iter().map(|d| d + 57).collect();
    let mut pitches = Vec::new();
    for start in (0..8).rev() {
        for k in [5usize, 4, 3, 2, 1, 0] {
            pitches.push(scale[start + k]);
        }
    }
    let line = line_of(&pitches, 0.4, 60.0 / 140.0 / 6.0);
    let tr = run(&render(&line, Instrument::Guitar, 0.5, "s"), Part::Lead, "std");
    let (r, i) = report("sextuplets @140", &line, &tr, 0.035);
    assert!(r >= 0.75, "found {:.0}%", r * 100.0);
    assert!(i <= 0.2, "made up {:.0}%", i * 100.0);
    let bad = playable(&tr, "std");
    assert!(bad.is_empty(), "{bad:?}");
    assert!(tr.harmony.is_none(), "one guitar grew a second line");
}

#[test]
fn sweep_arpeggios_stay_one_line() {
    // A minor, E major, F major, G major five-string sweeps up and down, 16th triplets at 120
    let shapes: [[i32; 7]; 4] =
        [[57, 60, 64, 69, 72, 76, 81], [56, 59, 64, 68, 71, 76, 80], [57, 60, 65, 69, 72, 77, 81], [59, 62, 67, 71, 74, 79, 83]];
    let mut pitches = Vec::new();
    for s in shapes {
        pitches.extend(s.iter());
        pitches.extend(s.iter().rev().skip(1).take(5));
    }
    let line = line_of(&pitches, 0.4, 60.0 / 120.0 / 6.0);
    let tr = run(&render(&line, Instrument::Guitar, 0.5, "w"), Part::Lead, "std");
    let (r, i) = report("sweeps", &line, &tr, 0.04);
    assert!(r >= 0.7, "found {:.0}%", r * 100.0);
    assert!(i <= 0.2, "made up {:.0}%", i * 100.0);
    let bad = playable(&tr, "std");
    assert!(bad.is_empty(), "{bad:?}");
    assert!(tr.harmony.is_none(), "a sweep's chord tones are not a second guitar");
}

#[test]
fn chromatic_runs_are_not_harmony() {
    // the chromatic "spider" lick: four frets per string climbing, then a half-step sequence down
    let mut pitches: Vec<i32> = (0..20).map(|k| 52 + k).collect();
    pitches.extend((0..16).map(|k| 71 - k));
    let line = line_of(&pitches, 0.4, 60.0 / 160.0 / 4.0);
    let tr = run(&render(&line, Instrument::Guitar, 0.5, "c"), Part::Lead, "std");
    let (r, i) = report("chromatic @160", &line, &tr, 0.04);
    assert!(r >= 0.75, "found {:.0}%", r * 100.0);
    assert!(i <= 0.2, "made up {:.0}%", i * 100.0);
    assert!(playable(&tr, "std").is_empty());
    assert!(tr.harmony.is_none(), "a chromatic run is one guitar");
}

#[test]
fn harmonised_sixteenths_in_thirds() {
    // the twin-lead run at full speed: 16ths at 150 BPM, the second guitar a diatonic third below
    let scale: [i32; 16] = [64, 66, 67, 69, 71, 72, 74, 76, 78, 79, 81, 83, 84, 86, 88, 90];
    let degrees: Vec<usize> =
        [2, 3, 4, 5, 6, 5, 4, 3, 4, 5, 6, 7, 8, 7, 6, 5, 6, 7, 8, 9, 10, 9, 8, 7, 8, 9, 10, 11, 12, 11, 10, 9].to_vec();
    let step = 60.0 / 150.0 / 4.0;
    let upper = line_of(&degrees.iter().map(|&d| scale[d]).collect::<Vec<_>>(), 0.4, step);
    let lower = line_of(&degrees.iter().map(|&d| scale[d - 2]).collect::<Vec<_>>(), 0.4, step);
    let tr = run(&mix(&[&render(&upper, Instrument::Guitar, 0.5, "u"), &render(&lower, Instrument::Guitar, 0.5, "l")]), Part::Lead, "std");
    let h = tr.harmony.as_deref().unwrap_or(&[]);
    let (fu, fl) = (recall(&upper, &tr.notes, 0.04), recall(&lower, h, 0.04));
    eprintln!("harmonised 16ths: upper {:.0}% lower {:.0}% ({} + {} notes)", fu * 100.0, fl * 100.0, tr.notes.len(), h.len());
    assert!(fu >= 0.7, "Guitar 1 found {:.0}%", fu * 100.0);
    assert!(fl >= 0.6, "Guitar 2 found {:.0}%", fl * 100.0);
    let bad = playable(&tr, "std");
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn guitar_and_keys_in_octave_unison_are_one_line() {
    // the guitar-and-keyboard unison: the same run, the synth an octave above
    let pitches = up_and_down(12, &E_MINOR_3NPS[..12]);
    let gtr = line_of(&pitches, 0.4, 60.0 / 160.0 / 4.0);
    let keys: Line = gtr.iter().map(|&(t, d, p)| (t, d, p + 12)).collect();
    let tr = run(&mix(&[&render(&gtr, Instrument::Guitar, 0.5, "g"), &render(&keys, Instrument::Bass, 0.25, "k")]), Part::Lead, "std");
    let both: Line = gtr.iter().chain(keys.iter()).copied().collect();
    let (r, _) = report("octave unison", &gtr, &tr, 0.04);
    let either = recall(&gtr, &tr.notes, 0.04).max(recall(&keys, &tr.notes, 0.04));
    eprintln!("octave unison: guitar {:.0}%, either octave {:.0}%", r * 100.0, either * 100.0);
    assert!(invented(&both, &tr.notes, 0.04) <= 0.2);
    assert!(tr.harmony.is_none(), "an octave unison is one line, not twin guitars");
}

#[test]
fn tempo_change_keeps_the_notes() {
    // ten bars of eighths at 120 (20 s), then the band jumps to 168 for fourteen (20 s)
    let a: Vec<i32> = [64, 67, 69, 71, 69, 67, 64, 62].to_vec();
    let first = line_of(&a.repeat(10), 0.4, 0.25);
    let t1 = first.last().unwrap().0 + 0.25;
    let second = line_of(&a.repeat(14).iter().map(|p| p + 5).collect::<Vec<_>>(), t1, 60.0 / 168.0 / 2.0);
    let all: Line = first.iter().chain(second.iter()).copied().collect();
    let tr = run(&render(&all, Instrument::Guitar, 0.5, "t"), Part::Lead, "std");
    let r1 = recall(&first, &tr.notes, 0.04);
    let r2 = recall(&second, &tr.notes, 0.04);
    eprintln!("tempo change: 120 BPM half {:.0}%, 168 BPM half {:.0}%, grid {:.1} BPM", r1 * 100.0, r2 * 100.0, tr.grid.bpm);
    assert!(r1 >= 0.85 && r2 >= 0.85);
    // the beat grid follows the band: half a second apart, then 60/168 s, each beat on a note
    let gaps = |from: f64, to: f64| -> f64 {
        let b: Vec<f64> = tr.grid.beats.iter().copied().filter(|&b| b >= from && b <= to).collect();
        let mut d: Vec<f64> = b.windows(2).map(|w| w[1] - w[0]).collect();
        d.sort_by(f64::total_cmp);
        d[d.len() / 2]
    };
    let (g1, g2) = (gaps(1.0, t1 - 1.0), gaps(t1 + 1.0, t1 + 9.0));
    eprintln!("tempo change: beats every {g1:.3}s then {g2:.3}s");
    assert!((g1 - 0.5).abs() < 0.02, "first section beat {g1:.3}s");
    assert!((g2 - 60.0 / 168.0).abs() < 0.015, "second section beat {g2:.3}s");
    let on_note = |b: f64| all.iter().any(|&(t, _, _)| (t - b).abs() < 0.03);
    let inside: Vec<f64> = tr.grid.beats.iter().copied().filter(|&b| b > 0.5 && b < all.last().unwrap().0).collect();
    let share = inside.iter().filter(|&&b| on_note(b)).count() as f64 / inside.len() as f64;
    assert!(share >= 0.9, "{:.0}% of beats on a note", share * 100.0);
}

// ---------------------------------------------------------------- the band: chords, meter, keys

fn chord(t: f64, d: f64, root: i32, q: ChordQuality) -> Chord {
    let mut c = Chord::new(t, d, root, q);
    c.conf = 1.0;
    c
}

/// Strums: a downstroke on every eighth, loud on the `accents` (eighth-note positions counted
/// from each chord's start; one chord per bar).
fn strums(chords: &[Chord], eighth: f64, accents: &[usize]) -> Vec<StrumEvent> {
    let mut out = Vec::new();
    for c in chords {
        let n = (c.d / eighth).round() as usize;
        for k in 0..n {
            let acc = accents.contains(&k);
            out.push(StrumEvent { t: c.t + k as f64 * eighth, dir: StrumDir::Down, acc: Some(if acc { 0.9 } else { 0.35 }) });
        }
    }
    out
}

fn band(chords: &[Chord], eighth: f64, accents: &[usize], tuning: &str, bass_low: i32) -> Vec<f32> {
    let t = tuning_by_id(tuning);
    let end = chords.last().map_or(1.0, |c| c.t + c.d) + 0.5;
    let gtr = render_strums(
        chords,
        &strums(chords, eighth, accents),
        &t,
        &StrumRenderOptions { to: Some(end), ..StrumRenderOptions::new(ANALYSIS_SR) },
    );
    // the bass doubles the root on every accent, in the low register (B0 on a six-string)
    let mut bass: Line = Vec::new();
    for c in chords {
        let n = (c.d / eighth).round() as usize;
        let root = bass_low + (c.root - bass_low).rem_euclid(12);
        for k in 0..n {
            if accents.contains(&k) {
                bass.push((c.t + k as f64 * eighth, eighth * 0.9, root));
            }
        }
    }
    let b = render(&bass, Instrument::Bass, 0.45, "b");
    mix(&[&gtr, &b])
}

/// Share of reference time where the transcription names the same root and major/minor family.
fn chord_agreement(reference: &[Chord], got: &[Chord]) -> f64 {
    let fam = |q: ChordQuality| match q {
        ChordQuality::Min | ChordQuality::Min7 => 1,
        ChordQuality::N => 9,
        _ => 0,
    };
    let (mut ok, mut all) = (0.0f64, 0.0f64);
    let mut t = reference[0].t + 0.05;
    let end = reference.last().map_or(0.0, |c| c.t + c.d);
    while t < end {
        let want = reference.iter().find(|c| t >= c.t && t < c.t + c.d);
        let have = got.iter().find(|c| t >= c.t && t < c.t + c.d);
        if let Some(w) = want {
            all += 1.0;
            if have.is_some_and(|h| h.root == w.root && (fam(h.q) == fam(w.q) || w.q == ChordQuality::Five || h.q == ChordQuality::Five)) {
                ok += 1.0;
            }
        }
        t += 0.05;
    }
    ok / all.max(1.0)
}

fn progression(spec: &[(i32, ChordQuality)], start: f64, bar: f64, passes: usize) -> Vec<Chord> {
    (0..passes * spec.len()).map(|k| chord(start + k as f64 * bar, bar, spec[k % spec.len()].0, spec[k % spec.len()].1)).collect()
}

#[test]
fn a_riff_in_seven_eight() {
    // 7/8 at 180 (eighth = 1/6 s), grouped 2+2+3: Em – C – D – B
    let eighth = 60.0 / 180.0 / 2.0;
    use ChordQuality::*;
    let chords = progression(&[(4, Min), (0, Maj), (2, Maj), (11, Maj)], 0.3, 7.0 * eighth, 6);
    let audio = band(&chords, eighth, &[0, 2, 4], "std", 28);
    dump("seven-eight", &audio);
    let tr = run(&audio, Part::Rhythm, "std");
    let got = tr.chords.clone().unwrap_or_default();
    let agree = chord_agreement(&chords, &got);
    let g = &tr.grid;
    eprintln!("7/8: chords agree {:.0}%, grid {:.1} BPM, {}/{} grouped {:?}", agree * 100.0, g.bpm, g.beats_per_bar, g.beat_unit, g.groups);
    assert!(agree >= 0.85, "chords agree {:.0}%", agree * 100.0);
    // counted in eighths, seven to the bar, 2+2+3, the bar starting where the chords change
    assert_eq!((g.beats_per_bar, g.beat_unit), (7, 8));
    assert_eq!(g.groups, [2, 2, 3]);
    assert!((g.bpm - 360.0).abs() < 8.0, "♪ = {}", g.bpm);
    let downbeats: Vec<f64> = g.beats.iter().skip(g.downbeat).step_by(7).copied().collect();
    let on_bar = chords.iter().filter(|c| downbeats.iter().any(|b| (b - c.t).abs() < 0.04)).count();
    assert!(on_bar as f64 >= 0.9 * chords.len() as f64, "{on_bar} of {} bars start on a downbeat", chords.len());
    let cl = build_chord_lesson(&tr, &Default::default());
    let lens: Vec<f64> = cl.bars.iter().skip(1).take(8).map(|b| (b.t1 - b.t0) / eighth).collect();
    assert!(lens.iter().all(|l| (l - 7.0).abs() < 0.3), "bars of {lens:.2?} eighths");
    let story = song_story_in(&cl, Part::Rhythm, &got, &[]).expect("a story");
    assert!(story.job[0].contains("1-2, 1-2, 1-2-3"), "{:?}", story.job);
    let key = song_key(&[&tr]).expect("a key");
    assert_eq!((key.tonic, key.quality), (4, Quality::Minor), "{key:?}");
}

/// Bars of `beats` quarter notes at `bpm`, a chord per bar, a downstroke per beat with the bass on
/// beat one: the meter must come out as `beats` per bar.
fn meter_case(beats: usize, bpm: f64) -> (usize, f64, BeatGrid) {
    use ChordQuality::*;
    let q = 60.0 / bpm;
    let chords = progression(&[(9, Min), (5, Maj), (7, Maj), (4, Maj), (9, Min), (2, Min), (0, Maj), (4, Maj)], 0.3, beats as f64 * q, 2);
    let accents: Vec<usize> = (0..beats * 2).step_by(2).collect();
    let tr = run(&band(&chords, q / 2.0, &accents, "std", 28), Part::Rhythm, "std");
    let got = tr.chords.clone().unwrap_or_default();
    (tr.grid.beats_per_bar, chord_agreement(&chords, &got), tr.grid)
}

#[test]
fn odd_meters_are_counted() {
    for (beats, bpm) in [(3, 150.0), (5, 140.0), (7, 160.0), (4, 120.0)] {
        let (bpb, agree, grid) = meter_case(beats, bpm);
        eprintln!("{beats}/4 at {bpm}: counted {bpb} per bar ({:.1} BPM), chords agree {:.0}%", grid.bpm, agree * 100.0);
        assert_eq!(bpb, beats, "{beats}/4 counted in {bpb}");
        assert!(agree >= 0.7, "{beats}/4 chords agree {:.0}%", agree * 100.0);
    }
}

#[test]
fn a_key_change_is_told() {
    // eight bars in E minor, then up to G minor (a minor third, a favourite prog modulation)
    use ChordQuality::*;
    let bar = 2.0;
    let a = progression(&[(4, Min), (0, Maj), (2, Maj), (4, Min)], 0.3, bar, 3);
    let b = progression(&[(7, Min), (3, Maj), (5, Maj), (7, Min)], 0.3 + 12.0 * bar, bar, 3);
    let all: Vec<Chord> = a.iter().chain(b.iter()).cloned().collect();
    let audio = band(&all, bar / 8.0, &[0, 2, 4, 6], "std", 28);
    dump("modulation", &audio);
    let tr = run(&audio, Part::Rhythm, "std");
    let got = tr.chords.clone().unwrap_or_default();
    eprintln!("modulation: chords agree {:.0}%", chord_agreement(&all, &got) * 100.0);
    let sections = key_sections(&got, &tr.grid);
    eprintln!("modulation sections: {sections:?}");
    assert_eq!(sections.len(), 2, "{sections:?}");
    assert_eq!((sections[0].tonic, sections[0].quality, sections[1].tonic, sections[1].quality), (4, Quality::Minor, 7, Quality::Minor));
    assert!((sections[1].t - 24.3).abs() < 2.5, "the change at {:.1}s", sections[1].t);
    let story = song_story_in(&build_chord_lesson(&tr, &Default::default()), Part::Rhythm, &got, &sections).expect("a story");
    eprintln!("modulation story: key {} | {} | caution {:?} | theory {:?}", story.key, story.story, story.caution, story.theory);
    let text = format!("{} {} {}", story.key, story.story, story.caution.clone().unwrap_or_default()).to_lowercase();
    assert!(text.contains("g minor") && text.contains("e minor"), "the change of key goes unmentioned: {text}");
}

#[test]
fn seven_string_riff_in_low_b() {
    // B5 – C5 – A5 – G5 chugs on the low B string of a seven-string, 16ths at 140
    use ChordQuality::*;
    let eighth = 60.0 / 140.0 / 2.0;
    let chords = progression(&[(11, Five), (0, Five), (9, Five), (7, Five)], 0.3, 8.0 * eighth, 3);
    let tr = run(&band(&chords, eighth, &[0, 1, 2, 3, 4, 5, 6, 7], "7std", 23), Part::Rhythm, "7std");
    let got = tr.chords.clone().unwrap_or_default();
    let agree = chord_agreement(&chords, &got);
    eprintln!("7-string: chords agree {:.0}%", agree * 100.0);
    assert!(agree >= 0.7, "chords agree {:.0}%", agree * 100.0);
    let lesson = build_chord_lesson(&tr, &Default::default());
    let shapes = serde_json::to_string(&lesson).unwrap();
    assert!(!shapes.is_empty());
}

#[test]
fn six_string_bass_low_b_line() {
    // a bass line that dives to the low B of a five/six-string and climbs to the high C string
    let pitches: Vec<i32> = [23, 23, 30, 35, 28, 35, 40, 47, 52, 55, 59, 60, 59, 55, 47, 35].to_vec();
    let line = line_of(&pitches, 0.4, 60.0 / 140.0 / 2.0);
    let settings_tr = run_stem(&render(&line, Instrument::Bass, 0.6, "B"), Part::Bass, "bass6", true);
    let (r, _) = report("6-string bass", &line, &settings_tr, 0.05);
    let low = recall(&line[..2], &settings_tr.notes, 0.05);
    eprintln!("6-string bass: low B found {:.0}%", low * 100.0);
    assert!(r >= 0.7, "found {:.0}%", r * 100.0);
    let bad = playable(&settings_tr, "bass6");
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn a_bar_of_five_is_charted_in_five() {
    use ChordQuality::*;
    let q = 60.0 / 140.0;
    let chords = progression(&[(9, Min), (5, Maj), (7, Maj), (4, Maj)], 0.3, 5.0 * q, 3);
    let accents: Vec<usize> = (0..10).step_by(2).collect();
    let tr = run(&band(&chords, q / 2.0, &accents, "std", 28), Part::Rhythm, "std");
    let cl = build_chord_lesson(&tr, &Default::default());
    let lens: Vec<f64> = cl.bars.iter().skip(1).take(6).map(|b| (b.t1 - b.t0) / q).collect();
    eprintln!("5/4 chart: bars of {lens:.2?} beats; strum {:?}", cl.strum.first().map(|s| (&s.slots, s.per_beat)));
    assert!(lens.iter().all(|l| (l - 5.0).abs() < 0.3), "{lens:?}");
    if let Some(s) = cl.strum.first() {
        assert_eq!(s.slots.len(), 5 * s.per_beat, "one bar of strums has five beats");
    }
}

#[test]
fn seven_string_chords_get_shapes() {
    use woodshed_core::chordshapes::{chord_shape, shape_pitches};
    let t = tuning_by_id("7std");
    for (root, q) in [(9, ChordQuality::Min), (0, ChordQuality::Maj), (4, ChordQuality::Maj), (7, ChordQuality::Seven)] {
        let sh = chord_shape(root, q, &t).expect("a shape on a seven-string");
        assert_eq!(sh.frets.len(), 7);
        assert_eq!(sh.frets[0], None, "the low B is left out");
        let pcs: Vec<i32> = shape_pitches(&sh, &t).into_iter().flatten().map(|p| p.rem_euclid(12)).collect();
        assert!(pcs.contains(&root), "{root} {q:?}: {pcs:?}");
    }
}

#[test]
fn uneven_bars_are_counted_in_eighths() {
    use ChordQuality::*;
    // (eighths per bar, accented eighths, eighths a minute, grouping)
    let cases: [(usize, &[usize], f64, &[usize]); 3] =
        [(7, &[0, 3, 5], 340.0, &[3, 2, 2]), (5, &[0, 3], 300.0, &[3, 2]), (11, &[0, 2, 4, 6, 8], 400.0, &[2, 2, 2, 2, 3])];
    for (m, accents, rate, groups) in cases {
        let eighth = 60.0 / rate;
        let chords = progression(&[(9, Min), (5, Maj), (0, Maj), (7, Maj)], 0.3, m as f64 * eighth, 6);
        let tr = run(&band(&chords, eighth, accents, "std", 28), Part::Rhythm, "std");
        let g = &tr.grid;
        let agree = chord_agreement(&chords, tr.chords.as_deref().unwrap_or(&[]));
        eprintln!(
            "{m}/8 at ♪={rate}: counted {}/{} {:?}, ♪ = {:.0}, chords agree {:.0}%",
            g.beats_per_bar,
            g.beat_unit,
            g.groups,
            g.bpm,
            agree * 100.0
        );
        assert_eq!((g.beats_per_bar, g.beat_unit), (m, 8), "{m}/8");
        assert_eq!(g.groups, groups, "{m}/8 grouping");
        assert!(agree >= 0.85, "{m}/8 chords agree {:.0}%", agree * 100.0);
    }
}

#[test]
fn a_solo_over_a_key_change_is_taught_in_both_keys() {
    use woodshed_core::lesson::build_lesson;
    use woodshed_core::types::{KeySection, Overrides};
    // four phrases of minor pentatonic licks in E minor, then four in G minor, a breath between
    let lick = |tonic: i32| -> Vec<i32> { [0, 3, 5, 7, 10, 12, 10, 7, 5, 3, 0, 3].iter().map(|d| tonic + d).collect() };
    let mut line: Line = Vec::new();
    let mut t = 0.4;
    for k in 0..8 {
        let tonic = if k < 4 { 64 } else { 67 };
        line.extend(line_of(&lick(tonic), t, 0.2));
        t += 12.0 * 0.2 + 0.8;
    }
    let change = line[48].0 - 0.4;
    let mut tr = run(&render(&line, Instrument::Guitar, 0.5, "k"), Part::Lead, "std");
    let ov = Overrides {
        tonic: Some(4),
        quality: Some(Quality::Minor),
        sections: vec![
            KeySection { t: 0.0, d: change, tonic: 4, quality: Quality::Minor },
            KeySection { t: change, d: 30.0, tonic: 7, quality: Quality::Minor },
        ],
        ..Default::default()
    };
    let lesson = build_lesson(&mut tr, &ov);
    assert!(lesson.phrases.len() >= 6, "{} phrases", lesson.phrases.len());
    for ph in &lesson.phrases {
        let k = ph.key.as_ref().unwrap_or(&lesson.key);
        let want = if ph.t0 < change { 4 } else { 7 };
        eprintln!("phrase at {:.1}s: {} {:?} · {} · degrees {:?}", ph.t0, k.tonic, k.quality, ph.scale.name, ph.degrees);
        assert_eq!((k.tonic, k.quality), (want, Quality::Minor), "phrase at {:.1}s", ph.t0);
        // each phrase starts on its own key's home note: degree 1, not ♭3 of the old key
        assert_eq!(ph.degrees[0], "1", "phrase at {:.1}s starts on {}", ph.t0, ph.degrees[0]);
    }
}

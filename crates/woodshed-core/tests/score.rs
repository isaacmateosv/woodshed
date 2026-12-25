//! Scoring against synthesised takes with known mistakes. The examples' own synth plays the
//! "student": a perfect take, then the same take with wrong notes, late notes, a laggy audio
//! interface and skipped notes. Each mistake must show up as itself, and nothing else.

use woodshed_core::demo::{demo_strums, example_transcription};
use woodshed_core::fretboard::{assign_fingering, tuning_by_id};
use woodshed_core::score::{TakeSetup, Verdict, score_take, transcribe_take};
use woodshed_core::song::clock_tenths;
use woodshed_core::strumsynth::{StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::theory::Quality;
use woodshed_core::transcribe::ANALYSIS_SR;
use woodshed_core::types::{Instrument, Note, Part, Transcription};

fn play(song: &Transcription, notes: &[Note]) -> Vec<f32> {
    let mut o = RenderOptions { from: Some(0.0), to: Some(song.duration), ..RenderOptions::new(ANALYSIS_SR) };
    if song.settings.part() == Part::Bass {
        o.instrument = Instrument::Bass;
        o.drive = 0.0;
        o.sustain_db = 20.0;
    }
    render_notes(notes, &o)
}

fn take_of(song: &Transcription, notes: &[Note]) -> Transcription {
    transcribe_take(&play(song, notes), song)
}

fn report(label: &str, s: &woodshed_core::score::Score) {
    eprintln!(
        "{label}: {} ({}) hits {} off-time {} wrong {} missed {} extra {} timing {:+.0}±{:.0} ms | {}",
        s.score, s.grade, s.hits, s.off_time, s.wrong, s.missed, s.extra, s.timing_mean_ms, s.timing_spread_ms, s.tip
    );
}

#[test]
fn lead_take_mistakes_are_named() {
    let song = example_transcription(Part::Lead);
    let setup = TakeSetup::default();

    let perfect = score_take(&song, &take_of(&song, &song.notes), &setup);
    report("lead perfect", &perfect);
    assert!(perfect.score >= 90, "a perfect take scores {}", perfect.score);
    assert!(perfect.timing_mean_ms.abs() < 25.0);

    // five picked notes a whole step off
    let mut wrong = song.notes.clone();
    let picked: Vec<usize> = (0..wrong.len()).filter(|&i| wrong[i].bend.is_none() && wrong[i].d > 0.2).take(5).collect();
    for &i in &picked {
        wrong[i].p += 2;
    }
    let s = score_take(&song, &take_of(&song, &wrong), &setup);
    report("lead wrong", &s);
    for &i in &picked {
        let v = s.notes.iter().find(|n| n.idx == i).unwrap().verdict;
        assert!(matches!(v, Verdict::Wrong | Verdict::Missed), "note {i} judged {v:?}");
    }
    assert!(s.score + 8 <= perfect.score, "wrong notes cost too little: {} vs {}", s.score, perfect.score);
    assert!(s.tip.contains("wrong"), "tip: {}", s.tip);

    // everything 90 ms late: off-time, and the tip says behind the beat
    let mut late = song.notes.clone();
    late.iter_mut().for_each(|n| n.t += 0.09);
    let late_take = take_of(&song, &late);
    let s = score_take(&song, &late_take, &setup);
    report("lead late", &s);
    assert!((s.timing_mean_ms - 90.0).abs() < 25.0, "mean {}", s.timing_mean_ms);
    assert!(s.score < perfect.score);
    assert!(s.tip.contains("behind"), "tip: {}", s.tip);

    // the same take through an interface with 90 ms of measured latency is a good take
    let s = score_take(&song, &late_take, &TakeSetup { latency: 0.09, ..setup.clone() });
    report("lead late, latency removed", &s);
    assert!(s.score + 5 >= perfect.score, "latency not removed: {}", s.score);

    // every third note skipped
    let skipped: Vec<Note> = song.notes.iter().enumerate().filter(|(i, _)| i % 3 != 1).map(|(_, n)| n.clone()).collect();
    let s = score_take(&song, &take_of(&song, &skipped), &setup);
    report("lead skipped", &s);
    let should_miss = song.notes.len() / 3;
    assert!(s.missed + 3 >= should_miss, "missed {} of {should_miss}", s.missed);
    assert!(s.score <= 75);
}

#[test]
fn bass_take_scores() {
    let song = example_transcription(Part::Bass);
    let setup = TakeSetup::default();
    let perfect = score_take(&song, &take_of(&song, &song.notes), &setup);
    report("bass perfect", &perfect);
    assert!(perfect.score >= 90);
    let mut wrong = song.notes.clone();
    for n in wrong.iter_mut().step_by(6) {
        n.p += 1; // a half step off on every bar's first note
    }
    let s = score_take(&song, &take_of(&song, &wrong), &setup);
    report("bass wrong", &s);
    assert!(s.wrong + s.missed >= 6, "{} wrong", s.wrong);

    // wrong on the lowest string: a bass has four strings, so that is string 4
    let mut song = song;
    assign_fingering(&mut song.notes, &tuning_by_id("bass"));
    let mut wrong = song.notes.clone();
    wrong.iter_mut().filter(|n| n.string == Some(0)).for_each(|n| n.p += 4);
    let s = score_take(&song, &take_of(&song, &wrong), &setup);
    report("bass wrong on the low string", &s);
    let first = &song.notes[s.notes.iter().find(|n| n.verdict == Verdict::Wrong).expect("a wrong note").idx];
    let place = format!("{} (string 4, fret {})", clock_tenths(first.t), first.fret.unwrap());
    assert!(s.tip.contains(&place), "expected {place} in the tip: {}", s.tip);
}

#[test]
fn rhythm_take_scores() {
    let song = example_transcription(Part::Rhythm);
    let chords = song.chords.clone().unwrap();
    let strum_o = StrumRenderOptions { to: Some(song.duration), ..StrumRenderOptions::new(ANALYSIS_SR) };
    let x = render_strums(&chords, &demo_strums(&chords), &tuning_by_id("std"), &strum_o);
    let s = score_take(&song, &transcribe_take(&x, &song), &TakeSetup::default());
    report("rhythm perfect", &s);
    assert!(s.score >= 85, "{}", s.score);
    assert!(s.chords_right.unwrap() >= 0.85);

    // the wrong chord in bars 2 and 6 (F played as Fm)
    let mut bad = chords.clone();
    for k in [1, 5] {
        bad[k].q = woodshed_core::types::ChordQuality::Min;
    }
    let x = render_strums(&bad, &demo_strums(&bad), &tuning_by_id("std"), &strum_o);
    let s2 = score_take(&song, &transcribe_take(&x, &song), &TakeSetup::default());
    report("rhythm wrong chords", &s2);
    assert!(s2.chords_right.unwrap() <= s.chords_right.unwrap() - 0.2);

    // the tip calls a chord what the chart calls it: the same one is C♯ in A major, D♭ in A♭ major
    let (mut song, mut take) = (song.clone(), transcribe_take(&x, &song));
    for c in song.chords.iter_mut().chain(take.chords.iter_mut()).flatten() {
        c.root = (c.root + 8).rem_euclid(12);
        c.bass = c.bass.map(|b| (b + 8).rem_euclid(12));
    }
    for (tonic, name) in [(9, "C♯"), (8, "D♭")] {
        let s = score_take(&song, &take, &TakeSetup { key: Some((tonic, Quality::Major)), ..TakeSetup::default() });
        report("rhythm, moved", &s);
        assert!(s.tip.contains(&format!("the chart says {name} ")), "expected {name}: {}", s.tip);
    }
}

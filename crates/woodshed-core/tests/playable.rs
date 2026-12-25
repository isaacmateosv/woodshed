//! Every fingering Woodshed shows must be playable by a human hand.
//!
//! `fingering_problems` is the oracle: it knows nothing about the optimiser, only about hands
//! (reach per position, how fast a hand can shift, one note per string at a time, legato stays
//! under the fingers). Set WOODSHED_AUDIT to a colon-separated list of `.woodshed.json` or
//! transcription files to audit real material too.

mod common;

use common::load_golden;
use woodshed_core::fretboard::{assign_fingering, finger_for, fingering_problems, is_bass, reach, tuning_by_id};
use woodshed_core::types::{Articulation, Note, Transcription};

struct Audit {
    problems: Vec<String>,
    notes: usize,
    picked: usize,
    legato: usize,
}

fn refinger(notes: &mut [Note], tuning: &str) -> Audit {
    let t = tuning_by_id(tuning);
    for n in notes.iter_mut() {
        if !n.locked {
            n.string = None;
            n.fret = None;
        }
    }
    let legato = |n: &Note| matches!(n.art, Articulation::Hammer | Articulation::Pull | Articulation::Legato | Articulation::Slide);
    let before = notes.iter().filter(|n| legato(n)).count();
    assign_fingering(notes, &t);
    let after = notes.iter().filter(|n| legato(n)).count();
    Audit { problems: fingering_problems(notes, &t), notes: notes.len(), picked: before - after, legato: before }
}

fn audit(name: &str) -> Audit {
    let text = if name.contains('/') { std::fs::read_to_string(name).expect("reads") } else { load_golden(name) };
    let mut tr: Transcription = serde_json::from_str(&text).expect("parses");
    refinger(&mut tr.notes, &tr.settings.tuning)
}

const GOLDENS: [&str; 4] =
    ["lead.transcription.json", "lead.example.transcription.json", "bass.transcription.json", "bass.example.transcription.json"];

#[test]
fn every_golden_transcription_gets_a_playable_fingering() {
    let extra = std::env::var("WOODSHED_AUDIT").unwrap_or_default();
    let names: Vec<&str> = GOLDENS.iter().copied().chain(extra.split(':').filter(|s| !s.is_empty())).collect();
    let mut bad = Vec::new();
    for name in names {
        let a = audit(name);
        println!("{name}: {} notes, {} problems, {}/{} legato notes had to be picked", a.notes, a.problems.len(), a.picked, a.legato);
        for x in a.problems.iter().take(12) {
            println!("   {x}");
        }
        if !a.problems.is_empty() {
            bad.push(name.to_string());
        }
        // honouring the ear matters: the optimiser may not dodge the rules by picking everything
        assert!(a.picked * 4 <= a.legato.max(1), "{name}: {} of {} legato notes turned into picked notes", a.picked, a.legato);
    }
    assert!(bad.is_empty(), "unplayable fingerings in {bad:?}");
}

fn note(t: f64, d: f64, p: i32, art: Articulation) -> Note {
    serde_json::from_value(serde_json::json!({ "id": format!("n{t}"), "t": t, "d": d, "p": p, "vel": 0.8, "conf": 1.0, "art": art }))
        .expect("note")
}

#[test]
fn a_hammer_on_stays_on_one_string_inside_the_hand() {
    // A2 → E3 "hammered" on a bass: seven frets on one string is past any hand, so the second
    // note goes on the next string (a hammer-on from nowhere) or is picked: never a 7-fret hammer
    let mut notes = vec![note(0.0, 0.2, 45, Articulation::Pick), note(0.2, 0.2, 52, Articulation::Hammer)];
    let a = refinger(&mut notes, "bass");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    // a whole step is a real hammer-on and stays one, on one string
    let mut notes = vec![note(0.0, 0.2, 45, Articulation::Pick), note(0.2, 0.2, 47, Articulation::Hammer)];
    let a = refinger(&mut notes, "bass");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert_eq!(notes[1].art, Articulation::Hammer);
    assert_eq!(notes[0].string, notes[1].string);
}

#[test]
fn a_pull_off_never_lands_on_another_string() {
    let mut notes =
        vec![note(0.0, 0.15, 69, Articulation::Pick), note(0.15, 0.15, 67, Articulation::Pull), note(0.3, 0.15, 64, Articulation::Pull)];
    let a = refinger(&mut notes, "std");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    for w in notes.windows(2) {
        if w[1].art == Articulation::Pull {
            assert_eq!(w[0].string, w[1].string, "pull-off across strings: {notes:?}");
        }
    }
}

#[test]
fn fast_runs_do_not_jump_across_the_neck() {
    // sixteenths at 140 bpm (107 ms) up a scale and straight back down a long way: every jump
    // the hand makes has to fit in one note
    let ps = [52, 54, 55, 57, 59, 60, 62, 64, 76, 74, 72, 71, 69, 67, 65, 64, 40, 43, 45, 47];
    let mut notes: Vec<Note> = ps.iter().enumerate().map(|(i, &p)| note(i as f64 * 0.107, 0.1, p, Articulation::Pick)).collect();
    let a = refinger(&mut notes, "std");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn chords_use_one_hand_shape() {
    // an E major barre at the 7th fret (A shape) played as one strum
    let ps = [52, 59, 64, 68, 71];
    let mut notes: Vec<Note> = ps.iter().enumerate().map(|(i, &p)| note(i as f64 * 0.005, 0.5, p, Articulation::Pick)).collect();
    let a = refinger(&mut notes, "std");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    let mut strings: Vec<usize> = notes.iter().filter_map(|n| n.string).collect();
    strings.sort();
    strings.dedup();
    assert_eq!(strings.len(), notes.len(), "two chord notes on one string: {notes:?}");
}

#[test]
fn nothing_goes_past_the_last_fret() {
    // the top of a 22-fret guitar and beyond: harmonics or the 24th at most, never past it
    let mut notes: Vec<Note> = (84..=92).enumerate().map(|(i, p)| note(i as f64 * 0.3, 0.25, p, Articulation::Pick)).collect();
    let a = refinger(&mut notes, "std");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn a_doubtful_tie_does_not_throw_the_hand_across_the_neck() {
    // The A minor box, up and down. Through an amplifier every note can sound tied to the one
    // before, and where that cannot be played it was picked: the hand has no reason to leave.
    use Articulation::*;
    let box5 = [57, 60, 62, 64, 67, 69, 67, 64, 62, 60, 57];
    let mut notes: Vec<Note> = (box5.iter().enumerate())
        .map(|(i, &p)| {
            note(
                i as f64 * 0.15,
                0.14,
                p,
                if i == 0 {
                    Pick
                } else if i < 6 {
                    Hammer
                } else {
                    Pull
                },
            )
        })
        .collect();
    let a = refinger(&mut notes, "std");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    let placed: Vec<_> = notes.iter().map(|n| (n.string, n.fret, n.hand)).collect();
    assert!(notes.iter().all(|n| n.hand.is_some() && n.hand == notes[0].hand), "{placed:?}");
}

#[test]
fn a_bass_line_stays_in_the_first_frets() {
    // eighths on C, up to G and back down: every bass player starts this at the third fret
    let ps = [36, 36, 36, 36, 43, 43, 41, 40];
    let mut notes: Vec<Note> = ps.iter().enumerate().map(|(i, &p)| note(i as f64 * 0.25, 0.23, p, Articulation::Pick)).collect();
    let a = refinger(&mut notes, "bass");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert_eq!((notes[0].string, notes[0].fret), (Some(1), Some(3)));
    assert!(notes.iter().all(|n| n.fret <= Some(5)), "{:?}", notes.iter().map(|n| (n.string, n.fret)).collect::<Vec<_>>());
}

/// The hand positions that come with a fingering: every fretted note within reach of its own.
fn hand_reaches(notes: &[Note], tuning: &str) {
    let bass = is_bass(&tuning_by_id(tuning));
    for n in notes {
        let f = n.fret.expect("fingered");
        match n.hand {
            None => assert!(f == 0 || n.art == Articulation::Tap, "{n:?}"),
            Some(p) => assert!(p >= 1 && p <= f && f - p <= reach(p, bass).1, "{tuning}: hand at {p}: {n:?}"),
        }
    }
}

#[test]
fn the_index_finger_sits_at_the_lowest_fret_it_has_to_cover() {
    // A minor pentatonic, box 1: index at the 5th fret, ring finger on the 7th, little on the 8th
    let mut notes: Vec<Note> =
        [57, 60, 62, 64, 67, 69, 72].iter().enumerate().map(|(k, &p)| note(0.25 * k as f64, 0.2, p, Articulation::Pick)).collect();
    assign_fingering(&mut notes, &tuning_by_id("std"));
    let low = notes.iter().filter_map(|n| n.fret).filter(|&f| f > 0).min();
    assert!(notes.iter().all(|n| n.hand == low), "{:?}", notes.iter().map(|n| (n.fret, n.hand)).collect::<Vec<_>>());
    assert_eq!([5, 6, 7, 8, 9].map(|f| finger_for(f, 5, false)), [1, 2, 3, 4, 4]);
    assert_eq!([1, 2, 3].map(|f| finger_for(f, 1, true)), [1, 2, 4], "low on a bass");
}

/// A tiny deterministic generator, so the property test needs no extra crate.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn pick(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn random_phrases_always_get_a_playable_fingering() {
    let arts = [
        Articulation::Pick,
        Articulation::Pick,
        Articulation::Pick,
        Articulation::Hammer,
        Articulation::Pull,
        Articulation::Slide,
        Articulation::Legato,
    ];
    for (tuning, lo, hi) in [("std", 40, 86), ("bass", 28, 60), ("dropd", 38, 84), ("bass5", 23, 60), ("7std", 35, 86), ("bass6", 23, 69)] {
        let mut rng = Lcg(0x5eed ^ lo as u64);
        for case in 0..300 {
            let mut t = 0.0;
            let mut p = lo + rng.pick((hi - lo) as u64) as i32;
            let mut notes = Vec::new();
            for _ in 0..(4 + rng.pick(20)) {
                // stepwise motion with the odd leap, at tempos from slow to shred
                let step = if rng.pick(6) == 0 { rng.pick(25) as i32 - 12 } else { rng.pick(7) as i32 - 3 };
                p = (p + step).clamp(lo, hi);
                let ioi = [0.06, 0.09, 0.12, 0.18, 0.25, 0.4][rng.pick(6) as usize];
                let art = arts[rng.pick(arts.len() as u64) as usize];
                notes.push(note(t, ioi * 0.9, p, art));
                t += ioi;
            }
            let a = refinger(&mut notes, tuning);
            assert!(a.problems.is_empty(), "{tuning} case {case}: {:?}\n{notes:?}", a.problems);
            hand_reaches(&notes, tuning);
        }
    }
}

#[test]
fn a_slide_keeps_one_finger_and_carries_the_position_even_into_a_pull() {
    use Articulation::*;
    let mut ns = [note(0.0, 0.3, 62, Pick), note(0.3, 0.25, 64, Slide), note(0.55, 0.2, 62, Pull)];
    assign_fingering(&mut ns, &tuning_by_id("std"));
    assert_eq!(ns[1].art, Slide);
    assert_eq!(ns[0].finger, ns[1].finger);
    assert_eq!(ns[0].hand.unwrap() + 2, ns[1].hand.unwrap());
    assert_eq!(ns[2].art, Pull);
    assert!(ns[2].finger < ns[1].finger);
    assert_eq!(ns[1].hand, ns[2].hand);
    assert!(ns.iter().all(|n| n.string == ns[0].string && n.fret > Some(0)));
}

#[test]
fn two_high_frets_in_a_legato_stretch_need_two_different_fingers() {
    use Articulation::*;
    let mut ns = [note(0.0, 0.1, 69, Pick), note(0.1, 0.1, 72, Hammer), note(0.2, 0.1, 73, Hammer)];
    for n in &mut ns {
        n.string = Some(5);
        n.fret = Some(n.p - 64);
        n.locked = true;
    }
    assign_fingering(&mut ns, &tuning_by_id("std"));
    assert_eq!(ns.each_ref().map(|n| n.hand), [Some(5); 3]);
    assert_eq!(ns.each_ref().map(|n| n.finger), [Some(1), Some(3), Some(4)]);
}

#[test]
fn a_bend_on_an_open_pitch_uses_a_supported_fretted_alternative() {
    let mut n = note(0.0, 0.4, 64, Articulation::Pick);
    n.bend = Some(2.0);
    assign_fingering(std::slice::from_mut(&mut n), &tuning_by_id("std"));
    assert_eq!((n.string, n.fret, n.finger), (Some(4), Some(5), Some(3)));
}

#[test]
fn an_isolated_fast_string_skip_does_not_turn_the_run_into_tapping() {
    use Articulation::*;
    let mut ns = [note(0.0, 0.1, 64, Pick), note(0.1, 0.1, 72, Pick), note(0.2, 0.1, 64, Pick)];
    woodshed_core::notes::refine_articulation(&mut ns, None);
    assert!(ns.iter().all(|n| n.art == Pick));
}

#[test]
fn a_slide_cannot_start_on_an_open_string_or_across_a_rest() {
    use Articulation::*;
    let mut ns = [note(0.0, 0.1, 40, Pick), note(0.1, 0.1, 42, Slide), note(1.0, 0.1, 44, Slide)];
    assign_fingering(&mut ns, &tuning_by_id("std"));
    assert!(ns.iter().all(|n| n.art == Pick));
}

#[test]
fn a_wide_bend_has_room_for_support_on_the_treble_strings() {
    for (id, fret) in [("std", 3), ("eb", 4), ("7std", 3)] {
        let mut n = note(0.0, 1.2, 58, Articulation::Pick);
        n.bend = Some(2.0);
        let tuning = tuning_by_id(id);
        assign_fingering(std::slice::from_mut(&mut n), &tuning);
        assert_eq!((n.string, n.fret, n.finger), (Some(tuning.strings.len() - 3), Some(fret), Some(3)));
    }
}

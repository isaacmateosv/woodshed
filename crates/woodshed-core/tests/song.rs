//! The song card: plain words for the example loop (Am – F – C – G).

mod common;

use common::load_golden;
use woodshed_core::chordlesson::build_chord_lesson;
use woodshed_core::song::song_story;
use woodshed_core::types::{Overrides, Part, Transcription};

fn story(part: Part) -> woodshed_core::song::SongStory {
    let tr: Transcription = serde_json::from_str(&load_golden("rhythm.example.transcription.json")).expect("parses");
    song_story(&build_chord_lesson(&tr, &Overrides::default()), part).expect("a story")
}

#[test]
fn the_example_loop_is_told_in_plain_words() {
    let s = story(Part::Rhythm);
    assert_eq!(s.key, "A minor");
    assert_eq!(s.chords, ["Am", "F", "C", "G"]);
    assert!(s.reps >= 2);
    assert!(s.story.starts_with("Am is home."), "{}", s.story);
    assert!(s.known.as_deref().is_some_and(|k| k.to_lowercase().contains("axis")), "{:?}", s.known);
    assert!(s.caution.is_none(), "the example's chords are clear");
    // the plain part has no theory words; those wait behind "The theory"
    for w in ["♭VI", "numeral", "relative", "Aeolian"] {
        assert!(!s.story.contains(w) && !s.key_feel.contains(w) && s.job.iter().all(|j| !j.contains(w)), "{w} in the plain text");
    }
    assert!(s.theory.iter().any(|t| t.contains("C major")), "{:?}", s.theory);
}

#[test]
fn each_part_gets_its_own_job_over_the_same_chords() {
    let (r, b, l) = (story(Part::Rhythm), story(Part::Bass), story(Part::Lead));
    assert_eq!(r.chords, b.chords);
    assert_eq!(b.chords, l.chords);
    assert!(r.job[0].contains("4 shapes"), "{:?}", r.job);
    assert!(b.job[0].contains("A under Am") && b.job[0].contains("F under F"), "{:?}", b.job);
    assert!(l.job[0].contains("A C E over Am"), "{:?}", l.job);
}

#[test]
fn songs_in_one_key_do_not_grow_key_changes() {
    use woodshed_core::song::key_sections;
    for name in ["rhythm", "rhythm.example", "lead", "lead.example", "bass", "bass.example"] {
        let tr: Transcription = serde_json::from_str(&load_golden(&format!("{name}.transcription.json"))).expect("parses");
        let s = key_sections(tr.chords.as_deref().unwrap_or(&[]), &tr.grid);
        assert!(s.len() <= 1, "{name}: {s:?}");
    }
}

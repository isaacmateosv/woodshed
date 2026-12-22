//! Teaching-layer parity: the same transcription must give the same lesson as the web engine,
//! word for word. Inputs are the web engine's own transcriptions (analysed from the example
//! tracks, and the hand-written example transcriptions), so this isolates the lesson builders.

mod common;

use std::path::PathBuf;

use common::{assert_same, load_golden, part_name};
use serde_json::Value;
use woodshed_core::chordlesson::build_chord_lesson;
use woodshed_core::lesson::build_lesson;
use woodshed_core::types::{Overrides, Part, Transcription};

fn check(part: Part, example: bool) {
    let pname = part_name(part);
    let stem = if example { format!("{pname}.example") } else { pname.to_string() };
    let mut tr: Transcription = serde_json::from_str(&load_golden(&format!("{stem}.transcription.json"))).expect("transcription parses");
    let ours = if part == Part::Rhythm {
        serde_json::to_value(build_chord_lesson(&tr, &Overrides::default())).unwrap()
    } else {
        serde_json::to_value(build_lesson(&mut tr, &Overrides::default())).unwrap()
    };
    let want: Value = serde_json::from_str(&load_golden(&format!("{stem}.lesson.json"))).unwrap();
    if let Some(dir) = std::env::var_os("WOODSHED_GOLDEN_DUMP") {
        std::fs::write(PathBuf::from(dir).join(format!("{stem}.lesson.rust.json")), serde_json::to_string_pretty(&ours).unwrap()).unwrap();
    }
    assert_same(&format!("{stem} lesson"), &ours, &want);
}

#[test]
fn lead_lesson_matches() {
    check(Part::Lead, false);
}

#[test]
fn bass_lesson_matches() {
    check(Part::Bass, false);
}

#[test]
fn rhythm_lesson_matches() {
    check(Part::Rhythm, false);
}

#[test]
fn example_lead_lesson_matches() {
    check(Part::Lead, true);
}

#[test]
fn example_bass_lesson_matches() {
    check(Part::Bass, true);
}

#[test]
fn example_rhythm_lesson_matches() {
    check(Part::Rhythm, true);
}

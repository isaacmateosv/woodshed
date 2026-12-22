//! Prints the key the whole song agrees on, and the plain-English chord story for each part.
//! Usage: songprobe <saved .woodshed.json>...

use woodshed_core::chordlesson::build_chord_lesson;
use woodshed_core::song::{song_key, song_story};
use woodshed_core::types::{Overrides, Transcription};

fn main() {
    let trs: Vec<Transcription> = std::env::args()
        .skip(1)
        .map(|p| {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).expect("reads")).expect("json");
            serde_json::from_value(v.get("transcription").cloned().unwrap_or(v)).expect("a transcription")
        })
        .collect();
    let refs: Vec<&Transcription> = trs.iter().collect();
    for tr in &refs {
        let k = song_key(&[tr]);
        println!("{:?} alone: {:?}", tr.settings.part(), k);
    }
    let Some(k) = song_key(&refs) else { return println!("no key") };
    println!("song: {k:?}");
    let ov = Overrides { tonic: Some(k.tonic as i32), quality: Some(k.quality), ..Default::default() };
    let harmony = refs.iter().find(|t| t.settings.part() == woodshed_core::types::Part::Rhythm).unwrap_or(&refs[0]);
    let cl = build_chord_lesson(harmony, &ov);
    for tr in &refs {
        if let Some(s) = song_story(&cl, tr.settings.part()) {
            println!("\n== {:?}\n{}", tr.settings.part(), serde_json::to_string_pretty(&s).expect("json"));
        }
    }
}

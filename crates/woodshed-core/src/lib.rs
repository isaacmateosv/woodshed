//! Woodshed core: the analysis engine (audio -> notes, chords, beats), the teaching layer
//! (keys, scales, shapes, mnemonics, lessons) and the practice scoring.
//!
//! Pure and deterministic: no I/O, no clocks, no threads. Callers pass time stamps in and get
//! plain data back, so the same code runs in the desktop app, the CLI, tests and WebAssembly.

pub mod bassline;
pub mod beats;
pub mod bench;
pub mod chordlesson;
pub mod chords;
pub mod chordshapes;
pub mod demo;
pub mod dsp;
pub mod engines;
pub mod fretboard;
pub mod harmony;
pub mod js;
pub mod lesson;
pub mod notes;
pub mod pitch;
pub mod plan;
pub mod referee;
pub mod rhythm;
pub mod score;
pub mod scout;
pub mod song;
pub mod stereo;
pub mod strums;
pub mod strumsynth;
pub mod synth;
pub mod tempo;
pub mod theory;
pub mod transcribe;
pub mod types;

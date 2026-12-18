//! Woodshed core: the analysis engine (audio -> notes, chords, beats), the teaching layer
//! (keys, scales, shapes, mnemonics, lessons) and the practice scoring.
//!
//! Pure and deterministic: no I/O, no clocks, no threads. Callers pass time stamps in and get
//! plain data back, so the same code runs in the desktop app, the CLI, tests and WebAssembly.

pub mod chords;
pub mod dsp;
pub mod js;
pub mod notes;
pub mod pitch;
pub mod rhythm;
pub mod strums;
pub mod tempo;
pub mod transcribe;
pub mod types;

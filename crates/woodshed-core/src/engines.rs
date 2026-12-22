//! The engines that can listen to a recording, behind one interface, whatever is inside them.
//! Woodshed's own listener is always there and needs no download; a trained model is added by
//! implementing [`NoteEngine`] or [`BeatEngine`] outside this crate, which stays free of files and runtimes.
//!
//! An engine is not trusted: what it returns is checked by [`checked`] before anyone uses it, and
//! one that fails is left out, never the end of the analysis.

use crate::types::Part;

/// A name for an engine, stable enough to appear in a report ("fl-1").
pub type EngineId = &'static str;

/// Woodshed's own listener ([`crate::transcribe`]).
pub const BUILTIN: EngineId = "woodshed";

/// A note as an engine hears it: no techniques, no fingering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    /// start and length (s)
    pub t: f64,
    pub d: f64,
    /// MIDI pitch
    pub p: i32,
}

pub trait NoteEngine {
    fn id(&self) -> EngineId;
    /// The parts it was made for.
    fn plays(&self, part: Part) -> bool;
    /// The notes in mono samples at rate `sr`, in any order.
    fn notes(&mut self, x: &[f32], sr: f64) -> Result<Vec<Heard>, String>;
}

/// How likely a beat, and a downbeat, is in each frame (log-odds: 0 is even). Frame 0 is centred
/// on the start of the recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// seconds between frames
    pub hop: f64,
    pub beat: Vec<f32>,
    pub down: Vec<f32>,
}

pub trait BeatEngine {
    fn id(&self) -> EngineId;
    /// Listens to mono samples at rate `sr`. [`crate::beats::decode`] makes a grid of the answer.
    fn listen(&mut self, x: &[f32], sr: f64) -> Result<Activity, String>;
}

/// The engines at hand, best first. Empty is fine: the built-in listener is not in the list.
#[derive(Default)]
pub struct Engines<'a> {
    pub notes: Vec<&'a mut dyn NoteEngine>,
    pub beats: Option<&'a mut dyn BeatEngine>,
}

/// More notes a second than anyone plays: the engine is hearing noise.
const MAX_RATE: f64 = 40.0;

/// An engine's notes in time order, or why they cannot be used.
pub fn checked(mut notes: Vec<Heard>, duration: f64) -> Result<Vec<Heard>, String> {
    if let Some(n) = notes.iter().find(|n| !n.t.is_finite() || !n.d.is_finite() || n.d < 0.0 || !(0..=127).contains(&n.p)) {
        return Err(format!("impossible note {n:?}"));
    }
    if notes.len() as f64 > MAX_RATE * duration.max(1.0) {
        return Err(format!("{} notes in {duration:.0} s", notes.len()));
    }
    // a frame of padding may spill over either end
    notes.retain(|n| n.t > -0.1 && n.t < duration + 0.1);
    notes.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
    Ok(notes)
}

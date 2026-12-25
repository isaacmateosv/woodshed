//! Core data model, JSON-compatible with the web version (same field names and shapes), so a
//! song exported from one opens in the other.
//!
//! The engine runs in two stages:
//!   1. [`crate::transcribe::transcribe`]: audio -> [`Transcription`] (expensive, once per song)
//!   2. lesson builders: [`Transcription`] (+ user edits) -> lesson (cheap, pure, re-run on edit)
//!
//! Only the transcription, the edits and the practice history are stored; lessons are derived.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Instrument {
    Guitar,
    Bass,
}

/// Which part of the track to study: the solo line, the chords, or the bass line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Lead,
    Rhythm,
    Bass,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Lead, Part::Rhythm, Part::Bass];
    pub fn label(self) -> &'static str {
        match self {
            Part::Lead => "Lead guitar",
            Part::Rhythm => "Rhythm guitar",
            Part::Bass => "Bass",
        }
    }
    pub fn instrument(self) -> Instrument {
        if self == Part::Bass { Instrument::Bass } else { Instrument::Guitar }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ChannelMode {
    #[default]
    Mix,
    Left,
    Right,
    Side,
}

/// How a note is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Articulation {
    /// picked / attacked
    Pick,
    /// hammer-on from the previous note
    Hammer,
    /// pull-off from the previous note
    Pull,
    /// right-hand tap
    Tap,
    /// slid into from the previous note
    Slide,
    /// legato, direction unclear (provisional, resolved by `refine_articulation`)
    Legato,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VibKind {
    Finger,
    Bar,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vibrato {
    /// Hz
    pub rate: f64,
    /// peak-to-peak, semitones
    pub depth: f64,
    pub kind: VibKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlideIn {
    Below,
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlideOut {
    Down,
    Up,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    /// onset (s) from analysis start
    pub t: f64,
    /// duration (s)
    pub d: f64,
    /// fretted MIDI pitch (base pitch, before any bend)
    pub p: i32,
    /// 0..1 relative loudness
    pub vel: f64,
    /// 0..1 transcription confidence
    pub conf: f64,
    pub art: Articulation,
    /// semitones bent up from p (1 = half step, 2 = whole step)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<f64>,
    /// bend released back to p
    #[serde(default, skip_serializing_if = "is_false")]
    pub release: bool,
    /// note starts already bent
    #[serde(default, skip_serializing_if = "is_false")]
    pub prebend: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_in: Option<SlideIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_out: Option<SlideOut>,
    /// whammy dive depth in semitones (positive = down)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dive: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vib: Option<Vibrato>,
    /// tremolo picking rate (attacks per second)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trem: Option<f64>,
    /// sounds as a harmonic above the fretted note
    #[serde(default, skip_serializing_if = "is_false")]
    pub harm: bool,
    /// pitch contour relative to p, semitones, one value per contour step
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cont: Option<Vec<f64>>,
    /// string, 0 = lowest (filled by the lesson stage or locked by a user edit)
    #[serde(default, rename = "str", skip_serializing_if = "Option::is_none")]
    pub string: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fret: Option<i32>,
    /// where the index finger sits while this note is fretted; None for open and tapped notes.
    /// Worked out with the fingering, never saved: it follows from the notes.
    #[serde(skip)]
    pub hand: Option<i32>,
    /// Fretting finger chosen together with the position (1 = index, 4 = little).
    #[serde(skip)]
    pub finger: Option<u8>,
    /// user-edited: never re-fingered or dropped
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
}

impl Note {
    pub fn new(id: impl Into<String>, t: f64, d: f64, p: i32) -> Self {
        Note {
            id: id.into(),
            t,
            d,
            p,
            vel: 0.8,
            conf: 1.0,
            art: Articulation::Pick,
            bend: None,
            release: false,
            prebend: false,
            slide_in: None,
            slide_out: None,
            dive: None,
            vib: None,
            trem: None,
            harm: false,
            cont: None,
            string: None,
            fret: None,
            hand: None,
            finger: None,
            locked: false,
        }
    }
    pub fn end(&self) -> f64 {
        self.t + self.d
    }
    /// The bend amount when present and non-zero (JS truthiness of `n.bend`).
    pub fn bent(&self) -> Option<f64> {
        self.bend.filter(|b| *b != 0.0)
    }
}

/// Seconds between the values of [`Note::cont`] (nominal; the analysis rounds to whole frames).
pub const CONTOUR_STEP: f64 = 0.02;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub id: String,
    pub name: String,
    /// MIDI of open strings, low -> high
    pub strings: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// absent in older files: 'bass' if instrument is bass, else 'lead'
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
    pub instrument: Instrument,
    /// tuning id
    pub tuning: String,
    #[serde(default)]
    pub channel: ChannelMode,
    /// seconds into the source file
    #[serde(default)]
    pub start: f64,
    /// seconds into the source file (0 = to the end)
    #[serde(default)]
    pub end: f64,
    /// analysed from a separated stem rather than the full mix
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stem: bool,
}

impl Settings {
    pub fn for_part(part: Part) -> Self {
        Settings {
            part: Some(part),
            instrument: part.instrument(),
            tuning: if part == Part::Bass { "bass".into() } else { "std".into() },
            channel: ChannelMode::Mix,
            start: 0.0,
            end: 0.0,
            stem: false,
        }
    }
    pub fn part(&self) -> Part {
        self.part.unwrap_or(if self.instrument == Instrument::Bass { Part::Bass } else { Part::Lead })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatGrid {
    pub bpm: f64,
    /// beat times (s)
    pub beats: Vec<f64>,
    /// index into beats of the first downbeat
    pub downbeat: usize,
    pub beats_per_bar: usize,
    /// 0..1
    pub confidence: f64,
    /// the note value of one beat: 4 (quarter notes, the usual) or 8 for a bar counted in
    /// eighths, as in 7/8, where `beats` are the eighths and `bpm` their rate
    #[serde(default = "quarter", skip_serializing_if = "is_quarter")]
    pub beat_unit: u8,
    /// how the eighths of an uneven bar group: [2, 2, 3] for 7/8 counted "1-2, 1-2, 1-2-3"
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<usize>,
}

fn quarter() -> u8 {
    4
}

fn is_quarter(u: &u8) -> bool {
    *u == 4
}

impl BeatGrid {
    /// A grid of quarter-note beats.
    pub fn new(bpm: f64, beats: Vec<f64>, downbeat: usize, beats_per_bar: usize, confidence: f64) -> Self {
        BeatGrid { bpm, beats, downbeat, beats_per_bar, confidence, beat_unit: 4, groups: vec![] }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contour {
    pub hop: f64,
    /// MIDI*100, 0 = unvoiced
    pub data: Vec<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrumHit {
    pub t: f64,
    pub a: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcription {
    pub v: u32,
    pub id: String,
    pub title: String,
    /// epoch ms
    pub created: f64,
    pub settings: Settings,
    /// analysed seconds
    pub duration: f64,
    /// the recording's deviation from A440 (cents)
    pub tuning_cents: f64,
    pub grid: BeatGrid,
    /// the beat held steady, to click along to, where that differs in kind from `grid`, which
    /// follows the playing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulse: Option<Box<BeatGrid>>,
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contour: Option<Contour>,
    /// the band's harmony, beat by beat (the main result for the rhythm part)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chords: Option<Vec<Chord>>,
    /// attack times of the strummed part (rhythm part)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strums: Option<Vec<StrumHit>>,
    /// lead part: a second guitar in harmony (the lower voice; `notes` is then the upper one)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Vec<Note>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum ChordQuality {
    #[serde(rename = "maj")]
    Maj,
    #[serde(rename = "min")]
    Min,
    #[serde(rename = "5")]
    Five,
    #[serde(rename = "7")]
    Seven,
    #[serde(rename = "m7")]
    Min7,
    #[serde(rename = "maj7")]
    Maj7,
    #[serde(rename = "sus4")]
    Sus4,
    #[serde(rename = "sus2")]
    Sus2,
    #[serde(rename = "dim")]
    Dim,
    /// no chord (silence, drums only, a single line)
    #[serde(rename = "N")]
    N,
}

impl ChordQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            ChordQuality::Maj => "maj",
            ChordQuality::Min => "min",
            ChordQuality::Five => "5",
            ChordQuality::Seven => "7",
            ChordQuality::Min7 => "m7",
            ChordQuality::Maj7 => "maj7",
            ChordQuality::Sus4 => "sus4",
            ChordQuality::Sus2 => "sus2",
            ChordQuality::Dim => "dim",
            ChordQuality::N => "N",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chord {
    /// start (s)
    pub t: f64,
    /// duration (s)
    pub d: f64,
    /// pitch class 0..11 (ignored for N)
    pub root: i32,
    pub q: ChordQuality,
    /// pitch class of the lowest note when it is not the root (slash chord)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bass: Option<i32>,
    /// 0..1
    pub conf: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
}

impl Chord {
    pub fn new(t: f64, d: f64, root: i32, q: ChordQuality) -> Self {
        Chord { t, d, root, q, bass: None, conf: 1.0, locked: false }
    }
}

/// User corrections applied when a lesson is derived.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tonic: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// major or minor, with `tonic`: the key the whole song agreed on (see `song::song_key`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<crate::theory::Quality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downbeat_shift: Option<i32>,
    /// the keys the song moves through (see `song::key_sections`): each phrase is taught in the
    /// key it is played in
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<KeySection>,
}

/// A stretch of the song in one key. Progressive songs move: a riff in E minor comes back in G
/// minor, a chorus lifts a step. One key for the whole song would then explain half of it in
/// the wrong key.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KeySection {
    pub t: f64,
    pub d: f64,
    pub tonic: usize,
    pub quality: crate::theory::Quality,
}

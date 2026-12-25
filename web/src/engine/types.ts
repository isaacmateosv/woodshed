// Core data model. The engine is split in two stages:
//   1. transcribe(): audio -> Transcription (expensive, runs once, in a worker)
//   2. buildLesson(): Transcription (+ user edits) -> Lesson (cheap, pure, re-runs on every edit)
// Only the Transcription (plus edits and progress) is persisted; the Lesson is always derived.

export type Instrument = 'guitar' | 'bass';
/** Which part of the track to study: the solo line, the chords, or the bass line. */
export type Part = 'lead' | 'rhythm' | 'bass';
export type ChannelMode = 'mix' | 'left' | 'right' | 'side';

/** How a note is started. */
export type Articulation =
  | 'pick'    // picked / attacked
  | 'hammer'  // hammer-on from the previous note
  | 'pull'    // pull-off from the previous note
  | 'tap'     // right-hand tap
  | 'slide'   // slid into from the previous note (legato slide)
  | 'legato'; // legato, direction unclear

export interface Vibrato {
  rate: number;   // Hz
  depth: number;  // peak-to-peak, semitones
  kind: 'finger' | 'bar';
}

export interface Note {
  id: string;
  t: number;        // onset (s) from analysis start
  d: number;        // duration (s)
  p: number;        // fretted MIDI pitch (base pitch, before any bend)
  vel: number;      // 0..1 relative loudness
  conf: number;     // 0..1 transcription confidence
  art: Articulation;
  bend?: number;     // semitones bent up from p (1 = half step, 2 = whole step)
  release?: boolean; // bend released back to p
  prebend?: boolean; // note starts already bent
  slideIn?: 'below' | 'above';
  slideOut?: 'down' | 'up';
  dive?: number;     // whammy dive depth in semitones (positive number = down)
  vib?: Vibrato;
  trem?: number;     // tremolo picking rate (attacks per second)
  harm?: boolean;    // sounds as a harmonic (pinch / tapped / natural) above the fretted note
  /** pitch contour relative to p, semitones, sampled every CONTOUR_STEP seconds */
  cont?: number[];
  // fingering, filled by lesson stage (or locked by user edit)
  str?: number;     // 0 = lowest string
  fret?: number;
  readonly hand?: number;   // derived index position, omitted from saved notes
  readonly finger?: number; // 1–4, omitted on taps and open strings
  locked?: boolean; // user-edited: never re-fingered or dropped
}

export const CONTOUR_STEP = 0.02;

export interface Tuning {
  id: string;
  name: string;
  strings: number[]; // MIDI of open strings, low -> high
}

export interface Settings {
  part?: Part;         // absent in older files: 'bass' if instrument is bass, else 'lead'
  instrument: Instrument;
  tuning: string;      // Tuning id
  channel: ChannelMode;
  start: number;       // seconds into the source file
  end: number;         // seconds into the source file (0 = to the end)
}

export interface BeatGrid {
  bpm: number;
  beats: number[];        // beat times (s)
  downbeat: number;       // index into beats of the first downbeat
  beatsPerBar: number;
  confidence: number;     // 0..1
}

export interface Transcription {
  v: 1;
  id: string;
  title: string;
  created: number;        // epoch ms
  settings: Settings;
  duration: number;       // analysed seconds
  tuningCents: number;    // recording's deviation from A440 (cents)
  grid: BeatGrid;
  notes: Note[];
  /** compact full-resolution lead contour for display (MIDI*100, 0 = unvoiced), every `contourHop` seconds */
  contour?: { hop: number; data: number[] };
  /** the band's harmony, beat by beat (all parts; the main result for the rhythm part) */
  chords?: Chord[];
  /** attack times of the strummed part (rhythm part) */
  strums?: { t: number; a: number }[];
}

export type ChordQuality = 'maj' | 'min' | '5' | '7' | 'm7' | 'maj7' | 'sus4' | 'sus2' | 'dim' | 'N';

export interface Chord {
  t: number;            // start (s)
  d: number;            // duration (s)
  root: number;         // pitch class 0..11 (ignored for 'N')
  q: ChordQuality;      // 'N' = no chord (silence, drums only, a single line)
  bass?: number;        // pitch class of the lowest note when it is not the root (slash chord)
  conf: number;         // 0..1
  locked?: boolean;     // user-edited
}

export const partOf = (s: Settings): Part => s.part ?? (s.instrument === 'bass' ? 'bass' : 'lead');

export interface Overrides {
  tonic?: number;        // pitch class 0..11
  mode?: string;         // scale id
  bpm?: number;
  downbeatShift?: number;
}

// ---------- Lesson (derived) ----------

export interface ScaleFit {
  id: string;
  name: string;
  root: number;          // pitch class
  coverage: number;      // 0..1 duration-weighted share of notes inside the scale
  outside: number[];     // pitch classes used but not in the scale
}

export interface KeyResult {
  tonic: number;         // pitch class
  quality: 'major' | 'minor';
  confidence: number;    // 0..1
  home: ScaleFit;        // the scale that best explains the whole line
  alternatives: { tonic: number; quality: 'major' | 'minor'; score: number }[];
  pcWeights: number[];   // 12, duration-weighted share
  flats: boolean;        // spell with flats
}

export interface TechniqueTag {
  id: string;            // 'bend' | 'vibrato' | ...
  count: number;
}

export interface Chunk {
  from: number;          // note index within the phrase (inclusive)
  to: number;            // exclusive
}

export interface RhythmCell {
  beat: number;          // absolute beat index
  sub: number;           // subdivision used for this beat (1,2,3,4,6,8)
  slots: (number | null)[]; // note index (within phrase) starting in each slot, or null
  syllables: string;     // e.g. "ta-ka-di-mi"
  word?: string;         // food-word hook if any
}

export interface Phrase {
  id: string;            // stable: "p" + first note id
  index: number;
  name: string;          // archetype name, e.g. "Tapping cascade"
  nickname: string;      // memorable handle
  noteIdx: number[];     // indices into transcription.notes
  t0: number;
  t1: number;
  scale: ScaleFit;
  position: { lo: number; hi: number; box?: string };
  degrees: string[];     // per note, relative to tonic, e.g. "b3"
  names: string[];       // per note, spelled note names
  techniques: TechniqueTag[];
  chunks: Chunk[];
  rhythm: RhythmCell[];
  motif?: { len: number; reps: number; start: number; kind: 'repeat' | 'sequence' };
  echoes: number[];      // indices of other phrases sharing material
  difficulty: number;    // 1..5
  speed: number;         // peak notes per second
  insight: string[];     // theory bullets
  mnemonics: Mnemonic[];
  drills: string[];      // technique drills
  variations: string[];
  conf: number;
  /** per note, when chords are known: the chord underneath, the note's interval over its root, its job */
  under?: string[];
  roles?: string[];
  fn?: ('ct' | 'appr' | 'pass' | 'nb' | 'col' | '')[];
}

/** A bass line as a whole (bass part only). */
export interface Groove {
  archetype: string;     // 'pump' | 'anchor' | 'r5' | 'r58' | 'octave' | 'walk' | 'riff' | 'melodic'
  name: string;          // "The L-shape with approach notes"
  about: string;
  rootOnChange: number;  // share of chord changes where the bass lands the root
  chordTones: number;    // share of notes that are chord tones
  approaches: number;
  chromatic: number;
  perBeat: number;
  onBeat: number;
  roles: Record<string, number>; // share of notes per interval over the chord: R, 5, 8, ...
  text: string[];
  drills: string[];
  mnemonics: Mnemonic[];
}

export interface Mnemonic {
  kind: 'story' | 'chant' | 'rhythm' | 'shape' | 'interval' | 'technique';
  label: string;
  text: string;
}

export interface Lesson {
  key: KeyResult;
  tuning: Tuning;
  grid: BeatGrid;
  phrases: Phrase[];
  techniques: TechniqueTag[];
  overview: string[];
  map: { str: number; fret: number; w: number }[]; // fretboard usage heat
  difficulty: number;
  span: { lo: number; hi: number };
  groove?: Groove;
}

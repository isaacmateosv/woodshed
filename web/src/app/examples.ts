// Built-in examples, one per part: original material written for this app (no song is quoted).
// Their lessons come straight from the written notes; their audio is synthesised so playback,
// slow-down and the analysis itself can be tried before using a real track.

import { DEMO_BPM, demoBacking, demoBassLine, demoChordBass, demoChords, demoDrums, demoNotes, demoStrums } from '../engine/demo.ts';
import { renderNotes } from '../engine/synth.ts';
import { renderStrums } from '../engine/strumsynth.ts';
import { tuningById } from '../engine/fretboard.ts';
import type { BeatGrid, Chord, Part, Transcription } from '../engine/types.ts';

const B = 60 / DEMO_BPM;
const OFF = 0.4;

function grid(duration: number): BeatGrid {
  const beats: number[] = [];
  let t = OFF;
  while (t - B > -B * 0.5) t -= B;
  for (; t < duration + B; t += B) beats.push(+t.toFixed(4));
  const first = beats.findIndex(b => Math.abs(b - OFF) < 1e-3);
  return { bpm: DEMO_BPM, beats, downbeat: Math.max(0, first) % 4, beatsPerBar: 4, confidence: 1 };
}

// the lead example's backing: i – ♭III – IV – V – i in A minor, as its bass plays it
function leadChords(): Chord[] {
  const cyc: [number, Chord['q'], number][] = [[9, 'min', 4], [0, 'maj', 4], [2, 'maj', 4], [4, '5', 2], [9, 'min', 2]];
  const out: Chord[] = [];
  let beat = 0;
  for (let k = 0; beat < 22; k++) {
    const [root, q, len] = cyc[k % cyc.length];
    out.push({ t: +(OFF + beat * B).toFixed(4), d: +(len * B).toFixed(4), root, q, conf: 1 });
    beat += len;
  }
  return out;
}

export const EXAMPLE_TITLES: Record<Part, string> = {
  lead: 'Example lick: A minor pentatonic',
  rhythm: 'Example loop: four chords, one strum',
  bass: 'Example bass line: root, fifth, octave',
};

export function exampleTranscription(part: Part): Transcription {
  const chords = part === 'lead' ? leadChords() : demoChords(OFF);
  const notes = part === 'lead' ? demoNotes(OFF) : part === 'bass' ? demoBassLine(chords) : [];
  const end = Math.max(...chords.map(c => c.t + c.d), ...notes.map(n => n.t + n.d)) + 0.6;
  const tr: Transcription = {
    v: 1, id: 'example-' + part, title: EXAMPLE_TITLES[part], created: 0,
    settings: { part, instrument: part === 'bass' ? 'bass' : 'guitar', tuning: part === 'bass' ? 'bass' : 'std', channel: 'mix', start: 0, end: 0 },
    duration: +end.toFixed(3), tuningCents: 0, grid: grid(end), notes, chords,
  };
  if (part === 'rhythm') tr.strums = demoStrums(chords).map(s => ({ t: s.t, a: s.acc ?? 0.6 }));
  // the lead example keeps its composed fingering (box 1); the bass line is fingered by the engine
  for (const n of notes) { if (part === 'lead') n.locked = true; else { delete n.str; delete n.fret; } }
  return tr;
}

/** The example "recording" at sample rate `sr`. */
export function exampleAudio(part: Part, sr: number): Float32Array {
  const tr = exampleTranscription(part);
  const dur = tr.duration;
  const n = Math.ceil(dur * sr);
  const out = new Float32Array(n);
  const add = (x: Float32Array, g: number) => { for (let i = 0; i < n && i < x.length; i++) out[i] += g * x[i]; };
  if (part === 'lead') {
    add(renderNotes(tr.notes, { sr, from: 0, to: dur }), 0.8);
    add(demoBacking(sr, dur, OFF), 0.9);
  } else if (part === 'rhythm') {
    add(renderStrums(tr.chords!, demoStrums(tr.chords!), tuningById('std'), { sr, from: 0, to: dur }), 0.9);
    add(demoChordBass(sr, dur, tr.chords!), 0.6);
    add(demoDrums(sr, dur, OFF), 0.8);
  } else {
    add(renderNotes(tr.notes, { sr, from: 0, to: dur, instrument: 'bass', drive: 0, sustainDb: 20 }), 1);
    add(renderStrums(tr.chords!, demoStrums(tr.chords!), tuningById('std'), { sr, from: 0, to: dur }), 0.35);
    add(demoDrums(sr, dur, OFF), 0.7);
  }
  return out;
}

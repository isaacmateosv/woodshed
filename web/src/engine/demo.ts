// An original demo lick (A minor pentatonic, 100 BPM, standard tuning) with known ground truth.
// Used as the app's built-in example and as the engine's synthetic test.

import type { Articulation, Note } from './types.ts';

export const DEMO_BPM = 100;
const B = 60 / DEMO_BPM;
const STD = [40, 45, 50, 55, 59, 64];

type Spec = [beat: number, beats: number, str: number, fret: number, art?: Articulation, extra?: Partial<Note>];

const SPEC: Spec[] = [
  // phrase 1 — "the cry": bend ♭7 to the root, then a box-1 answer
  [0, 1.4, 4, 8, 'pick', { bend: 2, release: true }],
  [1.5, 0.5, 4, 5],
  [2, 0.25, 5, 5],
  [2.25, 0.25, 5, 8, 'hammer'],
  [2.5, 0.25, 5, 5, 'pull'],
  [2.75, 0.25, 4, 8],
  [3, 0.9, 4, 5, 'pick', { vib: { rate: 5.5, depth: 0.5, kind: 'finger' } }],
  // phrase 2 — a falling triplet sequence (3-note groups stepping down the scale)
  [4, 1 / 3, 5, 8], [4 + 1 / 3, 1 / 3, 5, 5], [4 + 2 / 3, 1 / 3, 4, 8],
  [5, 1 / 3, 5, 5], [5 + 1 / 3, 1 / 3, 4, 8], [5 + 2 / 3, 1 / 3, 4, 5],
  [6, 1 / 3, 4, 8], [6 + 1 / 3, 1 / 3, 4, 5], [6 + 2 / 3, 1 / 3, 3, 7],
  [7, 1 / 3, 4, 5], [7 + 1 / 3, 1 / 3, 3, 7], [7 + 2 / 3, 1 / 3, 3, 5],
  [8, 1.3, 3, 2, 'pick', { vib: { rate: 5.5, depth: 0.45, kind: 'finger' } }],
  // phrase 3 — slide into the 5th, then a tapped triplet figure
  [9.5, 0.5, 3, 7],
  [10, 0.95, 3, 9, 'slide', { vib: { rate: 6, depth: 0.4, kind: 'finger' } }],
  ...[0, 1, 2, 3].flatMap(k => [
    [11 + k / 2, 1 / 6, 5, 12, 'tap'] as Spec,
    [11 + k / 2 + 1 / 6, 1 / 6, 5, 5, 'pull'] as Spec,
    [11 + k / 2 + 2 / 6, 1 / 6, 5, 8, 'hammer'] as Spec,
  ]),
  [13, 1.6, 5, 5, 'pull', { vib: { rate: 5, depth: 0.7, kind: 'finger' } }],
  // phrase 4 — pre-bend release, walk down, dive to finish
  [16, 0.9, 3, 7, 'pick', { bend: 2, prebend: true, release: true }],
  [17, 0.5, 3, 5],
  [17.5, 0.5, 2, 7],
  [18, 0.25, 2, 5],
  [18.25, 0.25, 2, 7, 'hammer'],
  [18.5, 2.2, 2, 7, 'pick', { dive: 7 }],
];

export function demoNotes(offset = 0.4): Note[] {
  return SPEC.map(([beat, beats, str, fret, art = 'pick', extra = {}], i) => ({
    id: 'd' + i,
    t: +(offset + beat * B).toFixed(4),
    d: +(beats * B * 0.92).toFixed(4),
    p: STD[str] + fret,
    vel: 0.8,
    conf: 1,
    art,
    str, fret,
    ...extra,
  }));
}

/** Simple backing for robustness tests and the demo: root bass + hats + kick. */
export function demoBacking(sr: number, seconds: number, offset = 0.4): Float32Array {
  const out = new Float32Array(Math.ceil(seconds * sr));
  const roots = [45, 45, 48, 48, 50, 50, 52, 45]; // A A C C D D E A (bass, per 2 beats)
  let seed = 99;
  const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296 - 0.5; };
  for (let beat = 0; offset + beat * B < seconds; beat++) {
    const t0 = offset + beat * B;
    const root = roots[Math.floor(beat / 2) % roots.length] - 12;
    const f = 440 * Math.pow(2, (root - 69) / 12);
    const s0 = Math.round(t0 * sr), len = Math.round(B * 0.9 * sr);
    for (let j = 0; j < len && s0 + j < out.length; j++) {
      const env = Math.exp(-j / (0.35 * sr));
      out[s0 + j] += 0.32 * env * (Math.sin((2 * Math.PI * f * j) / sr) + 0.3 * Math.sin((4 * Math.PI * f * j) / sr));
    }
    for (const half of [0, 0.5]) {
      const h0 = Math.round((t0 + half * B) * sr);
      for (let j = 0; j < 0.04 * sr && h0 + j < out.length; j++) out[h0 + j] += 0.05 * rnd() * Math.exp(-j / (0.008 * sr));
    }
    if (beat % 2 === 0) {
      for (let j = 0; j < 0.12 * sr && s0 + j < out.length; j++) out[s0 + j] += 0.4 * Math.sin(2 * Math.PI * (55 - 25 * j / (0.12 * sr)) * j / sr) * Math.exp(-j / (0.05 * sr));
    }
  }
  return out;
}

// ---- rhythm-part demo: an original four-chord loop with a common strumming pattern

import type { Chord } from './types.ts';
import type { StrumEvent } from './strumsynth.ts';

export const DEMO_PROGRESSION: [number, Chord['q']][] = [[9, 'min'], [5, 'maj'], [0, 'maj'], [7, 'maj']]; // Am F C G

/** Two passes of the loop, one chord per bar, 4/4 at DEMO_BPM. */
export function demoChords(offset = 0.4, passes = 2): Chord[] {
  const bar = 4 * B, out: Chord[] = [];
  for (let k = 0; k < passes * DEMO_PROGRESSION.length; k++) {
    const [root, q] = DEMO_PROGRESSION[k % DEMO_PROGRESSION.length];
    out.push({ t: +(offset + k * bar).toFixed(4), d: +bar.toFixed(4), root, q, conf: 1 });
  }
  return out;
}

/** "Down, down-up, up-down-up" on eighth notes: beats 1, 2, 2&, 3&, 4, 4&. */
export const DEMO_STRUM = [[0, 'D'], [1, 'D'], [1.5, 'U'], [2.5, 'U'], [3, 'D'], [3.5, 'U']] as const;

export function demoStrums(chords: Chord[]): StrumEvent[] {
  const out: StrumEvent[] = [];
  for (const c of chords) for (const [beat, dir] of DEMO_STRUM) out.push({ t: +(c.t + beat * B).toFixed(4), dir, acc: beat % 1 === 0 ? 0.8 : 0.4 });
  return out;
}

/** Root-note bass following the chords (a quarter-note pulse). */
export function demoChordBass(sr: number, seconds: number, chords: Chord[]): Float32Array {
  const out = new Float32Array(Math.ceil(seconds * sr));
  for (const c of chords) {
    for (let beat = 0; beat < 4; beat++) {
      const t0 = c.t + beat * B, m = 28 + ((c.root - 4 + 12) % 12) + 12; // E2..D#3 register
      const f = 440 * Math.pow(2, (m - 69) / 12);
      const s0 = Math.round(t0 * sr), len = Math.round(B * 0.85 * sr);
      for (let j = 0; j < len && s0 + j < out.length; j++) {
        const env = Math.exp(-j / (0.4 * sr)) * Math.min(1, j / 40);
        out[s0 + j] += 0.3 * env * (Math.sin((2 * Math.PI * f * j) / sr) + 0.5 * Math.sin((4 * Math.PI * f * j) / sr) + 0.25 * Math.sin((6 * Math.PI * f * j) / sr));
      }
    }
  }
  return out;
}

// ---- bass-part demo: an original root–fifth–octave line over the loop, walking into each chord

const BASS_ROOTS: Record<number, number> = { 9: 33, 5: 29, 0: 36, 7: 31 }; // A1 F1 C2 G1

/** Per bar: root, root-fifth, octave, fifth and a half-step approach into the next root. */
export function demoBassLine(chords: Chord[]): Note[] {
  const out: Note[] = [];
  let id = 0;
  chords.forEach((c, k) => {
    const r = BASS_ROOTS[c.root] ?? 28 + ((c.root - 4 + 12) % 12);
    const next = chords[k + 1] ?? chords[0];
    const nr = BASS_ROOTS[next.root] ?? 28 + ((next.root - 4 + 12) % 12);
    const line: [number, number, number][] = [[0, 1, r], [1, 0.5, r], [1.5, 0.5, r + 7], [2, 1, r + 12], [3, 0.5, r + 7], [3.5, 0.5, nr - 1]];
    for (const [beat, len, p] of line) out.push({ id: 'b' + id++, t: +(c.t + beat * B).toFixed(4), d: +(len * B * 0.9).toFixed(4), p, vel: 0.85, conf: 1, art: 'pick' });
  });
  return out;
}

/** Drums only (kick on 1 and 3, snare on 2 and 4, eighth-note hats), for the rhythm and bass examples. */
export function demoDrums(sr: number, seconds: number, offset = 0.4): Float32Array {
  const out = new Float32Array(Math.ceil(seconds * sr));
  let seed = 7;
  const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296 - 0.5; };
  for (let beat = 0; offset + beat * B < seconds; beat++) {
    const t0 = offset + beat * B, s0 = Math.round(t0 * sr);
    for (const half of [0, 0.5]) {
      const h0 = Math.round((t0 + half * B) * sr);
      let hp = 0;
      for (let j = 0; j < 0.05 * sr && h0 + j < out.length; j++) { const n = rnd(); out[h0 + j] += 0.06 * (n - hp) * Math.exp(-j / (0.01 * sr)); hp = n; }
    }
    if (beat % 2 === 0) {
      for (let j = 0; j < 0.15 * sr && s0 + j < out.length; j++) out[s0 + j] += 0.45 * Math.sin(2 * Math.PI * (60 - 28 * j / (0.15 * sr)) * j / sr) * Math.exp(-j / (0.06 * sr));
    } else {
      for (let j = 0; j < 0.18 * sr && s0 + j < out.length; j++) out[s0 + j] += (0.16 * rnd() + 0.1 * Math.sin(2 * Math.PI * 190 * j / sr)) * Math.exp(-j / (0.045 * sr));
    }
  }
  return out;
}

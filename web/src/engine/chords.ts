// Chord recognition from a full mix, beat by beat.
//
// Spectral peaks from two windows (4096 samples for the treble, 8192 for the bass, at 22 kHz)
// -> a pitch spectrum folded into a treble chroma (G2..C7) and a bass chroma (E1..G3) per frame
// -> averaged over each beat -> every beat scored against harmonic chord templates (each chord
// tone carries its overtones, so distorted power chords and bright triads both read right) plus
// a bonus when the bass plays the root -> Viterbi over beats with a change penalty, a simplicity
// prior, and (second pass) a key prior -> chord spans.

import { RealFFT, hann } from './dsp.ts';
import { chordShape } from './chordshapes.ts';
import type { BeatGrid, Chord, ChordQuality, Tuning } from './types.ts';

export const CHORD_TYPES: { q: ChordQuality; tones: number[]; suffix: string; prior: number; label: string }[] = [
  { q: 'maj', tones: [0, 4, 7], suffix: '', prior: 0, label: 'major' },
  { q: 'min', tones: [0, 3, 7], suffix: 'm', prior: 0, label: 'minor' },
  { q: '5', tones: [0, 7], suffix: '5', prior: 0.02, label: 'power chord' },
  { q: '7', tones: [0, 4, 7, 10], suffix: '7', prior: 0.035, label: 'dominant 7th' },
  { q: 'm7', tones: [0, 3, 7, 10], suffix: 'm7', prior: 0.035, label: 'minor 7th' },
  { q: 'maj7', tones: [0, 4, 7, 11], suffix: 'maj7', prior: 0.045, label: 'major 7th' },
  { q: 'sus4', tones: [0, 5, 7], suffix: 'sus4', prior: 0.045, label: 'suspended 4th' },
  { q: 'sus2', tones: [0, 2, 7], suffix: 'sus2', prior: 0.05, label: 'suspended 2nd' },
  { q: 'dim', tones: [0, 3, 6], suffix: 'dim', prior: 0.06, label: 'diminished' },
];
export const chordType = (q: ChordQuality) => CHORD_TYPES.find(c => c.q === q);
export const chordTones = (root: number, q: ChordQuality) => (chordType(q)?.tones ?? []).map(t => (root + t) % 12);

/** The chord sounding at time t (chords sorted by time); undefined in gaps and 'N' spans. */
export function chordAtTime(chords: Chord[], t: number): Chord | undefined {
  let lo = 0, hi = chords.length - 1, j = -1;
  while (lo <= hi) { const m = (lo + hi) >> 1; if (chords[m].t <= t) { j = m; lo = m + 1; } else hi = m - 1; }
  const c = j >= 0 ? chords[j] : undefined;
  return c && c.q !== 'N' && t < c.t + c.d ? c : undefined;
}

const HOP = 1024;

interface Chroma { n: number; hop: number; t0: number; tune: number; treble: Float32Array; bass: Float32Array; energy: Float32Array }

function peaksOf(sr: number, mag: Float64Array, size: number, lo: number, hi: number, out: [number, number][]) {
  out.length = 0;
  const binHz = sr / size;
  const k0 = Math.max(2, Math.floor((440 * Math.pow(2, (lo - 69.5) / 12)) / binHz));
  const k1 = Math.min(mag.length - 2, Math.ceil((440 * Math.pow(2, (hi - 68.5) / 12)) / binHz));
  let mx = 0;
  for (let k = k0; k <= k1; k++) if (mag[k] > mx) mx = mag[k];
  const thr = mx * 0.0018; // -55 dB
  for (let k = k0; k <= k1; k++) {
    const m = mag[k];
    if (m <= thr || m <= mag[k - 1] || m < mag[k + 1]) continue;
    const a = Math.log(mag[k - 1] + 1e-12), b = Math.log(m + 1e-12), c = Math.log(mag[k + 1] + 1e-12);
    const den = a - 2 * b + c, p = den !== 0 ? (0.5 * (a - c)) / den : 0;
    out.push([(k + p) * binHz, Math.exp(b - 0.25 * (a - c) * p)]);
  }
}

// Keep individual string octaves for sustained single grips, as in Rust check_held_grip.
function sustainedLevels(x: Float32Array, sr: number, c: Chord) {
  const size = c.d >= 0.75 ? 8192 : c.d >= 0.35 ? 4096 : 2048;
  const fft = new RealFFT(size), win = hann(size), buf = new Float64Array(size), mag = new Float64Array(size / 2 + 1);
  const peaks: [number, number][] = [];
  const levels = Array.from({ length: 80 }, () => [0, 0, 0, 0, 0]);
  for (let k = 0; k < 5; k++) {
    const start = Math.max(0, Math.floor((c.t + (0.25 + k * 0.125) * c.d) * sr) - size / 2);
    if (start + size > x.length) continue;
    for (let i = 0; i < size; i++) buf[i] = x[start + i] * win[i];
    fft.magnitude(buf, mag);
    peaksOf(sr, mag, size, 32, 78, peaks);
    const peak = Math.max(1e-12, ...peaks.map(p => p[1]));
    for (const [hz, a] of peaks) {
      const m = 69 + 12 * Math.log2(hz / 440), row = levels[Math.round(m)];
      if (row && Math.abs(m - Math.round(m)) < 0.4) row[k] = Math.max(row[k], a / peak);
    }
  }
  return levels.map(row => row.sort((a, b) => a - b)[2]);
}

export function checkHeldGrip(x: Float32Array, sr: number, chords: Chord[], tuning: Tuning) {
  const duration = x.length / sr;
  const main = chords.find(c => c.q !== 'N' && c.d >= 1 && c.d > duration * 0.5);
  if (!main) return;
  const power = (c: Chord) => {
    const span = x.subarray(Math.floor(c.t * sr), Math.floor((c.t + c.d) * sr));
    return span.reduce((sum, v) => sum + v * v, 0) / Math.max(1, span.length);
  };
  const reference = power(main), held = chordTones(main.root, main.q);
  for (const c of chords) {
    if (c.locked || c.q === 'N' || c.root === main.root || c.d >= 0.85 || !(c.t < 0.1 || duration - c.t - c.d < 0.15)) continue;
    const levels = sustainedLevels(x, sr, c), tones = chordTones(c.root, c.q);
    let total = 0, inside = 0, fresh = 0;
    for (let m = 36; m <= 76; m++) {
      const energy = levels[m] ** 2;
      total += energy;
      if (tones.includes(m % 12)) {
        inside += energy;
        if (!held.includes(m % 12)) fresh += energy;
      }
    }
    const lowRoot = levels.some((a, m) => m >= 36 && m < 60 && m % 12 === c.root && a >= 0.1);
    if ((c.d * sr < 4096 && !lowRoot) || (c.d < 0.5 && power(c) < 0.063 * reference) || inside <= 0.5 * total || fresh < 0.15 * total) {
      c.q = 'N'; delete c.bass; c.conf = 0;
    }
  }
  if (main.locked || main.conf >= 0.65 || !['5', 'maj7'].includes(main.q) || main.bass !== undefined) return;
  const levels = sustainedLevels(x, sr, main);
  for (const q of ['maj', 'min'] as const) {
    if (main.q === 'maj7' && q === 'min') continue;
    const shape = chordShape(main.root, q, tuning);
    if (shape?.form !== 'open') continue;
    const pitches = shape.frets.map((f, i) => f === null ? -1 : tuning.strings[i] + f);
    if (!pitches.some(m => m % 12 === main.root && levels[m] >= 0.1)) continue;
    const supports = pitches.some((m, i) => {
      if (m < 0) return false;
      if (main.q === '5') {
        const [third, other] = q === 'maj' ? [4, m - 1] : [3, m + 1];
        return (m - main.root) % 12 === third && levels[m] >= 0.06 && levels[m] > 3 * levels[other];
      }
      return (m - main.root) % 12 === 0 && chordShape(main.root, 'maj7', tuning)?.frets[i] === shape.frets[i]! - 1
        && levels[m] >= 0.2 && levels[m] > 3 * levels[m - 1];
    });
    if (supports) { main.q = q; break; }
  }
}

/** Per-frame treble and bass chroma from spectral peaks. Frames are centred at t0 + i*hop/sr. */
export function chromagram(x: Float32Array, sr: number): Chroma {
  const wT = 4096, wB = 8192;
  const n = Math.max(1, Math.floor((x.length - wT) / HOP) + 1);
  const fT = new RealFFT(wT), fB = new RealFFT(wB);
  const hT = hann(wT), hB = hann(wB);
  const bufT = new Float64Array(wT), bufB = new Float64Array(wB);
  const magT = new Float64Array(wT / 2 + 1), magB = new Float64Array(wB / 2 + 1);
  const treble = new Float32Array(n * 12), bass = new Float32Array(n * 12), energy = new Float32Array(n);
  // pass 1: tuning (weighted circular mean of the peaks' deviation from equal temperament)
  const pk: [number, number][] = [];
  let sx = 0, sy = 0;
  for (let i = 0; i < n; i += 4) {
    for (let k = 0; k < wT; k++) bufT[k] = x[i * HOP + k] * hT[k];
    fT.magnitude(bufT, magT);
    peaksOf(sr, magT, wT, 48, 96, pk);
    for (const [f, a] of pk) {
      const d = 69 + 12 * Math.log2(f / 440);
      const ang = 2 * Math.PI * (d - Math.round(d)), w = Math.sqrt(a);
      sx += w * Math.cos(ang); sy += w * Math.sin(ang);
    }
  }
  const tune = Math.atan2(sy, sx) / (2 * Math.PI);
  const fold = (pks: [number, number][], out: Float32Array, i: number) => {
    let e = 0;
    for (const [f, a] of pks) {
      const m = 69 + 12 * Math.log2(f / 440) - tune;
      const d = m - Math.round(m);
      const w = Math.cos(Math.PI * d) ** 2 * Math.sqrt(a);
      out[i * 12 + ((Math.round(m) % 12) + 12) % 12] += w;
      e += w;
    }
    return e;
  };
  for (let i = 0; i < n; i++) {
    const off = i * HOP;
    for (let k = 0; k < wT; k++) bufT[k] = x[off + k] * hT[k];
    fT.magnitude(bufT, magT);
    peaksOf(sr, magT, wT, 43, 96, pk);
    energy[i] = fold(pk, treble, i);
    const offB = off + wT / 2 - wB / 2;
    for (let k = 0; k < wB; k++) { const j = offB + k; bufB[k] = j >= 0 && j < x.length ? x[j] * hB[k] : 0; }
    fB.magnitude(bufB, magB);
    peaksOf(sr, magB, wB, 28, 55, pk);
    fold(pk, bass, i);
  }
  return { n, hop: HOP / sr, t0: wT / 2 / sr, tune, treble, bass, energy };
}

/** Harmonic template: each chord tone with its first five overtones, z-normalised. */
function template(root: number, tones: number[]): Float64Array {
  const v = new Float64Array(12);
  const H = [[0, 1], [0, 0.6], [7, 0.36], [0, 0.22], [4, 0.13]]; // [semitones above the tone (mod 12), weight]
  for (const t of tones) for (const [o, w] of H) v[(root + t + o) % 12] += w;
  return znorm(v);
}
function znorm(v: ArrayLike<number>): Float64Array {
  let m = 0;
  for (let i = 0; i < 12; i++) m += v[i];
  m /= 12;
  let s = 0;
  const out = new Float64Array(12);
  for (let i = 0; i < 12; i++) { out[i] = v[i] - m; s += out[i] * out[i]; }
  s = Math.sqrt(s / 12);
  if (s < 1e-9) return out.fill(0);
  for (let i = 0; i < 12; i++) out[i] /= s;
  return out;
}

export interface ChordOptions { change: number; keyBonus: number; vocabPenalty: number }
const defaults: ChordOptions = { change: 0.14, keyBonus: 0.04, vocabPenalty: 0.1 };

/** Beat-level chord recognition. `grid` supplies the beats; returns chord spans in seconds. */
export function recognizeChords(x: Float32Array, sr: number, grid: BeatGrid, duration: number, opt: ChordOptions = defaults, info: { tune?: number } = {}): Chord[] {
  const C = chromagram(x, sr);
  info.tune = C.tune;
  // beat boundaries covering the whole clip
  const beats = grid.beats.length ? grid.beats.slice() : [0];
  const bd = beats.length > 1 ? (beats[beats.length - 1] - beats[0]) / (beats.length - 1) : 0.5;
  while (beats[0] > 0.05) beats.unshift(Math.max(0, beats[0] - bd));
  while (beats[beats.length - 1] < duration - 0.05) beats.push(beats[beats.length - 1] + bd);
  const B = beats.length - 1;
  if (B < 1) return [];
  // beat-synchronous chroma
  const tre = new Float64Array(B * 12), bas = new Float64Array(B * 12), en = new Float64Array(B);
  for (let i = 0; i < C.n; i++) {
    const t = C.t0 + i * C.hop;
    let b = 0, lo = 0, hi = B - 1;
    while (lo <= hi) { const mid = (lo + hi) >> 1; if (beats[mid] <= t) { b = mid; lo = mid + 1; } else hi = mid - 1; }
    if (t >= beats[B]) continue;
    for (let k = 0; k < 12; k++) { tre[b * 12 + k] += C.treble[i * 12 + k]; bas[b * 12 + k] += C.bass[i * 12 + k]; }
    en[b] += C.energy[i];
  }
  const ens = Array.from(en).filter(v => v > 0).sort((a, b) => a - b);
  const eMed = ens.length ? ens[ens.length >> 1] : 1;

  const S = CHORD_TYPES.length * 12; // + 1 for N
  const T = CHORD_TYPES.flatMap(ct => Array.from({ length: 12 }, (_, r) => template(r, ct.tones)));
  const score = new Float64Array(B * (S + 1));
  for (let b = 0; b < B; b++) {
    const z = znorm(tre.subarray(b * 12, b * 12 + 12));
    let bm = 0, bsum = 0;
    for (let k = 0; k < 12; k++) { bm = Math.max(bm, bas[b * 12 + k]); bsum += bas[b * 12 + k]; }
    const quiet = en[b] < 0.08 * eMed;
    for (let s = 0; s < S; s++) {
      const ct = CHORD_TYPES[Math.floor(s / 12)], r = s % 12;
      let c = 0;
      for (let k = 0; k < 12; k++) c += z[k] * T[s][k];
      c /= 12;
      const bassBonus = bm > 0 ? 0.22 * (bas[b * 12 + r] / bm - bsum / bm / 12) : 0;
      score[b * (S + 1) + s] = quiet ? 0 : c + bassBonus - ct.prior;
    }
    score[b * (S + 1) + S] = quiet ? 1 : 0.28;
  }

  let changeAt = (_b: number) => opt.change;
  const decode = (bonus: (s: number) => number): Int32Array => {
    const back = new Int32Array(B * (S + 1));
    let D = new Float64Array(S + 1), N = new Float64Array(S + 1);
    for (let s = 0; s <= S; s++) D[s] = score[s] + bonus(s);
    for (let b = 1; b < B; b++) {
      let best = -Infinity, arg = 0;
      for (let s = 0; s <= S; s++) if (D[s] > best) { best = D[s]; arg = s; }
      const pen = changeAt(b);
      for (let s = 0; s <= S; s++) {
        const stay = D[s], move = best - pen;
        if (stay >= move) { N[s] = stay; back[b * (S + 1) + s] = s; } else { N[s] = move; back[b * (S + 1) + s] = arg; }
        N[s] += score[b * (S + 1) + s] + bonus(s);
      }
      [D, N] = [N, D];
    }
    let s = 0;
    for (let k = 1; k <= S; k++) if (D[k] > D[s]) s = k;
    const path = new Int32Array(B);
    for (let b = B - 1; b >= 0; b--) { path[b] = s; s = back[b * (S + 1) + s]; }
    return path;
  };

  let path = decode(() => 0);
  // metre: harmony changes on the bar line, sometimes mid-bar, rarely on beats 2 and 4. The
  // phase where the first pass changes chord most often is taken as beat 1.
  {
    const ph = [0, 0, 0, 0];
    let n = 0;
    for (let b = 1; b < B; b++) if (path[b] !== path[b - 1] && path[b] !== S) { ph[b % 4]++; n++; }
    let one = 0;
    for (let k = 1; k < 4; k++) if (ph[k] > ph[one]) one = k;
    if (n >= 4 && ph[one] >= 0.35 * n) {
      const mult = [0.7, 2.2, 1.1, 2.2];
      changeAt = b => opt.change * mult[(b - one + 4) % 4];
      path = decode(() => 0);
    }
  }
  // key prior: chords that belong to the key the first pass implies get a small bonus
  const key = keyOfPath(path, beats, S);
  let keyBonus = (_s: number) => 0;
  if (key) {
    const scale = key.minor ? [0, 2, 3, 5, 7, 8, 10, 11] : [0, 2, 4, 5, 7, 9, 11];
    const inKey = new Set(scale.map(d => (key.tonic + d) % 12));
    keyBonus = s => {
      if (s === S) return 0;
      const ct = CHORD_TYPES[Math.floor(s / 12)], r = s % 12;
      return ct.tones.every(t => inKey.has((r + t) % 12)) ? opt.keyBonus : 0;
    };
    path = decode(keyBonus);
  }
  // song vocabulary: a song uses a handful of chords. Chords the last pass held for less than a
  // bar and a half in total (a solo note bending the chroma, a passing voicing) must now beat
  // the established ones by a margin; the plain triad or power chord on the same root stays cheap.
  if (B >= 16) {
    const held = new Float64Array(S + 1);
    for (let b = 0; b < B; b++) held[path[b]]++;
    const vocab = new Set<number>();
    for (let s = 0; s < S; s++) if (held[s] >= 6) vocab.add(s);
    if (vocab.size >= 2) {
      const roots = new Set([...vocab].map(s => s % 12));
      path = decode(s => {
        if (s === S || vocab.has(s)) return keyBonus(s);
        const q = CHORD_TYPES[Math.floor(s / 12)].q;
        const plainOnKnownRoot = roots.has(s % 12) && (q === 'maj' || q === 'min' || q === '5');
        return keyBonus(s) - (plainOnKnownRoot ? 0.03 : opt.vocabPenalty);
      });
    }
  }

  // spans
  const out: Chord[] = [];
  for (let b = 0; b < B;) {
    let e = b + 1;
    while (e < B && path[e] === path[b]) e++;
    const s = path[b];
    let margin = 0;
    for (let k = b; k < e; k++) {
      const row = score.subarray(k * (S + 1), (k + 1) * (S + 1));
      let second = -Infinity;
      for (let j = 0; j <= S; j++) if (j !== s && row[j] > second) second = row[j];
      margin += Math.max(0, Math.min(1, (row[s] - second) / 0.15 + 0.5));
    }
    const root = s === S ? 0 : s % 12;
    const q: ChordQuality = s === S ? 'N' : CHORD_TYPES[Math.floor(s / 12)].q;
    const start = Math.max(0, beats[b]);
    if (beats[e] - start < 0.05) { b = e; continue; }
    const ch: Chord = { t: +start.toFixed(3), d: +(Math.min(duration, beats[e]) - start).toFixed(3), root, q, conf: +(margin / (e - b)).toFixed(2) };
    if (q !== 'N') {
      // slash chord: a chord tone other than the root clearly owns the bass
      const bv = new Float64Array(12);
      for (let k = b; k < e; k++) for (let j = 0; j < 12; j++) bv[j] += bas[k * 12 + j];
      let top = 0;
      for (let j = 1; j < 12; j++) if (bv[j] > bv[top]) top = j;
      if (top !== root && chordTones(root, q).includes(top) && bv[top] > 1.6 * bv[root]) ch.bass = top;
    }
    out.push(ch);
    b = e;
  }
  return out;
}

/**
 * Bar phase from the harmony: chords tend to change on the bar line, so the beat (mod
 * beatsPerBar) that collects the most chord-change weight is the downbeat. Changes between
 * chords held for two beats or more count fully; quick passing chords count less. Returns
 * undefined when the evidence is thin or split, and keeps the tracker's phase on a near tie.
 */
export function downbeatFromChords(grid: BeatGrid, chords: Chord[]): number | undefined {
  const beats = grid.beats, bpb = grid.beatsPerBar || 4;
  if (beats.length < bpb * 2 || chords.length < 3) return undefined;
  const ibi = 60 / grid.bpm;
  const w = new Array(bpb).fill(0);
  let total = 0;
  for (let i = 1; i < chords.length; i++) {
    const a = chords[i - 1], c = chords[i];
    if (c.q === 'N') continue; // stopping is not a change to count
    let j = 0, lo = 0, hi = beats.length - 1;
    while (lo <= hi) { const m = (lo + hi) >> 1; if (beats[m] <= c.t) { j = m; lo = m + 1; } else hi = m - 1; }
    if (j + 1 < beats.length && beats[j + 1] - c.t < c.t - beats[j]) j++;
    if (Math.abs(beats[j] - c.t) > 0.3 * ibi) continue;
    const held = Math.min(1, c.d / (2 * ibi)) * (a.q === 'N' ? 0.5 : Math.min(1, a.d / (2 * ibi)));
    const wt = held * Math.sqrt(Math.max(0.05, c.conf));
    w[j % bpb] += wt;
    total += wt;
  }
  if (total < 1.5) return undefined;
  let best = 0;
  for (let k = 1; k < bpb; k++) if (w[k] > w[best]) best = k;
  if (w[best] < 0.45 * total) return undefined;
  const cur = ((grid.downbeat % bpb) + bpb) % bpb;
  return w[cur] >= 0.85 * w[best] ? cur : best;
}

/** Krumhansl-Kessler key of a chord path (duration-weighted chord tones). */
function keyOfPath(path: Int32Array, beats: number[], S: number): { tonic: number; minor: boolean } | undefined {
  const h = new Float64Array(12);
  for (let b = 0; b < path.length; b++) {
    const s = path[b];
    if (s === S) continue;
    const ct = CHORD_TYPES[Math.floor(s / 12)], r = s % 12, d = beats[b + 1] - beats[b];
    ct.tones.forEach((t, i) => (h[(r + t) % 12] += d * (i === 0 ? 1.5 : 1)));
  }
  if (h.every(v => v === 0)) return undefined;
  return keyOfHistogram(h);
}

const KK_MAJ = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MIN = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
export function keyOfHistogram(h: ArrayLike<number>): { tonic: number; minor: boolean; score: number } {
  const corr = (p: number[], r: number) => {
    let mx = 0, my = 0;
    for (let i = 0; i < 12; i++) { mx += h[(i + r) % 12]; my += p[i]; }
    mx /= 12; my /= 12;
    let sxy = 0, sxx = 0, syy = 0;
    for (let i = 0; i < 12; i++) { const a = h[(i + r) % 12] - mx, b = p[i] - my; sxy += a * b; sxx += a * a; syy += b * b; }
    return sxy / Math.sqrt(sxx * syy + 1e-12);
  };
  let best = { tonic: 0, minor: false, score: -2 };
  for (let r = 0; r < 12; r++) {
    const a = corr(KK_MAJ, r), b = corr(KK_MIN, r);
    if (a > best.score) best = { tonic: r, minor: false, score: a };
    if (b > best.score) best = { tonic: r, minor: true, score: b };
  }
  return best;
}

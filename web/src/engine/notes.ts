// Contour -> notes. Turns a frame-level lead contour into musically meaningful notes, keeping
// what happens *inside* a note (bends, releases, vibrato, slides, dives, tremolo) as note
// attributes — the way a guitarist thinks about it ("fret 15, bend a whole step, release").
//
// Key idea: abrupt pitch steps (hammer-ons, pull-offs, taps, new picked notes) make the tracked
// contour jump, so the contour is first cut into continuous "pieces" at jumps and gaps. Inside a
// piece every pitch change is continuous — a bend, release, slide, whammy move or vibrato — and is
// interpreted on a low-passed copy of the contour so vibrato does not fragment the note.

import type { Articulation, Note, Vibrato } from './types.ts';
import { CONTOUR_STEP } from './types.ts';

export interface ContourInput {
  midi: Float64Array;     // MIDI float per frame (NaN unvoiced), NOT tuning-corrected
  energy: Float32Array;   // lead harmonic energy, dB
  bright?: Float32Array;  // energy of the lead's upper harmonics (3rd..8th), dB: a pick resets them
  strength: Float32Array; // salience strength on path
  flux: Float32Array;     // onset strength
  hop: number;            // seconds per frame
  t0: number;             // time of frame 0 centre
}

export interface Segmented {
  notes: Note[];
  tuningCents: number;
  corrected: Float64Array;
  /** onset evidence at each note start: flux peak (MAD units) and lead-energy rise (dB) */
  evidence: Map<string, { os: number; rise: number }>;
}

export interface SegmentOptions {
  minNote: number;     // shortest note kept (s)
  jump: number;        // semitones per frame that counts as an abrupt step
  pickDb: number;      // lead-energy rise (dB) that marks a fresh attack
  stableSlope: number; // semitones/s below which the smoothed contour counts as resting
}

export const defaultSegmentOptions: SegmentOptions = { minNote: 0.035, jump: 0.35, pickDb: 4, stableSlope: 4 };

const isNum = (v: number) => !Number.isNaN(v);

function quant(arr: number[], q: number): number {
  if (!arr.length) return NaN;
  const s = arr.slice().sort((x, y) => x - y);
  return s[Math.min(s.length - 1, Math.max(0, Math.round(q * (s.length - 1))))];
}

/** Weighted circular mean of fractional semitone deviations over stable frames. */
export function estimateTuning(midi: Float64Array, strength: Float32Array): number {
  let sx = 0, sy = 0;
  for (let t = 3; t < midi.length - 3; t++) {
    const a = midi[t - 3], b = midi[t], c = midi[t + 3];
    if (!isNum(a) || !isNum(b) || !isNum(c)) continue;
    if (Math.abs(c - a) > 0.08 || Math.abs(b - (a + c) / 2) > 0.05) continue;
    const w = Math.min(2, strength[t]);
    const ang = 2 * Math.PI * b;
    sx += w * Math.cos(ang); sy += w * Math.sin(ang);
  }
  if (sx === 0 && sy === 0) return 0;
  return Math.atan2(sy, sx) / (2 * Math.PI); // semitones, (-0.5, 0.5]
}

/** Onset peaks: flux above an adaptive (median + k*MAD) threshold and a local max within ±30 ms. */
export function pickOnsets(flux: Float32Array, hop: number, k = 2.2): Float32Array {
  const T = flux.length, half = Math.round(0.15 / hop), out = new Float32Array(T);
  const w = Math.round(0.03 / hop);
  const win: number[] = [];
  for (let t = 0; t < T; t++) {
    let isMax = true;
    for (let j = Math.max(0, t - w); j <= Math.min(T - 1, t + w); j++) if (flux[j] > flux[t]) { isMax = false; break; }
    if (!isMax || flux[t] <= 0) continue;
    win.length = 0;
    for (let j = Math.max(0, t - half); j < Math.min(T, t + half + 1); j += 2) win.push(flux[j]);
    win.sort((a, b) => a - b);
    const med = win[win.length >> 1];
    const dev = win.map(v => Math.abs(v - med)).sort((a, b) => a - b);
    const mad = dev[dev.length >> 1] + 1e-6;
    if (flux[t] > med + k * mad) out[t] = (flux[t] - med) / mad;
  }
  return out;
}

function movingAverage(m: Float64Array, a: number, b: number, half: number): Float64Array {
  const n = b - a, out = new Float64Array(n);
  const pre = new Float64Array(n + 1);
  for (let i = 0; i < n; i++) pre[i + 1] = pre[i] + m[a + i];
  for (let i = 0; i < n; i++) {
    const lo = Math.max(0, i - half), hi = Math.min(n, i + half + 1);
    out[i] = (pre[hi] - pre[lo]) / (hi - lo);
  }
  return out;
}

interface Plateau { a: number; b: number; level: number; base: number; vib: boolean; }

/**
 * Vibrato-proof smoothing. A 120 ms moving average only halves a 5 Hz vibrato, so a wide or
 * slow vibrato would read as a string of bends. Where the contour oscillates (3–11 Hz, at least
 * 1.5 cycles, under ±1.2 semitones), re-smooth with a window of exactly one vibrato period,
 * which cancels the oscillation and leaves the pitch the player is centred on.
 */
function deVibrato(m: Float64Array, a: number, b: number, lp: Float64Array, hop: number): Float64Array {
  const n = b - a, cross: number[] = [];
  let sign = 0;
  for (let i = 0; i < n; i++) {
    const d = m[a + i] - lp[i];
    const sg = d > 0.05 ? 1 : d < -0.05 ? -1 : 0;
    if (sg && sg !== sign) { if (sign) cross.push(i); sign = sg; }
  }
  const out = lp.slice();
  let r0 = 0;
  for (let k = 1; k <= cross.length; k++) {
    const gap = k < cross.length ? (cross[k] - cross[k - 1]) * hop : 0;
    if (k < cross.length && gap >= 0.045 && gap <= 0.17) continue;
    const halves = k - 1 - r0;
    if (halves >= 3) {
      const period = (2 * (cross[k - 1] - cross[r0])) / halves; // frames
      const half = Math.max(2, Math.round(period / 2));
      const i0 = Math.max(0, cross[r0] - half), i1 = Math.min(n, cross[k - 1] + half);
      let lo = Infinity, hi = -Infinity;
      for (let i = i0; i < i1; i++) { const d = m[a + i] - lp[i]; lo = Math.min(lo, d); hi = Math.max(hi, d); }
      if (hi - lo <= 2.4) {
        const ma = movingAverage(m, a, b, half);
        for (let i = i0; i < i1; i++) out[i] = ma[i];
      }
    }
    r0 = k;
  }
  return out;
}

function vibratoOf(m: Float64Array, lp: Float64Array, a: number, b: number, off: number, hop: number): Vibrato | undefined {
  const n = b - a;
  if (n * hop < 0.16) return undefined;
  const d: number[] = [];
  for (let t = a; t < b; t++) d.push(m[t] - lp[t - off]);
  let sign = 0, cross = 0, first = -1, last = -1;
  for (let i = 0; i < d.length; i++) {
    const sg = d[i] > 0.04 ? 1 : d[i] < -0.04 ? -1 : 0;
    if (sg !== 0 && sg !== sign) {
      if (sign !== 0) { cross++; if (first < 0) first = i; last = i; }
      sign = sg;
    }
  }
  if (cross < 3) return undefined;
  const span = (last - first) * hop;
  const rate = span > 0 ? (cross - 1) / 2 / span : 0;
  let ss = 0;
  for (const v of d) ss += v * v;
  const depth = 2 * Math.SQRT2 * Math.sqrt(ss / d.length);
  if (rate < 3 || rate > 11 || depth < 0.2) return undefined;
  return { rate: +rate.toFixed(1), depth: +depth.toFixed(2), kind: 'finger' };
}

/**
 * Resting points of a piece: frames where the low-passed contour moves slower than
 * `stableSlope`, grouped while they stay within ±0.45 semitone.
 */
function plateausOf(m: Float64Array, lp: Float64Array, a: number, b: number, hop: number, minLen: number, stableSlope: number): Plateau[] {
  const n = b - a, k = 3, out: Plateau[] = [];
  const stable = new Uint8Array(n);
  for (let i = 0; i < n; i++) {
    const i0 = Math.max(0, i - k), i1 = Math.min(n - 1, i + k);
    const slope = i1 > i0 ? Math.abs(lp[i1] - lp[i0]) / ((i1 - i0) * hop) : 0;
    stable[i] = slope < stableSlope ? 1 : 0;
  }
  let i = 0;
  while (i < n) {
    if (!stable[i]) { i++; continue; }
    let j = i;
    const vals: number[] = [];
    let ref = lp[i];
    while (j < n && stable[j] && Math.abs(lp[j] - ref) <= 0.45) {
      vals.push(lp[j]);
      if (vals.length === 8) ref = quant(vals, 0.5);
      j++;
    }
    if (j - i >= minLen) {
      const raw: number[] = [];
      for (let t = a + i; t < a + j; t++) raw.push(m[t]);
      const center = quant(vals, 0.5);
      const lo = quant(raw, 0.1);
      const spread = quant(raw, 0.9) - lo;
      let base = Math.round(center), vib = false;
      if (spread > 0.35) {
        vib = true;
        // finger vibrato only pushes up from the fretted pitch; a bar swings around it
        const errC = Math.abs(center - Math.round(center)), errLo = Math.abs(lo - Math.round(lo));
        base = errLo + 0.05 < errC ? Math.round(lo) : Math.round(center);
      }
      out.push({ a: a + i, b: a + j, level: center, base, vib });
    }
    i = j > i ? j : i + 1;
  }
  return out;
}

export function segment(input: ContourInput, opt: SegmentOptions = defaultSegmentOptions): Segmented {
  const { hop, t0, energy, flux } = input;
  const T = input.midi.length;
  const tuning = estimateTuning(input.midi, input.strength);
  const m = new Float64Array(T);
  for (let t = 0; t < T; t++) m[t] = input.midi[t] - tuning;

  // close 1-2 frame holes inside a continuous line
  for (let t = 1; t < T - 2; t++) {
    if (!isNum(m[t]) && isNum(m[t - 1])) {
      const nxt = isNum(m[t + 1]) ? t + 1 : isNum(m[t + 2]) ? t + 2 : -1;
      if (nxt > 0 && Math.abs(m[nxt] - m[t - 1]) < 0.3) for (let j = t; j < nxt; j++) m[j] = m[t - 1] + ((m[nxt] - m[t - 1]) * (j - t + 1)) / (nxt - t + 1);
    }
  }
  const minFrames = Math.max(3, Math.round(opt.minNote / hop));
  const onsets = pickOnsets(flux, hop);
  const time = (i: number) => t0 + i * hop;

  const ev: number[] = [];
  for (let t = 0; t < T; t++) if (isNum(m[t])) ev.push(energy[t]);
  const eRef = ev.length ? quant(ev, 0.95) : 0;

  const onsetNear = (f: number, w = 4) => {
    let best = 0;
    for (let j = Math.max(0, f - w); j <= Math.min(T - 1, f + w); j++) if (onsets[j] > best) best = onsets[j];
    return best;
  };
  const riseOf = (e: Float32Array, f: number) => {
    let pk = -200, mn = 200;
    for (let j = f; j < Math.min(T, f + Math.round(0.03 / hop)); j++) pk = Math.max(pk, e[j]);
    for (let j = Math.max(0, f - Math.round(0.025 / hop)); j < f; j++) mn = Math.min(mn, e[j]);
    return mn === 200 ? 12 : pk - mn;
  };
  const attackRise = (f: number) => riseOf(energy, f);
  // re-picking a ringing string: the pick stops it for a moment (a dip), then it rings again
  const repickRise = (f: number) => {
    let pk = -200, mn = 200;
    for (let j = f; j < Math.min(T, f + Math.round(0.04 / hop)); j++) pk = Math.max(pk, energy[j]);
    for (let j = Math.max(0, f - Math.round(0.025 / hop)); j < Math.min(T, f + Math.round(0.02 / hop)); j++) mn = Math.min(mn, energy[j]);
    return pk - mn;
  };
  // a pick (not a drum hit) re-excites the upper harmonics of the note that is already ringing
  const brightRise = (f: number) => (input.bright ? riseOf(input.bright, f) : 0);

  // ---- pieces: continuous runs between gaps and abrupt steps
  interface Piece { a: number; b: number; stepIn: boolean; }
  const pieces: Piece[] = [];
  const lowStart = (t: number, e: number) => {
    const v: number[] = [];
    for (let j = t; j < Math.min(e, t + Math.round(0.08 / hop)); j++) v.push(m[j]);
    return quant(v, 0.1);
  };
  for (let t = 0; t < T;) {
    if (!isNum(m[t])) { t++; continue; }
    let e = t + 1;
    for (;;) {
      while (e < T && isNum(m[e]) && Math.abs(m[e] - m[e - 1]) < opt.jump) e++;
      // a fast bend release drops abruptly, but back onto the fretted pitch: same note, not a new one
      if (e < T && isNum(m[e]) && m[e] < m[e - 1] && e - t > Math.round(0.08 / hop)) {
        const base = lowStart(t, e), up = m[e - 1] - base;
        if (up >= 0.9 && up <= 3.4 && Math.abs(m[e] - base) <= 0.6) { e++; continue; }
      }
      break;
    }
    pieces.push({ a: t, b: e, stepIn: t > 0 && isNum(m[t - 1]) });
    t = e;
  }

  let nid = 0;
  const notes: Note[] = [];
  const evidence = new Map<string, { os: number; rise: number }>();
  const make = (s: number, e: number, p: number, art: Articulation): Note => {
    let pk = -200, cf = 0;
    for (let j = s; j < Math.min(e, s + Math.round(0.05 / hop)); j++) pk = Math.max(pk, energy[j]);
    for (let j = s; j < e; j++) cf += Math.min(1, input.strength[j]);
    const id = 'n' + nid++;
    evidence.set(id, { os: +onsetNear(s).toFixed(1), rise: +attackRise(s).toFixed(1) });
    return {
      id, t: time(s), d: (e - s) * hop, p,
      vel: +Math.max(0.05, Math.min(1, Math.pow(10, (pk - eRef) / 40))).toFixed(2),
      conf: +(cf / Math.max(1, e - s)).toFixed(2), art,
    };
  };
  // provisional: attached to the previous note -> legato; refineArticulation() decides with context
  const startArt = (pc: Piece): Articulation => {
    const prev = notes[notes.length - 1];
    const gap = prev ? time(pc.a) - (prev.t + prev.d) : 1;
    return !prev || gap > 0.05 ? 'pick' : 'legato';
  };

  for (const pc of pieces) {
    const len = pc.b - pc.a;
    if (len < minFrames) {
      // tiny fragment: keep only if it bridges a fast legato run (handled by merge below)
      if (len >= 3) {
        const raw: number[] = [];
        for (let t = pc.a; t < pc.b; t++) raw.push(m[t]);
        const n = make(pc.a, pc.b, Math.round(quant(raw, 0.5)), startArt(pc));
        n.conf *= 0.5;
        notes.push(n);
      }
      continue;
    }
    const half = Math.max(2, Math.round(0.06 / hop));
    const lp = deVibrato(m, pc.a, pc.b, movingAverage(m, pc.a, pc.b, half), hop);
    const pls = plateausOf(m, lp, pc.a, pc.b, hop, Math.max(4, Math.round(0.03 / hop)), opt.stableSlope);
    const art0 = startArt(pc);

    if (!pls.length) {
      // a pure glide: dive bomb, fall-off, or a slide with no resting point
      const sP = lp[0], eP = lp[len - 1];
      const n = make(pc.a, pc.b, Math.round(sP), art0);
      if (sP - eP > 4 && len * hop > 0.2) n.dive = +(sP - eP).toFixed(1);
      else if (sP - eP > 0.8) n.slideOut = 'down';
      else if (eP - sP > 0.8) { n.p = Math.round(eP); n.slideIn = 'below'; }
      n.cont = contour(m, pc.a, pc.b, n.p, hop);
      notes.push(n);
      continue;
    }

    let cur = make(pc.a, pls[0].b, pls[0].base, art0);
    let curStart = pc.a;
    let base = pls[0].base;
    let bent = 0;
    // entry glide before the first resting point
    const lead = pls[0].a - pc.a;
    if (lead * hop > 0.035) {
      const sP = lp[0];
      if (sP < base - 0.7) {
        const amt = base - Math.round(sP);
        if (amt <= 3 && art0 === 'pick') { cur.p = base - amt; cur.bend = amt; bent = amt; base = cur.p; }
        else cur.slideIn = 'below';
      } else if (sP > base + 0.7) cur.slideIn = 'above';
    }
    const vibs: [number, number][] = [];
    if (pls[0].vib) vibs.push([pls[0].a, pls[0].b]);

    const close = (end: number) => {
      cur.d = (end - curStart) * hop;
      cur.cont = contour(m, curStart, end, cur.p, hop);
      notes.push(cur);
    };

    for (let k = 1; k < pls.length; k++) {
      const A = pls[k - 1], B = pls[k];
      const glideFrames = B.a - A.b;
      const fromBase = B.level - base;
      const step = B.level - A.level;
      if (B.vib) vibs.push([B.a, B.b]);
      if (Math.abs(step) < 0.5) continue; // same resting pitch, keep going
      // glide time: how long the raw contour takes to cover the middle 60% of the move (the
      // smoothed one would stretch every glide to the smoothing window)
      const lo20 = A.level + 0.2 * step, hi80 = A.level + 0.8 * step;
      const past = (v: number, x: number) => (step > 0 ? v >= x : v <= x);
      let g1 = B.a;
      for (let f = Math.max(A.a, A.b - 1); f < B.b; f++) if (past(m[f], hi80)) { g1 = f; break; }
      let g0 = g1;
      while (g0 > A.a && past(m[g0 - 1], lo20)) g0--;
      const glideSec = Math.max(1, g1 - g0 + 1) * hop / 0.6;
      // whammy/slow moves of more than 4 semitones stay one gesture
      if (Math.abs(step) > 4 && glideSec > 0.2) {
        if (step < 0) cur.dive = +Math.max(cur.dive ?? 0, base + bent - B.level).toFixed(1);
        continue;
      }
      const quickSlide = bent === 0 && glideSec < 0.095 && Math.abs(step) >= 1.5;
      if (fromBase > 0.55 && fromBase <= 3.3 && !quickSlide) {
        bent = Math.round(fromBase * 2) / 2;
        cur.bend = Math.max(cur.bend ?? 0, bent);
        continue;
      }
      if (bent > 0 && Math.abs(fromBase) < 0.5) { cur.release = true; bent = 0; continue; }
      if (bent === 0 && k === 1 && step < -0.55 && step >= -3.3 && art0 === 'pick' && (A.b - A.a) * hop < 0.3 && !cur.slideIn) {
        cur.p = B.base; cur.prebend = true; cur.release = true;
        cur.bend = Math.round((A.level - B.base) * 2) / 2;
        base = cur.p; bent = 0;
        continue;
      }
      // a slide to a new note
      const split = A.b + (glideFrames >> 1);
      close(split);
      cur = make(split, B.b, B.base, 'slide');
      curStart = split;
      base = B.base; bent = 0;
    }
    // exit glide after the last resting point
    const L = pls[pls.length - 1];
    const tail = pc.b - L.b;
    if (tail * hop > 0.04) {
      const eP = lp[len - 1];
      const drop = L.level - eP;
      if (drop > 4 && tail * hop > 0.2) cur.dive = +Math.max(cur.dive ?? 0, drop).toFixed(1);
      else if (drop > 0.9) {
        if (bent > 0 && Math.abs(eP - base) < 0.6) cur.release = true;
        else cur.slideOut = 'down';
      } else if (drop < -0.9) {
        // rising at the very end: a bend (slow, at most ~3 semitones) or a slide off upward (fast)
        const rise = -drop, hi80 = L.level + 0.8 * rise, lo20 = L.level + 0.2 * rise;
        let g1 = pc.b - 1;
        for (let f = L.b - 1; f < pc.b; f++) if (m[f] >= hi80) { g1 = f; break; }
        let g0 = g1;
        while (g0 > L.a && m[g0 - 1] >= lo20) g0--;
        const glideSec = Math.max(1, g1 - g0 + 1) * hop / 0.6;
        if (rise <= 3.3 && glideSec >= 0.07 && bent === 0) cur.bend = Math.max(cur.bend ?? 0, Math.round(rise * 2) / 2);
        else cur.slideOut = 'up';
      }
    }
    close(pc.b);
    // vibrato on the longest resting point of each note
    for (const [va, vb] of vibs) {
      const owner = notes.slice().reverse().find(n => time(va) >= n.t - 1e-6 && time(va) < n.t + n.d);
      if (!owner || owner.vib) continue;
      const v = vibratoOf(m, lp, va, vb, pc.a, hop);
      if (!v && !owner.bend && owner.d >= 0.2 && (vb - va) * hop >= 0.15) {
        // one wide, held wiggle (a quick bend and release) rather than a sustained vibrato
        const ex: number[] = [];
        for (let j = va; j < vb; j++) ex.push(m[j] - owner.p);
        const peak = quant(ex, 0.95), endV = ex[ex.length - 1];
        const held = ex.filter(x => x >= peak - 0.35).length * hop;
        if (peak >= 0.7 && peak <= 3.3 && held >= 0.06) { owner.bend = Math.round(peak * 2) / 2; if (endV < peak - 0.5) owner.release = true; }
      }
      if (v) {
        const seg: number[] = [];
        for (let j = va; j < vb; j++) seg.push(m[j] - owner.p - (owner.bend && !owner.release ? owner.bend : 0));
        v.kind = quant(seg, 0.08) < -0.2 ? 'bar' : 'finger';
        owner.vib = v;
      }
    }
  }

  // ---- merge fragments: very short notes glued between same-pitch neighbours
  const merged: Note[] = [];
  for (const n of notes) {
    const prev = merged[merged.length - 1];
    if (prev && n.p === prev.p && n.t - (prev.t + prev.d) < 0.02 && n.art !== 'pick' && !n.bend && !prev.dive) {
      prev.d = n.t + n.d - prev.t;
      if (n.cont && prev.cont) prev.cont = prev.cont.concat(n.cont);
      if (n.vib && !prev.vib) prev.vib = n.vib;
      if (n.slideOut) prev.slideOut = n.slideOut;
      continue;
    }
    merged.push(n);
  }

  // ---- octave slips: a short note an octave away from both neighbours that agree
  for (let i = 1; i < merged.length - 1; i++) {
    const a = merged[i - 1], n = merged[i], b = merged[i + 1];
    if (n.d > 0.2 || Math.abs(a.p - b.p) > 2) continue;
    for (const o of [12, -12]) {
      if (Math.abs(n.p - o - a.p) <= 2 && Math.abs(n.p - o - b.p) <= 2) { n.p -= o; n.conf *= 0.7; break; }
    }
  }

  // ---- tremolo picking: periodic attacks inside a sustained note (energy autocorrelation)
  const out: Note[] = [];
  for (const n of merged) {
    const a = Math.round((n.t - t0) / hop), b = Math.round((n.t + n.d - t0) / hop);
    if (n.d >= 0.3 && !n.dive) {
      const seg: number[] = [];
      for (let j = a; j < b; j++) seg.push(energy[j]);
      const mean = seg.reduce((x, y) => x + y, 0) / seg.length;
      const x = seg.map(v => v - mean);
      let e0 = 0;
      for (const v of x) e0 += v * v;
      const L0 = Math.round(0.04 / hop), L1 = Math.round(0.17 / hop);
      const acv: number[] = [];
      for (let L = L0 - 1; L <= L1 + 1; L++) {
        let c = 0;
        for (let j = L; j < x.length; j++) c += x[j] * x[j - L];
        acv.push(c / (e0 || 1));
      }
      // first clear local peak (alternate picking often makes the 2-stroke lag strongest)
      let best = 0, bestLag = 0, top = 0;
      for (let i = 1; i < acv.length - 1; i++) if (acv[i] > acv[i - 1] && acv[i] >= acv[i + 1]) top = Math.max(top, acv[i]);
      for (let i = 1; i < acv.length - 1; i++) {
        if (acv[i] > acv[i - 1] && acv[i] >= acv[i + 1] && acv[i] >= 0.6 * top) { best = acv[i]; bestLag = L0 - 1 + i; break; }
      }
      // require the energy to actually pulse (>= 3 dB swing) and repeat
      const swing = quant(seg, 0.9) - quant(seg, 0.1);
      if (best > 0.3 && swing > 3 && n.d / (bestLag * hop) >= 3) { n.trem = +(1 / (bestLag * hop)).toFixed(1); n.art = 'pick'; }
    }
    // repeated picking of one pitch: strong attacks well inside the note
    const cuts: number[] = [];
    if (!n.trem && n.d > 0.15) {
      // only where the pitch still sits on the fretted note (a bend or dive starts a gesture)
      let steady = b;
      if ((n.bend || n.dive || n.slideIn) && n.cont) {
        const k = n.cont.findIndex(v => Math.abs(v) > 0.5);
        steady = k < 0 ? b : n.slideIn ? a : Math.min(b, a + Math.round((k * CONTOUR_STEP) / hop) - 2);
      }
      for (let j = a + minFrames; j < Math.min(steady, b - minFrames); j++) {
        const rise = attackRise(j);
        if (onsets[j] > 6 && (rise > opt.pickDb + 3 || repickRise(j) > opt.pickDb + 2 || brightRise(j) > 9)) {
          if (!cuts.length || j - cuts[cuts.length - 1] >= minFrames * 2) cuts.push(j);
        }
      }
    }
    if (!cuts.length) { out.push(n); continue; }
    const bounds = [a, ...cuts, b];
    for (let i = 0; i < bounds.length - 1; i++) {
      const part: Note = { ...n, id: i === 0 ? n.id : n.id + 'r' + i, t: time(bounds[i]), d: (bounds[i + 1] - bounds[i]) * hop, art: i === 0 ? n.art : 'pick' };
      if (i > 0) evidence.set(part.id, { os: 99, rise: 99 });
      if (i < bounds.length - 2) { delete part.slideOut; delete part.dive; delete part.vib; }
      if (i > 0) delete part.slideIn;
      if (n.cont) {
        const s0 = Math.round((part.t - n.t) / CONTOUR_STEP), s1 = Math.round((part.t + part.d - n.t) / CONTOUR_STEP);
        part.cont = n.cont.slice(s0, Math.max(s0 + 1, s1));
      }
      out.push(part);
    }
  }

  const final = out.filter(n => n.d >= 0.025 && (n.d >= opt.minNote || n.art !== 'pick'));
  return { notes: final, tuningCents: Math.round(tuning * 100), corrected: m, evidence };
}

function contour(m: Float64Array, a: number, b: number, p: number, hop: number): number[] {
  const step = Math.max(1, Math.round(CONTOUR_STEP / hop)), c: number[] = [];
  for (let j = a; j < b; j += step) c.push(isNum(m[j]) ? +(m[j] - p).toFixed(2) : 0);
  return c;
}

/**
 * Decide articulations with musical context. In high-gain recordings, taps, pull-offs and pick
 * strokes all look percussive, so onset evidence only tips the balance outside fast runs.
 */
export function refineArticulation(notes: Note[], evidence?: Map<string, { os: number; rise: number }>): void {
  const ev = (n: Note) => evidence?.get(n.id) ?? { os: 0, rise: 0 };
  // fast runs: consecutive notes with short inter-onset intervals and no real gaps
  const runId = new Int32Array(notes.length).fill(-1);
  let rid = 0;
  for (let i = 1; i < notes.length; i++) {
    const a = notes[i - 1], b = notes[i];
    const ioi = b.t - a.t, gap = b.t - (a.t + a.d);
    if (ioi < 0.17 && gap < 0.045) {
      if (runId[i - 1] < 0) runId[i - 1] = rid++;
      runId[i] = runId[i - 1];
    }
  }
  for (let i = 0; i < notes.length; i++) {
    const n = notes[i], p = notes[i - 1];
    if (n.trem) { n.art = 'pick'; continue; }
    if (!p) { if (n.art === 'legato') n.art = 'pick'; continue; }
    const gap = n.t - (p.t + p.d);
    if (gap > 0.06 && n.art !== 'slide') { n.art = 'pick'; continue; }
    if (n.art !== 'legato') continue;
    const e = ev(n);
    const inRun = runId[i] >= 0 && runId[i] === runId[i - 1];
    const picked = inRun ? e.os > 30 && e.rise > 9 : !(e.os < 3 && e.rise < 3);
    n.art = picked || n.p === p.p ? 'pick' : n.p > p.p ? 'hammer' : 'pull';
  }
  // taps: in a fast run, a short peak note that falls at least 5 semitones straight onto the next
  // note (the tapping finger pulls off to the fretting hand), or within 3 notes when the run loops
  // a cell, as tapping licks do. Then any other peak of that run on the same pitch is the tapping
  // finger coming back to the same fret.
  const taps = new Set<number>();
  const isPeak = (i: number) => {
    const n = notes[i], prev = notes[i - 1], next = notes[i + 1];
    return !!prev && !!next && runId[i] >= 0 && runId[i + 1] === runId[i] && n.art !== 'slide' && !n.bend && n.d < 0.2 && n.p > prev.p && n.p > next.p;
  };
  // a run that cycles through the same cell of notes (tapping licks are loops)
  const runCycles = new Map<number, boolean>();
  const cycles = (r: number) => {
    if (runCycles.has(r)) return runCycles.get(r)!;
    const ps = notes.filter((_, i) => runId[i] === r).map(n => n.p);
    let ok = false;
    for (let k = 3; k <= 8 && !ok; k++) {
      if (ps.length < 2 * k) break;
      let same = 0;
      for (let i = 0; i + k < ps.length; i++) if (ps[i] === ps[i + k]) same++;
      ok = same >= 0.8 * (ps.length - k);
    }
    runCycles.set(r, ok);
    return ok;
  };
  const dropWithin3 = (i: number) => {
    let lowest = notes[i + 1].p;
    for (let j = i + 1; j < Math.min(notes.length, i + 4) && runId[j] === runId[i]; j++) lowest = Math.min(lowest, notes[j].p);
    return notes[i].p - lowest;
  };
  const tapPitch = new Map<number, Set<number>>();
  for (let i = 1; i < notes.length - 1; i++) {
    if (isPeak(i) && (notes[i].p - notes[i + 1].p >= 5 || (dropWithin3(i) >= 5 && cycles(runId[i])))) {
      taps.add(i);
      if (!tapPitch.has(runId[i])) tapPitch.set(runId[i], new Set());
      tapPitch.get(runId[i])!.add(notes[i].p);
    }
  }
  for (let i = 1; i < notes.length - 1; i++) if (isPeak(i) && tapPitch.get(runId[i])?.has(notes[i].p)) taps.add(i);
  // a run with taps is played entirely legato
  const tapRuns = new Set<number>();
  for (const i of taps) { notes[i].art = 'tap'; tapRuns.add(runId[i]); }
  for (let i = 1; i < notes.length; i++) {
    if (taps.has(i) || !tapRuns.has(runId[i]) || runId[i - 1] !== runId[i]) continue;
    const n = notes[i], p = notes[i - 1];
    if (n.art !== 'slide') n.art = n.p > p.p ? 'hammer' : n.p < p.p ? 'pull' : n.art;
  }
}

// Strummed-chord playback: six Karplus–Strong strings plucked in strum order (low to high on a
// downstroke, high to low on an upstroke) a few milliseconds apart. Strings left out of the next
// chord are muted. Used for play-along in the rhythm view and for synthetic chord tests.

import type { Chord, Tuning } from './types.ts';
import { chordShape, shapePitches } from './chordshapes.ts';
import { biquad } from './dsp.ts';

export interface StrumEvent { t: number; dir: 'D' | 'U'; acc?: number }

export interface StrumRenderOptions {
  sr: number;
  from?: number;
  to?: number;
  speed?: number;
  countIn?: number;
  clicks?: number[];
  accent?: number[];
  gain?: number;
  drive?: number;
  // used by the playback voices (voice.ts); the defaults give the test signal unchanged
  seed?: number;
  detune?: number;     // cents
  pickPos?: number;    // default 0.13
  tone?: boolean;      // apply drive and the speaker filter (default true)
}

const midiHz = (m: number) => 440 * Math.pow(2, (m - 69) / 12);

export function renderStrums(chords: Chord[], strums: StrumEvent[], tuning: Tuning, o: StrumRenderOptions): Float32Array {
  const sr = o.sr, speed = o.speed ?? 1, lead = o.countIn ?? 0;
  const from = o.from ?? 0;
  const to = o.to ?? (chords.length ? chords[chords.length - 1].t + chords[chords.length - 1].d : 1);
  const total = Math.max(1, Math.ceil(((to - from + lead) / speed) * sr) + 1);
  const out = new Float32Array(total);
  const toOut = (t: number) => (t - from + lead) / speed;
  const nS = tuning.strings.length;
  const maxDelay = Math.ceil(sr / 30) + 4;
  const strings = Array.from({ length: nS }, () => ({
    buf: new Float32Array(maxDelay), w: 0, L: 100, g: 0, S: 0.12, prev: 0, on: false,
    exPos: -1, exLen: 0, exAmp: 0, exLp: 0, pitch: 0,
  }));
  let seed = o.seed ?? 4242;
  const det = (o.detune ?? 0) / 100, beta = o.pickPos ?? 0.13;
  const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296 - 0.5; };
  const chordAt = (t: number) => chords.find(c => t >= c.t - 0.03 && t < c.t + c.d - 0.03);

  // schedule string plucks
  type Ev = { s: number; at: number; pitch: number | null; amp: number };
  const evs: Ev[] = [];
  for (const st of strums) {
    if (st.t < from - 0.05 || st.t > to) continue;
    const ch = chordAt(st.t);
    if (!ch || ch.q === 'N') continue;
    const sh = chordShape(ch.root, ch.q, tuning);
    if (!sh) continue;
    const ps = shapePitches(sh, tuning);
    let order = ps.map((p, i) => (p === null ? -1 : i)).filter(i => i >= 0);
    if (st.dir === 'U') order = order.reverse().slice(0, 4); // upstrokes catch the top strings
    const base = (st.dir === 'D' ? 1 : 0.7) * (0.65 + 0.35 * (st.acc ?? 0.5));
    order.forEach((s, k) => evs.push({ s, at: toOut(st.t) + (k * (st.dir === 'D' ? 0.009 : 0.007)) / speed, pitch: ps[s], amp: base }));
    // strings not in this shape are muted by the fretting hand
    ps.forEach((p, s) => { if (p === null) evs.push({ s, at: toOut(st.t), pitch: null, amp: 0 }); });
  }
  evs.sort((a, b) => a.at - b.at);

  let ei = 0;
  for (let i = 0; i < total; i++) {
    const t = i / sr;
    while (ei < evs.length && evs[ei].at <= t) {
      const e = evs[ei++], S = strings[e.s];
      if (e.pitch === null) { S.on = false; continue; }
      const f = midiHz(e.pitch + det);
      const wv = (2 * Math.PI * f) / sr, cosw = Math.cos(wv);
      const h = Math.sqrt(1 - 2 * S.S * (1 - S.S) * (1 - cosw));
      S.g = Math.min(1, Math.pow(10, -10 / 20 / f) / h);
      S.L = Math.min(maxDelay - 3, sr / f - Math.atan2(S.S * Math.sin(wv), 1 - S.S + S.S * cosw) / wv);
      S.on = true; S.pitch = e.pitch;
      for (let j = 0; j < maxDelay; j++) S.buf[j] *= 0.35; // the pick meets the ringing string
      S.exPos = 0; S.exLen = Math.max(8, Math.round(sr / f)); S.exAmp = e.amp;
    }
    let mix = 0;
    for (let s = 0; s < nS; s++) {
      const S = strings[s];
      const rp = S.w - S.L, i0 = Math.floor(rp), fr = rp - i0;
      const a = S.buf[(i0 + maxDelay) % maxDelay], b = S.buf[(i0 + 1 + maxDelay) % maxDelay];
      const d = a * (1 - fr) + b * fr;
      let y = (S.on ? S.g : 0.985) * ((1 - S.S) * d + S.S * S.prev);
      S.prev = d;
      if (S.exPos >= 0) {
        const u = S.exPos / S.exLen;
        const tri = (u < beta ? u / beta : (1 - u) / (1 - beta)) - 0.5;
        S.exLp += 0.3 * (rnd() - S.exLp);
        y += S.exAmp * (1.4 * tri + 0.4 * S.exLp);
        if (++S.exPos >= S.exLen) S.exPos = -1;
      }
      S.buf[S.w] = y;
      S.w = (S.w + 1) % maxDelay;
      mix += y;
    }
    out[i] = mix;
  }
  const drive = o.tone === false ? 0 : o.drive ?? 0.2;
  if (drive > 0) { const k = 1 + drive * 6; for (let i = 0; i < total; i++) out[i] = Math.tanh(out[i] * 0.4 * k) / Math.tanh(k); }
  if (o.tone !== false) {
    biquad(out, 'lowpass', Math.min(5000, sr * 0.45), sr, 0.8);
    biquad(out, 'highpass', 70, sr);
  }
  let pk = 0;
  for (let i = 0; i < total; i++) pk = Math.max(pk, Math.abs(out[i]));
  const norm = (o.gain ?? 0.6) / (pk || 1);
  for (let i = 0; i < total; i++) out[i] *= norm;
  if (o.clicks?.length) {
    const acc = new Set(o.accent ?? []);
    o.clicks.forEach((c, k) => {
      const s0 = Math.round(toOut(c) * sr);
      if (s0 < 0 || s0 >= total) return;
      const f = acc.has(k) ? 1760 : 1320, len = Math.round(0.03 * sr);
      for (let j = 0; j < len && s0 + j < total; j++) out[s0 + j] += 0.35 * Math.sin((2 * Math.PI * f * j) / sr) * Math.exp(-j / (0.006 * sr));
    });
  }
  return out;
}

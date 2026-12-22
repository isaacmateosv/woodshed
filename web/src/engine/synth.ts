// Karplus–Strong plucked-string synth with continuously variable pitch, so bends, slides,
// vibrato, dives and legato (no re-pluck) sound like guitar gestures. Pure: renders to a
// Float32Array, so it runs in a worker, in Node tests, or feeds an AudioBuffer.

import type { Note } from './types.ts';
import { biquad } from './dsp.ts';

export interface RenderOptions {
  sr: number;
  speed?: number;      // 1 = original tempo, 0.5 = half speed (pitch unchanged)
  from?: number;       // seconds (original timeline) where rendering starts
  to?: number;         // seconds (original timeline) where it ends
  drive?: number;      // 0 = clean, 1 = crunchy
  gain?: number;
  clicks?: number[];   // metronome click times (original timeline)
  accent?: number[];   // indices into clicks that get the accented click
  countIn?: number;    // seconds of count-in before `from` (original timeline)
  seed?: number;
  sustainDb?: number;  // decay while held, dB/s (default 14: an electric guitar with some gain)
  instrument?: 'guitar' | 'bass'; // speaker voicing (default guitar)
  // used by the playback voices (voice.ts); the defaults give the test signal unchanged
  pickPos?: number;    // where the string is plucked, as a share of its length (default 0.13)
  scrape?: number;     // brightness of the pick noise, 0..1 (default 0.3)
  detune?: number;     // cents
  tone?: boolean;      // apply drive and the speaker filter (default true)
}

const midiHz = (m: number) => 440 * Math.pow(2, (m - 69) / 12);

/** Pitch (MIDI float) of a note at time `u` seconds after its onset, from its technique tags. */
export function notePitchAt(n: Note, u: number, speed: number): number {
  const D = n.d / speed;
  let p = n.p;
  const b = n.bend ?? 0;
  if (b) {
    if (n.prebend) {
      const r0 = D * 0.35, r1 = r0 + Math.min(0.15, D * 0.3);
      p += u < r0 ? b : u < r1 ? b * (1 - (u - r0) / (r1 - r0)) : 0;
    } else {
      const up0 = Math.min(0.05, D * 0.15), up1 = up0 + Math.min(0.14 / Math.sqrt(speed), D * 0.35);
      let amt = u < up0 ? 0 : u < up1 ? b * ((u - up0) / (up1 - up0)) : b;
      if (n.release) {
        const r0 = D * 0.65, r1 = Math.min(D, r0 + Math.min(0.15, D * 0.3));
        if (u >= r0) amt = u < r1 ? b * (1 - (u - r0) / (r1 - r0)) : 0;
      }
      p += amt;
    }
  }
  if (n.slideIn) {
    const g = Math.min(0.07, D * 0.3);
    if (u < g) p += (n.slideIn === 'below' ? -2 : 2) * (1 - u / g);
  }
  if (n.slideOut) {
    const g0 = D * 0.7;
    if (u > g0) p += (n.slideOut === 'down' ? -5 : 3) * ((u - g0) / (D - g0));
  }
  if (n.dive) {
    const g0 = D * 0.25;
    if (u > g0) p -= n.dive * Math.min(1, (u - g0) / (D * 0.6));
  }
  if (n.vib) {
    const settle = Math.min(0.12, D * 0.25);
    if (u > settle) {
      const ph = 2 * Math.PI * n.vib.rate * (u - settle);
      const depth = n.vib.depth;
      p += n.vib.kind === 'bar' ? (depth / 2) * Math.sin(ph) : (depth / 2) * (1 - Math.cos(ph));
    }
  }
  return p;
}

const isLegato = (n: Note) => n.art === 'hammer' || n.art === 'pull' || n.art === 'slide' || n.art === 'legato';

export function renderNotes(notes: Note[], o: RenderOptions): Float32Array {
  const sr = o.sr, speed = o.speed ?? 1;
  const from = o.from ?? (notes[0]?.t ?? 0);
  const to = o.to ?? (notes.length ? Math.max(...notes.map(n => n.t + n.d)) + 0.3 : 0.5);
  const lead = o.countIn ?? 0;
  const total = Math.ceil(((to - from + lead) / speed) * sr) + 1;
  const out = new Float32Array(Math.max(1, total));
  const toOut = (t: number) => (t - from + lead) / speed;

  // string state
  const maxDelay = Math.ceil(sr / 30) + 4;
  const buf = new Float32Array(maxDelay);
  let w = 0;
  let seed = o.seed ?? 12345;
  const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296 - 0.5; };
  let lp = 0;

  // event list in output time
  const evs = notes.filter(n => n.t + n.d > from - 0.05 && n.t < to).map((n, i, arr) => {
    const start = toOut(n.t), end = toOut(n.t + n.d);
    const prev = arr[i - 1];
    const attached = prev && n.t - (prev.t + prev.d) < 0.04;
    return { n, start, end, excite: !(attached && isLegato(n)), tap: n.art === 'tap', prev: attached ? prev : undefined };
  });
  // a legato note keeps the string ringing: the fretting hand never lifts between it and its source
  for (let i = 0; i + 1 < evs.length; i++) if (!evs[i + 1].excite && evs[i + 1].prev) evs[i].end = Math.max(evs[i].end, evs[i + 1].start);

  let ei = 0;
  let cur: (typeof evs)[number] | null = null;
  let excitePos = -1, exciteLen = 0, exciteAmp = 0, exLp = 0;
  let nextTrem = Infinity;
  let lastF = -1, lastActive = false, S = 0.06, g = 1, L = 2;
  const sustainDb = o.sustainDb ?? 14; // dB per second lost while a note is held
  const beta = o.pickPos ?? 0.13, scrape = o.scrape ?? 0.3, det = (o.detune ?? 0) / 100;
  const startSample = 0;
  for (let i = startSample; i < total; i++) {
    const t = i / sr;
    while (ei < evs.length && evs[ei].start <= t) {
      cur = evs[ei++];
      // picks get a full noise burst; taps, hammers and pull-offs a smaller one (the finger hits or
      // plucks the string); slides get none
      const kick = cur.excite ? 1 : cur.tap ? 0.55 : cur.n.art === 'hammer' ? 0.3 : cur.n.art === 'pull' ? 0.25 : 0;
      if (kick > 0) {
        // a pick (not a hammer or tap) touches the ringing string before it releases it
        if (cur.excite && !cur.tap) for (let j = 0; j < maxDelay; j++) buf[j] *= 0.3;
        excitePos = 0;
        const f = midiHz(cur.n.p);
        exciteLen = Math.max(8, Math.round(sr / f));
        exciteAmp = kick * (0.55 + 0.45 * (cur.n.vel ?? 0.8));
      }
      nextTrem = cur.n.trem ? cur.start + 1 / (cur.n.trem * speed) : Infinity;
    }
    let p: number;
    let active = false;
    if (cur && t < cur.end + 0.01) {
      active = true;
      const u = t - cur.start;
      p = notePitchAt(cur.n, u * 1, speed);
      if (cur.n.art === 'slide' && cur.prev) {
        const g = Math.min(0.06, (cur.end - cur.start) * 0.3);
        if (u < g) p = cur.prev.p + (p - cur.prev.p) * (u / g);
      }
      if (t >= nextTrem) {
        excitePos = 0; exciteLen = Math.max(8, Math.round(sr / midiHz(p))); exciteAmp = 0.5;
        nextTrem += 1 / (cur.n.trem! * speed);
      }
    } else p = cur ? cur.n.p : 60;
    // Loop filter y = g·((1−S)·x[n] + S·x[n−1]), chosen so the string loses `dBps` per second at
    // any pitch (plain KS kills high notes far too fast), and the loop length is corrected by the
    // filter's phase delay so the note is in tune.
    const f = midiHz(p + det);
    if (f !== lastF || active !== lastActive) {
      lastF = f; lastActive = active;
      const wv = (2 * Math.PI * f) / sr;
      const rho = Math.pow(10, -(active ? sustainDb : 700) / 20 / f); // per-period gain target
      const cosw = Math.cos(wv);
      // a bright loop (small S) keeps upper harmonics alive like a steel string; g sets the decay
      S = 0.06;
      const h = Math.sqrt(1 - 2 * S * (1 - S) * (1 - cosw));
      g = Math.min(1, rho / h);
      const ph = Math.atan2(S * Math.sin(wv), 1 - S + S * cosw) / wv;
      L = Math.min(maxDelay - 3, Math.max(2, sr / f - ph));
    }
    // read delay line with linear interpolation
    const rp = w - L;
    const i0 = Math.floor(rp), fr = rp - i0;
    const a = buf[(i0 + maxDelay) % maxDelay], b = buf[(i0 + 1 + maxDelay) % maxDelay];
    const delayed = a * (1 - fr) + b * fr;
    let y = g * ((1 - S) * delayed + S * lp);
    lp = delayed;
    if (excitePos >= 0) {
      // the pluck: the string's displaced shape is a triangle peaking at the pick position
      // (~0.13 of the length), whose modes fall as sin(nπβ)/n² — a strong fundamental like a real
      // string — plus a little low-passed noise for the plectrum's scrape
      const u = excitePos / exciteLen;
      const tri = (u < beta ? u / beta : (1 - u) / (1 - beta)) - 0.5;
      exLp += scrape * (rnd() - exLp);
      y += exciteAmp * (1.6 * tri + 0.5 * exLp);
      if (++excitePos >= exciteLen) excitePos = -1;
    }
    buf[w] = y;
    w = (w + 1) % maxDelay;
    out[i] = y;
  }

  // tone: optional drive, then normalise
  const drive = o.tone === false ? 0 : o.drive ?? 0.35;
  if (drive > 0) {
    const k = 1 + drive * 6;
    for (let i = 0; i < total; i++) out[i] = Math.tanh(out[i] * k) / Math.tanh(k);
  }
  if (o.tone === false) {
    // raw string: the playback voice does its own amp and cabinet
  } else if (o.instrument === 'bass') {
    // bass cabinet: keep the fundamentals (down to 30 Hz), round off the top above ~2.5 kHz
    biquad(out, 'lowpass', Math.min(2500, sr * 0.45), sr, 0.7);
    biquad(out, 'highpass', 30, sr);
  } else {
    // speaker cabinet: guitar speakers roll off steeply above ~5 kHz
    biquad(out, 'lowpass', Math.min(5000, sr * 0.45), sr, 0.8);
    biquad(out, 'lowpass', Math.min(6500, sr * 0.45), sr, 0.6);
    biquad(out, 'highpass', 80, sr);
  }
  let pk = 0;
  for (let i = 0; i < total; i++) pk = Math.max(pk, Math.abs(out[i]));
  const norm = (o.gain ?? 0.6) / (pk || 1);
  for (let i = 0; i < total; i++) out[i] *= norm;

  // metronome clicks
  if (o.clicks?.length) {
    const acc = new Set(o.accent ?? []);
    o.clicks.forEach((c, k) => {
      const s0 = Math.round(toOut(c) * sr);
      if (s0 < 0 || s0 >= total) return;
      const f = acc.has(k) ? 1760 : 1320;
      const len = Math.round(0.03 * sr);
      for (let j = 0; j < len && s0 + j < total; j++) {
        out[s0 + j] += 0.35 * Math.sin((2 * Math.PI * f * j) / sr) * Math.exp(-j / (0.006 * sr));
      }
    });
  }
  return out;
}

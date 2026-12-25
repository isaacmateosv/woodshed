// Strum attacks from a full mix. Candidates come from the mid-band spectral flux (sharp timing);
// each is then checked for tonal evidence: a strum lights up new partials (sharp spectral peaks),
// while a hi-hat, snare or kick click lifts every frequency alike. The check compares the
// spectrum just before the attack with the one just after it, on the after-spectrum's prominent
// peaks against the valleys between them. Candidates outside any chord are dropped.

import { RealFFT, hann } from './dsp.ts';
import { pickOnsets } from './notes.ts';
import type { Chord } from './types.ts';

export interface Strum { t: number; a: number }
export interface StrumCandidate { t: number; v: number; tonal: number; ratio: number }

/** Attack candidates from a mid-band flux envelope: one per strum sweep (merge within 70 ms). */
export function strumCandidates(fluxMid: Float32Array, hop: number, t0: number): { t: number; v: number }[] {
  const on = pickOnsets(fluxMid, hop, 1.8);
  const merged: { t: number; v: number }[] = [];
  for (let t = 0; t < on.length; t++) {
    if (on[t] <= 0) continue;
    const r = { t: t0 + t * hop, v: on[t] };
    const last = merged[merged.length - 1];
    if (last && r.t - last.t < 0.07) { if (r.v > last.v) { last.v = r.v; last.t = r.t; } } else merged.push(r);
  }
  return merged;
}

/** Tonal evidence for each candidate: how much more the new partials rise than the noise floor. */
export function scoreStrums(x: Float32Array, sr: number, chords: Chord[], cands: { t: number; v: number }[]): StrumCandidate[] {
  const N = 2048;
  const fft = new RealFFT(N), win = hann(N);
  const buf = new Float64Array(N), mag = new Float64Array(N / 2 + 1);
  const k0 = Math.ceil((300 * N) / sr), k1 = Math.min(N / 2 - 1, Math.floor((4000 * N) / sr));
  const K = k1 - k0 + 1;
  const played = chords.filter(c => c.q !== 'N');
  const chordAt = (time: number) => {
    let lo = 0, hi = played.length - 1, j = -1;
    while (lo <= hi) { const m = (lo + hi) >> 1; if (played[m].t - 0.02 <= time) { j = m; lo = m + 1; } else hi = m - 1; }
    const c = j >= 0 ? played[j] : undefined;
    return c && time < c.t + c.d ? c : undefined;
  };
  const spec = (center: number, out: Float64Array) => {
    const s0 = Math.round(center * sr) - N / 2;
    for (let i = 0; i < N; i++) { const j = s0 + i; buf[i] = j >= 0 && j < x.length ? x[j] * win[i] : 0; }
    fft.magnitude(buf, mag);
    for (let k = 0; k < K; k++) out[k] = Math.log1p(100 * mag[k + k0]);
  };
  const before = new Float64Array(K), after = new Float64Array(K);
  const half = N / 2 / sr;
  return cands.map(c => {
    const ch = chordAt(c.t + 0.06) ?? chordAt(c.t);
    if (!ch) return { ...c, tonal: 0, ratio: 0 };
    spec(c.t - half - 0.004, before);
    spec(c.t + half + 0.012, after);
    // the rise on the after-spectrum's prominent peaks (new partials) against the rise in the
    // valleys between them: a strum lights up partials, noise lifts everything alike
    let sP = 0, nP = 0, sV = 0, nV = 0;
    const isPeak = new Uint8Array(K);
    for (let k = 3; k < K - 3; k++) {
      const a = after[k];
      if (a < after[k - 1] || a < after[k + 1]) continue;
      let lo = Infinity;
      for (let j = k - 3; j <= k + 3; j++) lo = Math.min(lo, after[j]);
      if (a - lo > 1.0) isPeak[k] = 1;
    }
    for (let k = 3; k < K - 3; k++) {
      const d = Math.max(0, after[k] - before[k]);
      if (isPeak[k]) { sP += d; nP++; } else if (!isPeak[k - 1] && !isPeak[k + 1]) { sV += d; nV++; }
    }
    const pv = sP / Math.max(1, nP), vv = sV / Math.max(1, nV);
    return { ...c, tonal: pv - vv, ratio: pv / (vv + 0.02) };
  });
}

/** Strums: candidates with tonal evidence, strength relative to the track's strong attacks. */
export function detectStrums(x: Float32Array, sr: number, chords: Chord[], cands: { t: number; v: number }[]): Strum[] {
  const scored = scoreStrums(x, sr, chords, cands);
  const tonals = scored.map(s => s.tonal).filter(v => v > 0).sort((a, b) => a - b);
  const tref = tonals.length ? tonals[Math.floor(tonals.length * 0.9)] : 1;
  let kept = scored.filter(s => s.tonal >= 0.25 * tref);
  // A ringing chord can put the flux reference down at the noise floor.
  // Match Rust gate_resonance, leaving ordinary strumming untouched.
  if (kept.length >= 8) {
    const power = (a: number, b: number) => {
      let sum = 0;
      for (let i = a + 1; i < b; i++) sum += (x[i] - x[i - 1]) ** 2;
      return sum / Math.max(1, b - a);
    };
    const attacks = kept.map(h => {
      const at = Math.min(x.length, Math.max(0, Math.floor(h.t * sr)));
      const before = power(Math.max(0, at - Math.floor(0.07 * sr)), at);
      const after = power(at, Math.min(x.length, at + Math.floor(0.12 * sr)));
      return { after, rising: after > 1.6 * before };
    });
    const levels = attacks.map(a => a.after).sort((a, b) => a - b);
    const peak = levels[levels.length - 1];
    if (attacks.filter(a => a.rising).length * 5 <= kept.length && peak >= 32 * levels[levels.length >> 1]) {
      kept = kept.filter((_, i) => attacks[i].rising && attacks[i].after >= 0.01 * peak);
    }
  }
  const str = (s: StrumCandidate) => s.v * Math.min(1, s.tonal / (0.5 * tref));
  const vals = kept.map(str).sort((a, b) => a - b);
  const ref = vals.length ? vals[Math.floor(vals.length * 0.9)] : 1;
  return kept.map(s => ({ t: +s.t.toFixed(3), a: +Math.min(1, str(s) / (ref || 1)).toFixed(2) }));
}

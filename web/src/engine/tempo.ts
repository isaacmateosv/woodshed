// Tempo + beat grid: autocorrelation tempo estimate with a log-normal prior around 120 BPM,
// then dynamic-programming beat tracking (Ellis 2007). Downbeat phase from low-band (kick) accents.

import type { BeatGrid } from './types.ts';

export function trackBeats(flux: Float32Array, fluxLow: Float32Array, hop: number, t0: number, bpmHint?: number): BeatGrid {
  const T = flux.length;
  if (T < 50) return { bpm: 120, beats: [], downbeat: 0, beatsPerBar: 4, confidence: 0 };
  // normalise onset envelope (high-pass by subtracting a local mean)
  const o = new Float64Array(T);
  const w = Math.round(0.4 / hop);
  let run = 0;
  const pre = new Float64Array(T + 1);
  for (let t = 0; t < T; t++) { run += flux[t]; pre[t + 1] = run; }
  for (let t = 0; t < T; t++) {
    const a = Math.max(0, t - w), b = Math.min(T, t + w + 1);
    o[t] = Math.max(0, flux[t] - (pre[b] - pre[a]) / (b - a));
  }
  let sd = 0;
  for (let t = 0; t < T; t++) sd += o[t] * o[t];
  sd = Math.sqrt(sd / T) || 1;
  for (let t = 0; t < T; t++) o[t] /= sd;

  // ---- tempo by autocorrelation
  const minLag = Math.round(60 / 220 / hop), maxLag = Math.min(T - 1, Math.round(60 / 45 / hop));
  let bestLag = Math.round(60 / 120 / hop), best = -Infinity;
  const ac = new Float64Array(maxLag + 2);
  let acMean = 0;
  for (let L = minLag; L <= maxLag + 1; L++) {
    let s = 0;
    for (let t = L; t < T; t++) s += o[t] * o[t - L];
    ac[L] = s / (T - L);
  }
  for (let L = minLag; L <= maxLag; L++) acMean += ac[L];
  acMean /= maxLag - minLag + 1;
  const center = bpmHint ?? 120;
  for (let L = minLag; L <= maxLag; L++) {
    const bpm = 60 / (L * hop);
    const prior = Math.exp(-0.5 * Math.pow(Math.log2(bpm / center) / (bpmHint ? 0.08 : 0.9), 2));
    // reward lags whose double also correlates (metrical support)
    const support = L * 2 <= maxLag + 1 ? 0.5 * ac[L * 2] : 0;
    const s = (ac[L] + support) * prior;
    if (s > best && ac[L] >= ac[L - 1] && ac[L] >= ac[L + 1]) { best = s; bestLag = L; }
  }
  // parabolic refinement
  const y0 = ac[bestLag - 1], y1 = ac[bestLag], y2 = ac[bestLag + 1];
  const den = y0 - 2 * y1 + y2;
  const lag = bestLag + (den !== 0 ? (0.5 * (y0 - y2)) / den : 0);
  const period = lag;
  const confidence = Math.max(0, Math.min(1, (y1 - acMean) / (Math.abs(y1) + 1e-9)));

  // ---- DP beat tracking
  const tight = 100;
  const C = new Float64Array(T), P = new Int32Array(T).fill(-1);
  const lo = Math.round(period / 2), hi = Math.round(period * 2);
  for (let t = 0; t < T; t++) {
    let bestS = 0, arg = -1;
    for (let tau = t - hi; tau <= t - lo; tau++) {
      if (tau < 0) continue;
      const r = Math.log((t - tau) / period);
      const s = C[tau] - tight * r * r;
      if (arg < 0 || s > bestS) { bestS = s; arg = tau; }
    }
    C[t] = o[t] + (arg >= 0 ? bestS : 0);
    P[t] = arg;
  }
  // best end within the last period
  let end = T - 1, endS = -Infinity;
  for (let t = Math.max(0, T - Math.round(period)); t < T; t++) if (C[t] > endS) { endS = C[t]; end = t; }
  const idx: number[] = [];
  for (let t = end; t >= 0; t = P[t]) { idx.push(t); if (P[t] < 0) break; }
  idx.reverse();
  // extend grid backwards to the start so early notes have beats
  const beats = idx.map(i => t0 + i * hop);
  const ibi = beats.length > 2 ? median(beats.slice(1).map((b, i) => b - beats[i])) : period * hop;
  while (beats.length && beats[0] - ibi > -ibi * 0.5) beats.unshift(beats[0] - ibi);
  const lastT = t0 + T * hop;
  while (beats.length && beats[beats.length - 1] + ibi < lastT + ibi) beats.push(beats[beats.length - 1] + ibi);

  // ---- downbeat phase from kick accents (picks beat 1 or 3; user can shift)
  const at = (time: number) => {
    const f = Math.round((time - t0) / hop);
    let m = 0;
    for (let j = Math.max(0, f - 3); j <= Math.min(T - 1, f + 3); j++) m = Math.max(m, fluxLow[j]);
    return m;
  };
  const phase = [0, 0, 0, 0];
  beats.forEach((b, i) => { phase[i % 4] += at(b); });
  let downbeat = 0;
  for (let k = 1; k < 4; k++) if (phase[k] > phase[downbeat]) downbeat = k;

  return { bpm: +(60 / ibi).toFixed(1), beats: beats.map(b => +b.toFixed(4)), downbeat, beatsPerBar: 4, confidence: +confidence.toFixed(2) };
}

function median(a: number[]): number {
  const s = a.slice().sort((x, y) => x - y);
  return s.length ? s[s.length >> 1] : 0;
}

/** Re-grid with a fixed BPM (user override), keeping the phase of the detected grid. */
export function regrid(grid: BeatGrid, bpm: number, duration: number): BeatGrid {
  const ibi = 60 / bpm;
  const anchor = grid.beats.length ? grid.beats[Math.min(grid.beats.length - 1, grid.downbeat)] : 0;
  const beats: number[] = [];
  let b = anchor;
  while (b - ibi > -ibi * 0.5) b -= ibi;
  for (; b < duration + ibi; b += ibi) beats.push(+b.toFixed(4));
  const first = beats.findIndex(x => Math.abs(x - anchor) < ibi / 2);
  return { ...grid, bpm, beats, downbeat: Math.max(0, first) % 4 };
}

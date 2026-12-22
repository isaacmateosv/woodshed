// Lead-line pitch tracking for monophonic lines inside a full mix.
//
// Pipeline (Melodia-inspired, Salamon & Gómez 2012):
//   STFT -> spectral peaks (parabolic interpolation) -> harmonic-summation salience over
//   20-cent f0 bins -> Viterbi over (f0 bins + unvoiced) with an L1 pitch-jump cost computed in
//   O(K) per frame via a distance transform -> contour-level voicing filter -> per-frame f0
//   refinement from the harmonic peaks.
// Also produces an onset-strength envelope (SuperFlux, Böck & Widmer 2013) for beats and
// note re-articulation.

import { RealFFT, hann, hzToMidi } from './dsp.ts';
import type { Instrument } from './types.ts';

export interface PitchParams {
  sr: number;
  win: number;       // analysis window (samples)
  nfft: number;      // zero-padded FFT size
  hop: number;       // hop (samples)
  midiLo: number;    // lowest f0 candidate (MIDI)
  midiHi: number;    // highest f0 candidate (MIDI)
  binCents: number;  // salience resolution
  harmonics: number;
  alpha: number;     // harmonic weight decay
  maxPeaks: number;
  tiltLo: number;    // Hz: below this, peaks count less (the part's register starts here)
  tiltHi: number;    // Hz: above this, peaks count less
  salience: boolean; // false: onsets only (the chord part needs no lead line)
}

export function defaultParams(instrument: Instrument, sr = 22050): PitchParams {
  const bass = instrument === 'bass';
  return {
    sr,
    win: bass ? 2048 : 1024,
    nfft: bass ? 8192 : 4096,
    hop: 128,
    midiLo: bass ? 23 : 38,
    midiHi: bass ? 70 : 95,
    binCents: 20,
    harmonics: 10,
    alpha: 0.8,
    maxPeaks: 40,
    // a bass line lives in the low end; a lead line between the bass and the cymbals
    tiltLo: bass ? 35 : 150,
    tiltHi: bass ? 600 : 4000,
    salience: true,
  };
}

export interface FrameData {
  params: PitchParams;
  nFrames: number;
  K: number;
  frameTime: (i: number) => number;
  peakOff: Uint32Array;      // nFrames + 1
  peakF: Float32Array;       // Hz
  peakA: Float32Array;       // linear magnitude
  sal: Float32Array;         // nFrames * K
  salMax: Float32Array;      // per-frame max salience
  flux: Float32Array;        // SuperFlux onset strength (full band)
  fluxLow: Float32Array;     // low band (kick) flux, for downbeats
  fluxMid: Float32Array;     // 250 Hz..3 kHz flux: strummed chords, fewer kicks and cymbals
  rms: Float32Array;         // frame RMS (linear)
}

type Progress = (frac: number) => void;

export function analyseFrames(x: Float32Array, params: PitchParams, progress?: Progress): FrameData {
  const { sr, win, nfft, hop, midiLo, midiHi, binCents, harmonics, alpha, maxPeaks } = params;
  const nFrames = Math.max(1, Math.floor((x.length - win) / hop) + 1);
  const K = Math.round(((midiHi - midiLo) * 100) / binCents) + 1;
  const fmin = 440 * Math.pow(2, (midiLo - 69) / 12);
  const fft = new RealFFT(nfft);
  const w = hann(win);
  const frame = new Float64Array(nfft);
  const mag = new Float64Array(nfft / 2 + 1);
  const nb = nfft / 2 + 1;
  const binHz = sr / nfft;

  // SuperFlux on a compact log spectrum: average zero-padded bins into groups to save work
  const fluxLoBin = Math.floor(80 / binHz), fluxHiBin = Math.min(nb - 1, Math.floor(8000 / binHz));
  const lowHi = Math.floor(160 / binHz), lowLo = Math.floor(35 / binHz);
  const group = Math.max(1, Math.round(nfft / win)); // undo zero-padding redundancy
  const nG = Math.ceil((fluxHiBin - fluxLoBin) / group);
  const lag = 2;
  const hist: Float64Array[] = [];
  for (let i = 0; i <= lag; i++) hist.push(new Float64Array(nG));

  const peakOffArr: number[] = [0];
  const peakFArr: number[] = [];
  const peakAArr: number[] = [];
  const sal = new Float32Array(params.salience ? nFrames * K : K);
  const salMax = new Float32Array(nFrames);
  const flux = new Float32Array(nFrames);
  const fluxLow = new Float32Array(nFrames);
  const fluxMid = new Float32Array(nFrames);
  const midG0 = Math.max(0, Math.floor((250 / binHz - fluxLoBin) / group)), midG1 = Math.floor((3000 / binHz - fluxLoBin) / group);
  const rms = new Float32Array(nFrames);
  const binsPerSemi = 100 / binCents;
  const spread = binsPerSemi; // +-1 semitone
  const fhiCand = 440 * Math.pow(2, (midiHi + 1 - 69) / 12);
  const floCand = fmin * Math.pow(2, -1 / 12);
  const lowLogMag = new Float64Array(lowHi + 1);
  let prevLow: Float64Array | null = null;

  const pf: number[] = [], pa: number[] = [];
  const order: number[] = [];

  for (let i = 0; i < nFrames; i++) {
    const off = i * hop;
    let e = 0;
    for (let k = 0; k < win; k++) {
      const v = x[off + k] * w[k];
      frame[k] = v;
      e += x[off + k] * x[off + k];
    }
    for (let k = win; k < nfft; k++) frame[k] = 0;
    rms[i] = Math.sqrt(e / win);
    fft.magnitude(frame, mag);

    // ---- SuperFlux (log magnitude, max-filtered reference `lag` frames back)
    const cur = hist[i % (lag + 1)];
    for (let g = 0; g < nG; g++) {
      let s = 0;
      const k0 = fluxLoBin + g * group;
      for (let k = k0; k < k0 + group && k < fluxHiBin; k++) s += mag[k];
      cur[g] = Math.log1p(100 * s / group);
    }
    if (i >= lag) {
      const ref = hist[(i - lag) % (lag + 1)];
      let f = 0, fm = 0;
      for (let g = 0; g < nG; g++) {
        const r = Math.max(ref[g], g > 0 ? ref[g - 1] : 0, g < nG - 1 ? ref[g + 1] : 0);
        const d = cur[g] - r;
        if (d > 0) { f += d; if (g >= midG0 && g <= midG1) fm += d; }
      }
      flux[i] = f;
      fluxMid[i] = fm;
    }
    for (let k = lowLo; k <= lowHi; k++) lowLogMag[k] = Math.log1p(100 * mag[k]);
    if (prevLow) {
      let f = 0;
      for (let k = lowLo; k <= lowHi; k++) { const d = lowLogMag[k] - prevLow[k]; if (d > 0) f += d; }
      fluxLow[i] = f;
    } else prevLow = new Float64Array(lowHi + 1);
    prevLow.set(lowLogMag);

    // ---- spectral peaks
    pf.length = 0; pa.length = 0;
    let maxA = 0;
    const kLo = Math.max(2, Math.floor(Math.min(60, fmin * 0.94) / binHz)), kHi = Math.min(nb - 2, Math.floor(5000 / binHz));
    for (let k = kLo; k <= kHi; k++) if (mag[k] > maxA) maxA = mag[k];
    const thr = maxA * 0.0032; // -50 dB
    if (maxA > 1e-7) {
      for (let k = kLo; k <= kHi; k++) {
        const m = mag[k];
        if (m <= thr || m <= mag[k - 1] || m < mag[k + 1]) continue;
        const a = 20 * Math.log10(mag[k - 1] + 1e-12), b = 20 * Math.log10(m + 1e-12), c = 20 * Math.log10(mag[k + 1] + 1e-12);
        const den = a - 2 * b + c;
        const p = den !== 0 ? (0.5 * (a - c)) / den : 0;
        const freq = (k + p) * binHz;
        const amp = Math.pow(10, (b - 0.25 * (a - c) * p) / 20);
        pf.push(freq); pa.push(amp);
      }
    }
    // keep strongest peaks
    let keepF = pf, keepA = pa;
    if (pf.length > maxPeaks) {
      order.length = 0;
      for (let j = 0; j < pf.length; j++) order.push(j);
      order.sort((u, v) => pa[v] - pa[u]);
      keepF = []; keepA = [];
      for (let j = 0; j < maxPeaks; j++) { keepF.push(pf[order[j]]); keepA.push(pa[order[j]]); }
    }
    for (let j = 0; j < keepF.length; j++) { peakFArr.push(keepF[j]); peakAArr.push(keepA[j]); }
    peakOffArr.push(peakFArr.length);

    // ---- harmonic summation salience
    const base = i * K;
    for (let j = 0; j < (params.salience ? keepF.length : 0); j++) {
      const f = keepF[j];
      // gentle spectral tilt toward the part's register (150 Hz .. 4 kHz for a lead line)
      const tilt = f < params.tiltLo ? f / params.tiltLo : f > params.tiltHi ? params.tiltHi / f : 1;
      const a = keepA[j] * tilt;
      let hw = 1;
      for (let h = 1; h <= harmonics; h++, hw *= alpha) {
        const f0 = f / h;
        if (f0 < floCand) break;
        if (f0 > fhiCand) continue;
        const c = (1200 * Math.log2(f0 / fmin)) / binCents;
        const b0 = Math.max(0, Math.ceil(c - spread)), b1 = Math.min(K - 1, Math.floor(c + spread));
        for (let b = b0; b <= b1; b++) {
          const d = Math.abs(b - c) / spread;
          const cw = Math.cos(d * Math.PI * 0.5);
          sal[base + b] += a * hw * cw * cw;
        }
      }
    }
    let sm = 0;
    if (params.salience) for (let b = 0; b < K; b++) if (sal[base + b] > sm) sm = sal[base + b];
    salMax[i] = sm;
    if (progress && (i & 511) === 0) progress(i / nFrames);
  }

  return {
    params, nFrames, K,
    frameTime: (i: number) => (i * hop + win / 2) / sr,
    peakOff: Uint32Array.from(peakOffArr),
    peakF: Float32Array.from(peakFArr),
    peakA: Float32Array.from(peakAArr),
    sal, salMax, flux, fluxLow, fluxMid, rms,
  };
}

export interface Track {
  bin: Int16Array;        // Viterbi bin per frame, -1 = unvoiced
  midi: Float64Array;     // refined pitch (MIDI float), NaN = unvoiced
  strength: Float32Array; // salience on path / global reference (0..~2)
  voicing: Float32Array;  // voicing probability used
  energy: Float32Array;   // lead harmonic energy (dB)
  bright: Float32Array;   // energy of harmonics 3..8 (dB): jumps when the string is picked
  ref: number;            // global salience reference (strength = salience / ref)
}

export interface TrackOptions {
  jumpPerSemitone: number; // cost per semitone of pitch movement between frames
  jumpCap: number;         // max cost of any jump (lets melodies leap)
  voicingSwitch: number;   // cost of switching voiced/unvoiced
  sharpen: number;         // exponent applied to normalised salience
  vLo: number;             // voicing ramp (fraction of reference salience)
  vHi: number;
}

export const defaultTrackOptions: TrackOptions = {
  jumpPerSemitone: 1.2,
  jumpCap: 3.2,
  voicingSwitch: 3.0,
  sharpen: 3,
  vLo: 0.08,
  vHi: 0.3,
};

function quantile(arr: Float32Array, q: number): number {
  const s = Float32Array.from(arr).sort();
  return s[Math.min(s.length - 1, Math.max(0, Math.floor(q * (s.length - 1))))];
}

export function trackLead(fd: FrameData, opt: TrackOptions = defaultTrackOptions): Track {
  const { nFrames: T, K, sal, salMax } = fd;
  const p = fd.params;
  const ref = Math.max(1e-9, quantile(salMax, 0.9));
  const lam = opt.jumpPerSemitone / (100 / p.binCents); // per bin
  const eps = 1e-4;

  const voicing = new Float32Array(T);
  for (let t = 0; t < T; t++) {
    const r = salMax[t] / ref;
    voicing[t] = Math.min(0.98, Math.max(0.02, (r - opt.vLo) / (opt.vHi - opt.vLo)));
  }

  // Viterbi. State K = unvoiced.
  const back = new Int16Array(T * (K + 1));
  let D = new Float64Array(K + 1);
  let N = new Float64Array(K + 1);
  const fw = new Float64Array(K), fwArg = new Int32Array(K);
  const obs = new Float64Array(K);

  const fillObs = (t: number) => {
    const base = t * K, m = Math.max(1e-12, salMax[t]);
    const lv = -Math.log(voicing[t]);
    for (let b = 0; b < K; b++) obs[b] = lv - opt.sharpen * Math.log(sal[base + b] / m + 0.01);
    return -Math.log(1 - voicing[t]);
  };

  {
    const ou = fillObs(0);
    for (let b = 0; b < K; b++) D[b] = obs[b] + opt.voicingSwitch * 0.5;
    D[K] = ou;
  }
  for (let t = 1; t < T; t++) {
    const ou = fillObs(t);
    // distance transform (L1) over voiced states
    fw[0] = D[0]; fwArg[0] = 0;
    for (let b = 1; b < K; b++) {
      const c = fw[b - 1] + lam;
      if (c < D[b]) { fw[b] = c; fwArg[b] = fwArg[b - 1]; } else { fw[b] = D[b]; fwArg[b] = b; }
    }
    for (let b = K - 2; b >= 0; b--) {
      const c = fw[b + 1] + lam;
      if (c < fw[b]) { fw[b] = c; fwArg[b] = fwArg[b + 1]; }
    }
    let minV = Infinity, minArg = 0;
    for (let b = 0; b < K; b++) if (D[b] < minV) { minV = D[b]; minArg = b; }
    const capCost = minV + opt.jumpCap;
    const fromU = D[K] + opt.voicingSwitch;
    const base = t * (K + 1);
    for (let b = 0; b < K; b++) {
      let best = fw[b], arg = fwArg[b];
      if (capCost < best) { best = capCost; arg = minArg; }
      if (fromU < best) { best = fromU; arg = K; }
      N[b] = best + obs[b];
      back[base + b] = arg;
    }
    // unvoiced
    const toU = minV + opt.voicingSwitch;
    if (toU < D[K]) { N[K] = toU + ou; back[base + K] = minArg; }
    else { N[K] = D[K] + ou; back[base + K] = K; }
    const tmp = D; D = N; N = tmp;
    // renormalise to avoid drift
    let mn = Infinity;
    for (let b = 0; b <= K; b++) if (D[b] < mn) mn = D[b];
    for (let b = 0; b <= K; b++) D[b] -= mn;
  }
  let s = 0, bestEnd = Infinity;
  for (let b = 0; b <= K; b++) if (D[b] < bestEnd) { bestEnd = D[b]; s = b; }
  const bin = new Int16Array(T);
  for (let t = T - 1; t >= 0; t--) {
    bin[t] = s === K ? -1 : s;
    if (t > 0) s = back[t * (K + 1) + s];
  }

  // refine + strength + lead energy
  const midi = new Float64Array(T).fill(NaN);
  const strength = new Float32Array(T);
  const energy = new Float32Array(T).fill(-120);
  const tr: Track = { bin, midi, strength, voicing, energy, bright: new Float32Array(T).fill(-120), ref };
  for (let t = 0; t < T; t++) if (bin[t] >= 0) refineFrame(fd, tr, t, bin[t]);
  return tr;
}

/** Exact f0 from the harmonic peaks near bin `b`, plus the lead's harmonic energy. */
function refineFrame(fd: FrameData, tr: Track, t: number, b: number): void {
  const p = fd.params, K = fd.K;
  const fmin = 440 * Math.pow(2, (p.midiLo - 69) / 12);
  tr.bin[t] = b;
  tr.strength[t] = fd.sal[t * K + b] / tr.ref;
  const f0 = fmin * Math.pow(2, (b * p.binCents) / 1200);
  const o0 = fd.peakOff[t], o1 = fd.peakOff[t + 1];
  let num = 0, den = 0, e = 0, eh = 0;
  for (let h = 1; h <= 8; h++) {
    const target = f0 * h;
    let bestA = 0, bestF = 0;
    for (let j = o0; j < o1; j++) {
      const f = fd.peakF[j];
      const c = Math.abs(1200 * Math.log2(f / target));
      if (c < 45 && fd.peakA[j] > bestA) { bestA = fd.peakA[j]; bestF = f; }
    }
    if (bestA > 0) {
      const wgt = bestA / Math.sqrt(h);
      num += wgt * (bestF / h); den += wgt;
      e += bestA * bestA;
      if (h >= 3) eh += bestA * bestA;
    }
  }
  tr.midi[t] = hzToMidi(den > 0 ? num / den : f0);
  tr.energy[t] = 10 * Math.log10(e + 1e-12);
  tr.bright[t] = 10 * Math.log10(eh + 1e-12);
}

/**
 * Bass lines: the tracker can lock onto the octave above the played note, because a guitar
 * doubles the root there and the even harmonics of a low note line up with that octave. Where
 * the sub-octave fundamental is clearly present through most of a note (guitars cannot play
 * that low), the note moves down. Works per run of steady frames, so a kick drum's brief thump
 * does not flip anything. Returns the number of runs moved.
 */
export function preferSubOctave(fd: FrameData, tr: Track): number {
  const p = fd.params;
  const fmin = 440 * Math.pow(2, (p.midiLo - 69) / 12);
  const shift = Math.round(1200 / p.binCents);
  const T = tr.bin.length;
  const peakNear = (t: number, f: number) => {
    let a = 0;
    for (let j = fd.peakOff[t]; j < fd.peakOff[t + 1]; j++) if (Math.abs(1200 * Math.log2(fd.peakF[j] / f)) < 45) a = Math.max(a, fd.peakA[j]);
    return a;
  };
  let moved = 0;
  for (let t = 0; t < T;) {
    if (tr.bin[t] < 0) { t++; continue; }
    let e = t + 1;
    while (e < T && tr.bin[e] >= 0 && Math.abs(tr.midi[e] - tr.midi[t]) < 1) e++;
    if (e - t >= 3 && tr.bin[t] - shift >= 0) {
      let yes = 0;
      for (let u = t; u < e; u++) {
        const f0 = fmin * Math.pow(2, (tr.bin[u] * p.binCents) / 1200);
        if (peakNear(u, f0 / 2) > 0.3 * peakNear(u, f0)) yes++;
      }
      if (yes >= 0.5 * (e - t)) {
        for (let u = t; u < e; u++) if (tr.bin[u] - shift >= 0) refineFrame(fd, tr, u, tr.bin[u] - shift);
        moved++;
      }
    }
    t = e;
  }
  return moved;
}

/**
 * Follow each surviving contour past the point where frame-level voicing gave up. A ringing,
 * slid or legato note fades below the global voicing threshold long before it stops sounding;
 * as long as it is still the strongest pitch in the frame and not far below its own attack,
 * it is the same note. Only extends existing notes, so it cannot invent new ones.
 */
export function extendTails(fd: FrameData, tr: Track, maxSec = 3): void {
  const { K, sal, salMax } = fd, T = tr.midi.length, p = fd.params;
  const maxFrames = Math.round((maxSec * p.sr) / p.hop);
  const reach = Math.round(150 / p.binCents); // follow glides up to 1.5 semitones per frame
  for (let t = 1; t < T; t++) {
    if (!Number.isNaN(tr.midi[t]) || Number.isNaN(tr.midi[t - 1]) || tr.bin[t - 1] < 0) continue;
    let pk = 0;
    for (let j = t - 1; j >= 0 && j > t - 1 - maxFrames && !Number.isNaN(tr.midi[j]); j--) pk = Math.max(pk, sal[j * K + tr.bin[j]]);
    let b = tr.bin[t - 1], u = t;
    while (u < T && Number.isNaN(tr.midi[u]) && u - t < maxFrames) {
      const base = u * K;
      let bb = -1, bv = 0;
      for (let k = Math.max(1, b - reach); k <= Math.min(K - 2, b + reach); k++) {
        const v = sal[base + k];
        if (v > bv && v >= sal[base + k - 1] && v >= sal[base + k + 1]) { bv = v; bb = k; }
      }
      if (bb < 0 || bv < 0.05 * pk || bv < 0.6 * salMax[u] || bv < 0.01 * tr.ref) break;
      refineFrame(fd, tr, u, bb);
      b = bb; u++;
    }
    t = u;
  }
}

/**
 * Accompaniment guard. In a full mix the tracker can fall onto the bass or a low rhythm part
 * when the lead pauses or fades. Those contours sit far below the surrounding lead line (more
 * than 16 semitones under its salience-weighted median within ±4 s) and are clearly weaker than
 * the lead's typical contour. Low notes the lead really plays are loud (picked) or joined to the
 * line by a glide (part of the same contour), so they survive. For a bass line the guard looks
 * the other way (`side = 'above'`): a guitar or voice poking through above the bass.
 */
export function dropAccompaniment(tr: Track, hopSec: number, side: 'below' | 'above' = 'below'): number {
  const T = tr.midi.length;
  interface C { a: number; b: number; pitch: number; str: number; }
  const cs: C[] = [];
  for (let t = 0; t < T;) {
    if (Number.isNaN(tr.midi[t])) { t++; continue; }
    let e = t;
    while (e + 1 < T && !Number.isNaN(tr.midi[e + 1]) && Math.abs(tr.midi[e + 1] - tr.midi[e]) < 1.5) e++;
    const ps: number[] = [];
    let ss = 0;
    for (let k = t; k <= e; k++) { ps.push(tr.midi[k]); ss += tr.strength[k]; }
    ps.sort((x, y) => x - y);
    cs.push({ a: t, b: e + 1, pitch: ps[ps.length >> 1], str: ss / (e - t + 1) });
    t = e + 1;
  }
  if (cs.length < 4) return 0;
  const strs = cs.map(c => c.str).sort((x, y) => x - y);
  const typical = strs[Math.floor(strs.length * 0.6)];
  const W = 4 / hopSec;
  let dropped = 0;
  for (const c of cs) {
    if (c.str >= 0.6 * typical) continue;
    const mid = (c.a + c.b) / 2;
    const near: [number, number][] = [];
    for (const d of cs) if (d !== c && d.str >= 1.5 * c.str && Math.abs((d.a + d.b) / 2 - mid) < W) near.push([d.pitch, (d.b - d.a) * d.str]);
    if (near.length < 3) continue;
    near.sort((x, y) => x[0] - y[0]);
    const tot = near.reduce((s, x) => s + x[1], 0);
    let acc = 0, med = near[near.length - 1][0];
    for (const [pp, w] of near) { acc += w; if (acc >= tot / 2) { med = pp; break; } }
    if (side === 'below' ? c.pitch > med - 16 : c.pitch < med + 16) continue;
    for (let k = c.a; k < c.b; k++) { tr.midi[k] = NaN; tr.bin[k] = -1; }
    dropped++;
  }
  return dropped;
}

/** Contour-level voicing: drop weak or tiny contours (accompaniment leaking into gaps). */
export function filterContours(tr: Track, minFrames: number, relThresh: number): void {
  const T = tr.midi.length;
  const voicedStr: number[] = [];
  for (let t = 0; t < T; t++) if (!Number.isNaN(tr.midi[t])) voicedStr.push(tr.strength[t]);
  if (!voicedStr.length) return;
  voicedStr.sort((a, b) => a - b);
  const ref = voicedStr[Math.floor(voicedStr.length * 0.75)];
  let t = 0;
  while (t < T) {
    if (Number.isNaN(tr.midi[t])) { t++; continue; }
    let e = t;
    // a contour ends at an unvoiced frame or a large jump
    while (e + 1 < T && !Number.isNaN(tr.midi[e + 1]) && Math.abs(tr.midi[e + 1] - tr.midi[e]) < 1.5) e++;
    let m = 0;
    for (let k = t; k <= e; k++) m += tr.strength[k];
    m /= e - t + 1;
    const len = e - t + 1;
    if (len < minFrames || m < relThresh * ref) {
      for (let k = t; k <= e; k++) { tr.midi[k] = NaN; tr.bin[k] = -1; }
    }
    t = e + 1;
  }
}

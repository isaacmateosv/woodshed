// Small, dependency-free DSP toolkit: radix-2 FFT, windows, biquad filters, resampling helpers.

export class FFT {
  readonly n: number;
  private rev: Uint32Array;
  private cos: Float64Array;
  private sin: Float64Array;

  constructor(n: number) {
    if (n & (n - 1)) throw new Error('FFT size must be a power of two');
    this.n = n;
    this.rev = new Uint32Array(n);
    const bits = Math.log2(n);
    for (let i = 0; i < n; i++) {
      let r = 0;
      for (let b = 0; b < bits; b++) r |= ((i >> b) & 1) << (bits - 1 - b);
      this.rev[i] = r;
    }
    this.cos = new Float64Array(n / 2);
    this.sin = new Float64Array(n / 2);
    for (let i = 0; i < n / 2; i++) {
      this.cos[i] = Math.cos((2 * Math.PI * i) / n);
      this.sin[i] = -Math.sin((2 * Math.PI * i) / n);
    }
  }

  /** In-place complex FFT. */
  transform(re: Float64Array, im: Float64Array): void {
    const n = this.n, rev = this.rev;
    for (let i = 0; i < n; i++) {
      const j = rev[i];
      if (j > i) {
        let t = re[i]; re[i] = re[j]; re[j] = t;
        t = im[i]; im[i] = im[j]; im[j] = t;
      }
    }
    for (let size = 2; size <= n; size <<= 1) {
      const half = size >> 1, step = n / size;
      for (let start = 0; start < n; start += size) {
        for (let k = 0, tw = 0; k < half; k++, tw += step) {
          const a = start + k, b = a + half;
          const wr = this.cos[tw], wi = this.sin[tw];
          const xr = re[b] * wr - im[b] * wi;
          const xi = re[b] * wi + im[b] * wr;
          re[b] = re[a] - xr; im[b] = im[a] - xi;
          re[a] += xr; im[a] += xi;
        }
      }
    }
  }
}

/**
 * Real-input FFT of size n using one complex FFT of size n/2.
 * Writes magnitudes for bins 0..n/2 into `mag`.
 */
export class RealFFT {
  readonly n: number;
  private half: FFT;
  private re: Float64Array;
  private im: Float64Array;
  private cs: Float64Array;
  private sn: Float64Array;

  constructor(n: number) {
    this.n = n;
    this.half = new FFT(n / 2);
    this.re = new Float64Array(n / 2);
    this.im = new Float64Array(n / 2);
    this.cs = new Float64Array(n / 2);
    this.sn = new Float64Array(n / 2);
    for (let k = 0; k < n / 2; k++) {
      this.cs[k] = Math.cos((2 * Math.PI * k) / n);
      this.sn[k] = Math.sin((2 * Math.PI * k) / n);
    }
  }

  magnitude(x: Float64Array, mag: Float64Array): void {
    const n = this.n, h = n / 2, re = this.re, im = this.im;
    for (let i = 0; i < h; i++) { re[i] = x[2 * i]; im[i] = x[2 * i + 1]; }
    this.half.transform(re, im);
    // unpack
    for (let k = 0; k <= h; k++) {
      const k1 = k % h, k2 = (h - k) % h;
      const ar = re[k1], ai = im[k1], br = re[k2], bi = -im[k2];
      const er = 0.5 * (ar + br), ei = 0.5 * (ai + bi);
      const or = 0.5 * (ai - bi), oi = -0.5 * (ar - br);
      // X[k] = E[k] + W^k O[k], W = exp(-2πik/n)
      const c = k === h ? -1 : this.cs[k], s = k === h ? 0 : this.sn[k];
      const wr = c, wi = -s;
      const xr = er + (or * wr - oi * wi);
      const xi = ei + (or * wi + oi * wr);
      mag[k] = Math.sqrt(xr * xr + xi * xi);
    }
  }
}

export function hann(n: number): Float64Array {
  const w = new Float64Array(n);
  for (let i = 0; i < n; i++) w[i] = 0.5 - 0.5 * Math.cos((2 * Math.PI * i) / n);
  return w;
}

/** RBJ biquad, applied in place (direct form I). */
export function biquad(x: Float32Array, type: 'highpass' | 'lowpass', f0: number, sr: number, q = Math.SQRT1_2): void {
  const w0 = (2 * Math.PI * f0) / sr, c = Math.cos(w0), s = Math.sin(w0), alpha = s / (2 * q);
  let b0: number, b1: number, b2: number;
  if (type === 'highpass') { b0 = (1 + c) / 2; b1 = -(1 + c); b2 = (1 + c) / 2; }
  else { b0 = (1 - c) / 2; b1 = 1 - c; b2 = (1 - c) / 2; }
  const a0 = 1 + alpha, a1 = -2 * c, a2 = 1 - alpha;
  const B0 = b0 / a0, B1 = b1 / a0, B2 = b2 / a0, A1 = a1 / a0, A2 = a2 / a0;
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  for (let i = 0; i < x.length; i++) {
    const x0 = x[i];
    const y0 = B0 * x0 + B1 * x1 + B2 * x2 - A1 * y1 - A2 * y2;
    x2 = x1; x1 = x0; y2 = y1; y1 = y0;
    x[i] = y0;
  }
}

/** Windowed-sinc resampler (good enough for analysis; browsers use OfflineAudioContext instead). */
export function resample(x: Float32Array, from: number, to: number): Float32Array {
  if (from === to) return x;
  const ratio = to / from, n = Math.floor(x.length * ratio), y = new Float32Array(n);
  const cutoff = Math.min(1, ratio) * 0.95, half = 16;
  for (let i = 0; i < n; i++) {
    const center = i / ratio, c0 = Math.floor(center);
    let acc = 0, wsum = 0;
    for (let k = c0 - half + 1; k <= c0 + half; k++) {
      if (k < 0 || k >= x.length) continue;
      const t = center - k;
      const sinc = t === 0 ? 1 : Math.sin(Math.PI * t * cutoff) / (Math.PI * t * cutoff);
      const win = 0.5 + 0.5 * Math.cos((Math.PI * t) / half);
      const w = sinc * win;
      acc += x[k] * w; wsum += w;
    }
    y[i] = wsum ? acc / wsum : 0;
  }
  return y;
}

export const hzToMidi = (f: number) => 69 + 12 * Math.log2(f / 440);
export const midiToHz = (m: number) => 440 * Math.pow(2, (m - 69) / 12);

export function median(a: ArrayLike<number>): number {
  const s = Array.from(a).filter(Number.isFinite).sort((x, y) => x - y);
  if (!s.length) return NaN;
  const m = s.length >> 1;
  return s.length & 1 ? s[m] : 0.5 * (s[m - 1] + s[m]);
}

export function percentile(a: ArrayLike<number>, q: number): number {
  const s = Array.from(a).filter(Number.isFinite).sort((x, y) => x - y);
  if (!s.length) return NaN;
  const pos = (s.length - 1) * q, lo = Math.floor(pos), hi = Math.ceil(pos);
  return s[lo] + (s[hi] - s[lo]) * (pos - lo);
}

/** Running median filter of odd width, NaN-aware. */
export function medfilt(a: Float64Array, width: number): Float64Array {
  const out = new Float64Array(a.length), h = width >> 1, buf: number[] = [];
  for (let i = 0; i < a.length; i++) {
    buf.length = 0;
    for (let k = i - h; k <= i + h; k++) if (k >= 0 && k < a.length && Number.isFinite(a[k])) buf.push(a[k]);
    if (!buf.length || !Number.isFinite(a[i])) { out[i] = a[i]; continue; }
    buf.sort((x, y) => x - y);
    out[i] = buf[buf.length >> 1];
  }
  return out;
}

/** RBJ cookbook peaking and shelving filters, in place (used by the playback voices). */
export function biquadEq(x: Float32Array, type: 'peak' | 'lowshelf' | 'highshelf', f0: number, sr: number, dB: number, q = Math.SQRT1_2): void {
  const A = Math.pow(10, dB / 40), w0 = (2 * Math.PI * Math.min(f0, sr * 0.45)) / sr, c = Math.cos(w0), s = Math.sin(w0), alpha = s / (2 * q);
  let b0: number, b1: number, b2: number, a0: number, a1: number, a2: number;
  if (type === 'peak') {
    b0 = 1 + alpha * A; b1 = -2 * c; b2 = 1 - alpha * A; a0 = 1 + alpha / A; a1 = -2 * c; a2 = 1 - alpha / A;
  } else {
    const sq = 2 * Math.sqrt(A) * alpha, sign = type === 'lowshelf' ? -1 : 1;
    b0 = A * ((A + 1) + sign * (A - 1) * c + sq);
    b1 = -2 * sign * A * ((A - 1) + sign * (A + 1) * c);
    b2 = A * ((A + 1) + sign * (A - 1) * c - sq);
    a0 = (A + 1) - sign * (A - 1) * c + sq;
    a1 = 2 * sign * ((A - 1) - sign * (A + 1) * c);
    a2 = (A + 1) - sign * (A - 1) * c - sq;
  }
  const B0 = b0 / a0, B1 = b1 / a0, B2 = b2 / a0, A1 = a1 / a0, A2 = a2 / a0;
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  for (let i = 0; i < x.length; i++) {
    const x0 = x[i];
    const y0 = B0 * x0 + B1 * x1 + B2 * x2 - A1 * y1 - A2 * y2;
    x2 = x1; x1 = x0; y2 = y1; y1 = y0;
    x[i] = y0;
  }
}

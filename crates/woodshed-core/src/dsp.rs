//! Small DSP toolkit: real FFT magnitudes, windows, biquad filters, resampling, statistics.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::js::{cmp_f64, jround};

/// Magnitude spectrum of real frames of a fixed power-of-two size.
pub struct RealFft {
    n: usize,
    plan: Arc<dyn RealToComplex<f64>>,
    input: Vec<f64>,
    output: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
}

impl RealFft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two(), "FFT size must be a power of two");
        let plan = RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let input = plan.make_input_vec();
        let output = plan.make_output_vec();
        let scratch = plan.make_scratch_vec();
        RealFft { n, plan, input, output, scratch }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    /// Writes |X[k]| for k in 0..=n/2 into `mag`; `x` must hold n samples.
    pub fn magnitude(&mut self, x: &[f64], mag: &mut [f64]) {
        self.input.copy_from_slice(&x[..self.n]);
        self.plan
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("fft sizes match");
        for (m, c) in mag.iter_mut().zip(self.output.iter()) {
            *m = (c.re * c.re + c.im * c.im).sqrt();
        }
    }
}

/// Periodic Hann window.
pub fn hann(n: usize) -> Vec<f64> {
    (0..n).map(|i| 0.5 - 0.5 * ((2.0 * std::f64::consts::PI * i as f64) / n as f64).cos()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Highpass,
    Lowpass,
}

/// RBJ biquad, applied in place (direct form I), computed in f64 and stored in f32.
pub fn biquad(x: &mut [f32], kind: FilterKind, f0: f64, sr: f64, q: f64) {
    let w0 = (2.0 * std::f64::consts::PI * f0) / sr;
    let (c, s) = (w0.cos(), w0.sin());
    let alpha = s / (2.0 * q);
    let (b0, b1, b2) = match kind {
        FilterKind::Highpass => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0),
        FilterKind::Lowpass => ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0),
    };
    let (a0, a1, a2) = (1.0 + alpha, -2.0 * c, 1.0 - alpha);
    let (bb0, bb1, bb2, aa1, aa2) = (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for v in x.iter_mut() {
        let x0 = *v as f64;
        let y0 = bb0 * x0 + bb1 * x1 + bb2 * x2 - aa1 * y1 - aa2 * y2;
        x2 = x1;
        x1 = x0;
        y2 = y1;
        y1 = y0;
        *v = y0 as f32;
    }
}

/// Windowed-sinc resampler (adequate for analysis; the audio crate uses a polyphase one).
pub fn resample(x: &[f32], from: f64, to: f64) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let ratio = to / from;
    let n = (x.len() as f64 * ratio).floor() as usize;
    let cutoff = ratio.min(1.0) * 0.95;
    let half = 16i64;
    let mut y = vec![0f32; n];
    for (i, out) in y.iter_mut().enumerate() {
        let center = i as f64 / ratio;
        let c0 = center.floor() as i64;
        let (mut acc, mut wsum) = (0.0f64, 0.0f64);
        for k in (c0 - half + 1)..=(c0 + half) {
            if k < 0 || k >= x.len() as i64 {
                continue;
            }
            let t = center - k as f64;
            let sinc = if t == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * t * cutoff).sin() / (std::f64::consts::PI * t * cutoff)
            };
            let win = 0.5 + 0.5 * ((std::f64::consts::PI * t) / half as f64).cos();
            let w = sinc * win;
            acc += x[k as usize] as f64 * w;
            wsum += w;
        }
        *out = if wsum != 0.0 { (acc / wsum) as f32 } else { 0.0 };
    }
    y
}

#[inline]
pub fn hz_to_midi(f: f64) -> f64 {
    69.0 + 12.0 * (f / 440.0).log2()
}

#[inline]
pub fn midi_to_hz(m: f64) -> f64 {
    440.0 * 2f64.powf((m - 69.0) / 12.0)
}

/// Median of the finite values (NaN when there are none).
pub fn median(a: &[f64]) -> f64 {
    let mut s: Vec<f64> = a.iter().copied().filter(|v| v.is_finite()).collect();
    if s.is_empty() {
        return f64::NAN;
    }
    s.sort_by(cmp_f64);
    let m = s.len() >> 1;
    if s.len() & 1 == 1 { s[m] } else { 0.5 * (s[m - 1] + s[m]) }
}

/// Linear-interpolated quantile of the finite values (NaN when there are none).
pub fn percentile(a: &[f64], q: f64) -> f64 {
    let mut s: Vec<f64> = a.iter().copied().filter(|v| v.is_finite()).collect();
    if s.is_empty() {
        return f64::NAN;
    }
    s.sort_by(cmp_f64);
    let pos = (s.len() - 1) as f64 * q;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (pos - lo as f64)
}

/// Running median filter of odd width, NaN-aware.
pub fn medfilt(a: &[f64], width: usize) -> Vec<f64> {
    let h = (width >> 1) as i64;
    let n = a.len() as i64;
    let mut out = vec![0.0; a.len()];
    let mut buf = Vec::with_capacity(width);
    for i in 0..n {
        buf.clear();
        for k in (i - h)..=(i + h) {
            if k >= 0 && k < n && a[k as usize].is_finite() {
                buf.push(a[k as usize]);
            }
        }
        if buf.is_empty() || !a[i as usize].is_finite() {
            out[i as usize] = a[i as usize];
            continue;
        }
        buf.sort_by(cmp_f64);
        out[i as usize] = buf[buf.len() >> 1];
    }
    out
}

/// Peak absolute value.
pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

/// Round-trip helper used by tests and tools: `Math.round` on a slice index computation.
#[inline]
pub fn ridx(x: f64) -> i64 {
    jround(x) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_sine() {
        let n = 1024;
        let x: Vec<f64> = (0..n).map(|i| (2.0 * std::f64::consts::PI * 64.0 * i as f64 / n as f64).sin()).collect();
        let mut fft = RealFft::new(n);
        let mut mag = vec![0.0; n / 2 + 1];
        fft.magnitude(&x, &mut mag);
        let k = (0..mag.len()).max_by(|a, b| mag[*a].partial_cmp(&mag[*b]).unwrap()).unwrap();
        assert_eq!(k, 64);
        assert!((mag[64] - n as f64 / 2.0).abs() < 1e-6);
    }

    #[test]
    fn js_rounding() {
        assert_eq!(jround(2.5), 3.0);
        assert_eq!(jround(-2.5), -2.0);
        assert_eq!(jround(-2.6), -3.0);
        assert_eq!(crate::js::fixed(0.125, 2), 0.13);
        assert_eq!(crate::js::fixed(-0.125, 2), -0.13);
    }
}

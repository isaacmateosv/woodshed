//! MDX-Net inference: the KUIELab models predict a stem's complex spectrogram from the mix's.
//!
//! Signal path (matches the reference implementation, which uses torch's STFT conventions):
//! 44.1 kHz stereo -> chunks of 523,264 samples overlapping by n_fft/2 at each end -> STFT
//! (periodic Hann, hop 1024, centre/reflect padding) -> first 2048 bins as [L re, L im, R re,
//! R im] x 2048 x 512 -> model -> zero-padded back to n_fft/2+1 bins -> inverse STFT -> the
//! overlap trimmed off each chunk -> stitched -> x compensate.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use tract_onnx::prelude::*;

use crate::StemError;
use crate::registry::ModelSpec;

pub const MODEL_SR: u32 = 44100;
const HOP: usize = 1024;
const DIM_F: usize = 2048;
const DIM_T: usize = 512;
pub const CHUNK: usize = HOP * (DIM_T - 1);

/// The STFT pair the models were trained with, for one n_fft.
pub struct Stft {
    n_fft: usize,
    window: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
}

pub struct Separator {
    spec: ModelSpec,
    plan: TypedRunnableModel<TypedModel>,
    stft: Stft,
}

fn tract_err(e: impl std::fmt::Display) -> StemError {
    StemError::Model(e.to_string())
}

impl Stft {
    pub fn new(n: usize) -> Self {
        // periodic Hann, like torch.hann_window(n)
        let window = (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()) as f32).collect();
        let mut planner = RealFftPlanner::<f32>::new();
        Stft { n_fft: n, window, fwd: planner.plan_fft_forward(n), inv: planner.plan_fft_inverse(n) }
    }

    /// Spectrogram of one stereo chunk, laid out as the model's input.
    pub fn stft(&self, ch: [&[f32]; 2]) -> Vec<f32> {
        let n = self.n_fft;
        let p = n / 2;
        let mut out = vec![0f32; 4 * DIM_F * DIM_T];
        let mut frame = self.fwd.make_input_vec();
        let mut spec = self.fwd.make_output_vec();
        for (c, x) in ch.iter().enumerate() {
            let len = x.len() as isize;
            let at = |i: isize| -> f32 {
                // reflect padding without repeating the edge sample
                let mut j = i - p as isize;
                if j < 0 {
                    j = -j;
                }
                if j >= len {
                    j = 2 * (len - 1) - j;
                }
                x[j.clamp(0, len - 1) as usize]
            };
            for t in 0..DIM_T {
                let s0 = (t * HOP) as isize;
                for (k, v) in frame.iter_mut().enumerate() {
                    *v = at(s0 + k as isize) * self.window[k];
                }
                self.fwd.process(&mut frame, &mut spec).expect("FFT sizes match");
                for f in 0..DIM_F {
                    out[((2 * c) * DIM_F + f) * DIM_T + t] = spec[f].re;
                    out[((2 * c + 1) * DIM_F + f) * DIM_T + t] = spec[f].im;
                }
            }
        }
        out
    }

    /// Inverse of [`Self::stft`] for one model output; returns two channels of CHUNK samples.
    pub fn istft(&self, y: &[f32]) -> [Vec<f32>; 2] {
        let n = self.n_fft;
        let p = n / 2;
        let total = CHUNK + n;
        let mut wsum = vec![0f32; total];
        for t in 0..DIM_T {
            for k in 0..n {
                wsum[t * HOP + k] += self.window[k] * self.window[k];
            }
        }
        let mut spec = self.inv.make_input_vec();
        let mut frame = self.inv.make_output_vec();
        let scale = 1.0 / n as f32;
        let mut res = [vec![0f32; CHUNK], vec![0f32; CHUNK]];
        for (c, outc) in res.iter_mut().enumerate() {
            let mut ola = vec![0f32; total];
            for t in 0..DIM_T {
                spec.iter_mut().for_each(|v| *v = Complex32::new(0.0, 0.0));
                for f in 0..DIM_F {
                    spec[f] = Complex32::new(y[((2 * c) * DIM_F + f) * DIM_T + t], y[((2 * c + 1) * DIM_F + f) * DIM_T + t]);
                }
                // DC (and Nyquist, absent here) must be real for a real inverse
                spec[0].im = 0.0;
                self.inv.process(&mut spec, &mut frame).expect("FFT sizes match");
                for k in 0..n {
                    ola[t * HOP + k] += frame[k] * scale * self.window[k];
                }
            }
            for (i, o) in outc.iter_mut().enumerate() {
                let w = wsum[p + i];
                *o = if w > 1e-11 { ola[p + i] / w } else { 0.0 };
            }
        }
        res
    }
}

impl Separator {
    /// Builds a separator from verified model bytes (see [`crate::store::ModelStore::load`]).
    pub fn new(spec: &ModelSpec, model_bytes: &[u8]) -> Result<Self, StemError> {
        let plan = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(model_bytes))
            .map_err(tract_err)?
            .with_input_fact(0, f32::fact([1, 4, DIM_F, DIM_T]).into())
            .map_err(tract_err)?
            .into_optimized()
            .map_err(tract_err)?
            .into_runnable()
            .map_err(tract_err)?;
        Ok(Separator { spec: *spec, plan, stft: Stft::new(spec.n_fft) })
    }

    pub fn spec(&self) -> &ModelSpec {
        &self.spec
    }

    /// The model's input for one stereo chunk of CHUNK samples (for parity tests).
    pub fn spectrogram(&self, l: &[f32], r: &[f32]) -> Vec<f32> {
        self.stft.stft([l, r])
    }

    fn run(&self, spec: Vec<f32>) -> Result<Vec<f32>, StemError> {
        let input: Tensor = tract_ndarray::Array4::from_shape_vec((1, 4, DIM_F, DIM_T), spec).map_err(tract_err)?.into();
        let out = self.plan.run(tvec!(input.into())).map_err(tract_err)?;
        let view = out[0].to_array_view::<f32>().map_err(tract_err)?;
        Ok(view.iter().copied().collect())
    }

    /// Raw model call on a prepared spectrogram (for parity tests).
    pub fn infer(&self, spec: Vec<f32>) -> Result<Vec<f32>, StemError> {
        self.run(spec)
    }

    /// Separates this model's stem from a 44.1 kHz stereo mix. `progress` gets (done, total).
    /// `denoise` runs each chunk twice (x and -x) and averages: cleaner, twice as slow.
    pub fn separate(
        &self,
        left: &[f32],
        right: &[f32],
        denoise: bool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<[Vec<f32>; 2], StemError> {
        let n = left.len().min(right.len());
        let trim = self.spec.n_fft / 2;
        let gen_size = CHUNK - 2 * trim;
        let pad = gen_size - n % gen_size;
        let padded = |x: &[f32]| {
            let mut v = vec![0f32; trim];
            v.extend_from_slice(&x[..n]);
            v.resize(trim + n + pad + trim, 0.0);
            v
        };
        let (lp, rp) = (padded(left), padded(right));
        let chunks = (n + pad) / gen_size;
        // chunks are independent: run them on worker threads, results kept in order
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4).min(chunks);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::Mutex::new((0usize, vec![None::<[Vec<f32>; 2]>; chunks]));
        let failed = std::sync::Mutex::new(None::<StemError>);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if k >= chunks || failed.lock().map_or(true, |f| f.is_some()) {
                            break;
                        }
                        let i = k * gen_size;
                        let spec = self.stft.stft([&lp[i..i + CHUNK], &rp[i..i + CHUNK]]);
                        let y = if denoise {
                            let neg: Vec<f32> = spec.iter().map(|v| -v).collect();
                            self.run(spec).and_then(|a| self.run(neg).map(|b| a.iter().zip(&b).map(|(p, q)| 0.5 * (p - q)).collect()))
                        } else {
                            self.run(spec)
                        };
                        match y {
                            Ok(y) => {
                                let w = self.stft.istft(&y);
                                let mut d = done.lock().expect("no worker panics while holding the lock");
                                d.1[k] = Some([w[0][trim..CHUNK - trim].to_vec(), w[1][trim..CHUNK - trim].to_vec()]);
                                d.0 += 1;
                            }
                            Err(e) => {
                                *failed.lock().expect("lock") = Some(e);
                                break;
                            }
                        }
                    }
                });
            }
            // report progress from the calling thread
            loop {
                let (count, stop) = (done.lock().expect("lock").0, failed.lock().expect("lock").is_some());
                progress(count, chunks);
                if count == chunks || stop {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        if let Some(e) = failed.into_inner().expect("lock") {
            return Err(e);
        }
        let mut out = [Vec::with_capacity(n + pad), Vec::with_capacity(n + pad)];
        for part in done.into_inner().expect("lock").1.into_iter().flatten() {
            for c in 0..2 {
                out[c].extend_from_slice(&part[c]);
            }
        }
        let g = self.spec.compensate;
        for c in out.iter_mut() {
            c.truncate(n);
            c.iter_mut().for_each(|v| *v *= g);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stft_round_trip_keeps_the_low_band() {
        // a band-limited chunk survives the 2048-bin truncation (8192-point FFT: bins up to 11 kHz)
        let st = Stft::new(8192);
        let sr = MODEL_SR as f32;
        let l: Vec<f32> = (0..CHUNK).map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / sr).sin() * 0.5).collect();
        let r: Vec<f32> = (0..CHUNK).map(|i| (2.0 * std::f32::consts::PI * 1234.5 * i as f32 / sr).cos() * 0.25).collect();
        let [l2, r2] = st.istft(&st.stft([&l, &r]));
        // the chunk edges are trimmed off in separation, so judge the interior; -40 dB is far
        // below what the model itself gets wrong
        let err = |a: &[f32], b: &[f32]| a[8192..CHUNK - 8192].iter().zip(&b[8192..]).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
        assert!(err(&l, &l2) < 3e-3, "left error {}", err(&l, &l2));
        assert!(err(&r, &r2) < 3e-3, "right error {}", err(&r, &r2));
    }
}

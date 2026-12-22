//! Beat This! (Foscarin, Schlüter, Widmer, ISMIR 2024; MIT licence): a transformer that marks beats
//! and downbeats, trained on many kinds of music. The small version (2 million weights) is as
//! good as the full one on the recordings Woodshed was tested with. Runs in
//! onnxruntime, like HTDemucs: the same network takes a hundred times longer in tract.
//!
//! Signal path, as the model was trained: mono 22,050 Hz -> magnitude STFT (1024, hop 441,
//! periodic Hann, reflect padding, scaled by 1/sqrt(1024)) -> 128 mel bands (Slaney, 30 Hz to
//! 11 kHz) -> ln(1 + 1000 x) -> 30-second chunks -> log-odds per 20 ms frame.

use realfft::RealFftPlanner;
use woodshed_core::engines::{Activity, BeatEngine, EngineId};

use crate::StemError;
use crate::demucs::{ort_err, ort_session};

const SR: f64 = 22050.0;
const N_FFT: usize = 1024;
const HOP: usize = 441;
const BINS: usize = N_FFT / 2 + 1;
const MELS: usize = 128;
const CHUNK: usize = 1500;
/// Frames at each edge of a chunk the model was not trained to judge.
const EDGE: usize = 6;

pub struct BeatThis {
    session: ort::session::Session,
}

/// Triangular mel filters, [band][bin].
fn filters() -> Vec<Vec<f32>> {
    let to_mel = |f: f64| if f < 1000.0 { 3.0 * f / 200.0 } else { 15.0 + 27.0 * (f / 1000.0).ln() / 6.4f64.ln() };
    let to_hz = |m: f64| if m < 15.0 { 200.0 * m / 3.0 } else { 1000.0 * (6.4f64.ln() * (m - 15.0) / 27.0).exp() };
    let (lo, hi) = (to_mel(30.0), to_mel(11000.0));
    let at: Vec<f64> = (0..MELS + 2).map(|k| to_hz(lo + (hi - lo) * k as f64 / (MELS + 1) as f64)).collect();
    (0..MELS)
        .map(|b| {
            (0..BINS)
                .map(|k| {
                    let f = k as f64 * SR / N_FFT as f64;
                    let (up, down) = ((f - at[b]) / (at[b + 1] - at[b]), (at[b + 2] - f) / (at[b + 2] - at[b + 1]));
                    up.min(down).max(0.0) as f32
                })
                .collect()
        })
        .collect()
}

/// The spectrogram the model listens to: frames of [`MELS`] values, one after the other.
fn spectrogram(x: &[f32]) -> Vec<f32> {
    if x.len() <= N_FFT {
        return vec![];
    }
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N_FFT);
    let window: Vec<f32> = (0..N_FFT).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / N_FFT as f64).cos()) as f32).collect();
    let bank: Vec<(usize, Vec<f32>)> = filters()
        .into_iter()
        .map(|f| {
            let from = f.iter().position(|v| *v > 0.0).unwrap_or(0);
            let to = f.iter().rposition(|v| *v > 0.0).map_or(from, |k| k + 1);
            (from, f[from..to].to_vec())
        })
        .collect();
    let (mut frame, mut spec) = (fft.make_input_vec(), fft.make_output_vec());
    let last = x.len() as isize - 1;
    let mut out = Vec::with_capacity((x.len() / HOP + 1) * MELS);
    for t in 0..=x.len() / HOP {
        let start = (t * HOP) as isize - (N_FFT / 2) as isize;
        for (k, v) in frame.iter_mut().enumerate() {
            let i = (start + k as isize).abs();
            *v = x[(if i > last { 2 * last - i } else { i }) as usize] * window[k];
        }
        fft.process(&mut frame, &mut spec).expect("FFT sizes match");
        let mag: Vec<f32> = spec.iter().map(|c| c.norm() / (N_FFT as f32).sqrt()).collect();
        out.extend(bank.iter().map(|(from, f)| (1000.0 * f.iter().zip(&mag[*from..]).map(|(a, b)| a * b).sum::<f32>()).ln_1p()));
    }
    out
}

/// Where each chunk starts, so that every frame is judged away from an edge.
fn starts(frames: usize) -> Vec<isize> {
    let step = CHUNK - 2 * EDGE;
    let mut v: Vec<isize> = (0..frames.div_ceil(step)).map(|k| (k * step) as isize - EDGE as isize).collect();
    // the last chunk ends with the piece rather than mostly in silence
    if frames > step
        && let Some(l) = v.last_mut()
    {
        *l = frames as isize - (CHUNK - EDGE) as isize;
    }
    v
}

impl BeatThis {
    /// `lib` and `model`: verified, as for [`crate::demucs::OrtCore`] (the model is [`crate::BEATS`]).
    pub fn new(lib: &std::path::Path, model: &[u8], threads: usize) -> Result<Self, StemError> {
        Ok(BeatThis { session: ort_session(lib, model, threads)? })
    }

    fn chunk(&mut self, spec: &[f32], start: isize) -> Result<[Vec<f32>; 2], StemError> {
        let frames = (spec.len() / MELS) as isize;
        let mut x = vec![0f32; CHUNK * MELS];
        for (t, row) in x.as_chunks_mut::<MELS>().0.iter_mut().enumerate() {
            let f = start + t as isize;
            if (0..frames).contains(&f) {
                row.copy_from_slice(&spec[f as usize * MELS..][..MELS]);
            }
        }
        let x = ort::value::Tensor::from_array(([1, CHUNK, MELS], x)).map_err(ort_err)?;
        let y = self.session.run(ort::inputs![x]).map_err(ort_err)?;
        let take = |name: &str| -> Result<Vec<f32>, StemError> {
            let v = y.get(name).ok_or_else(|| StemError::Model(format!("no output '{name}'")))?;
            let (_, v) = v.try_extract_tensor::<f32>().map_err(ort_err)?;
            if v.len() == CHUNK { Ok(v.to_vec()) } else { Err(StemError::Model(format!("{} frames in '{name}'", v.len()))) }
        };
        Ok([take("beat")?, take("downbeat")?])
    }

    /// Log-odds of a beat and of a downbeat, frame by frame.
    pub fn activity(&mut self, x: &[f32]) -> Result<Activity, StemError> {
        let spec = spectrogram(x);
        let frames = spec.len() / MELS;
        let mut a = Activity { hop: HOP as f64 / SR, beat: vec![0.0; frames], down: vec![0.0; frames] };
        // where two chunks overlap, the earlier one counts
        for at in starts(frames).into_iter().rev() {
            let [beat, down] = self.chunk(&spec, at)?;
            for t in EDGE..CHUNK - EDGE {
                if let Some(f) = usize::try_from(at + t as isize).ok().filter(|f| *f < frames) {
                    a.beat[f] = beat[t];
                    a.down[f] = down[t];
                }
            }
        }
        Ok(a)
    }
}

impl BeatEngine for BeatThis {
    fn id(&self) -> EngineId {
        "beat-this-small"
    }
    fn listen(&mut self, x: &[f32], sr: f64) -> Result<Activity, String> {
        if sr != SR {
            return Err(format!("needs {SR} Hz, got {sr}"));
        }
        self.activity(x).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_is_judged_away_from_an_edge() {
        for frames in [10, 1000, 1487, 1488, 1489, 1500, 3000, 20_000] {
            let mut seen = vec![false; frames];
            for s in starts(frames) {
                for t in EDGE..CHUNK - EDGE {
                    if let Some(f) = usize::try_from(s + t as isize).ok().and_then(|f| seen.get_mut(f)) {
                        *f = true;
                    }
                }
            }
            assert!(seen.iter().all(|s| *s), "{frames}");
        }
        assert!(starts(0).is_empty());
    }

    #[test]
    fn a_tone_lands_in_its_band() {
        let x: Vec<f32> = (0..22050).map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / SR).sin() as f32).collect();
        let s = spectrogram(&x);
        assert_eq!(s.len(), 51 * MELS);
        let row = &s[25 * MELS..26 * MELS];
        let top = (0..MELS).max_by(|&a, &b| row[a].total_cmp(&row[b])).unwrap();
        let f = filters();
        let centre = (0..BINS).max_by(|&a, &b| f[top][a].total_cmp(&f[top][b])).unwrap() as f64 * SR / N_FFT as f64;
        assert!((centre - 440.0).abs() < 40.0, "{centre}");
    }
}

//! Hybrid Transformer Demucs (Défossez et al., Meta AI; MIT licence): the default separator.
//! One pass gives four stems (drums, bass, other, vocals) and holds up in dense mixes where
//! the MDX-Net models smear guitars and keys into everything else.
//!
//! The network core (both U-Nets and the cross-domain transformer) runs as an ONNX graph in
//! onnxruntime; the signal path around it is here, ported from `demucs.htdemucs` and
//! `demucs.apply` so the result matches `apply_model(model, mix, shifts=0, overlap=0.25)`:
//!
//! - the whole track is normalised by the mean and standard deviation of its mono mix;
//! - it is cut into 7.8 s segments every 5.85 s (overlap 0.25); a short last segment is
//!   centred and filled with real neighbouring audio where there is some, zeros otherwise;
//! - each segment: reflect padding so the STFT has exactly length / hop frames, then a
//!   normalised torch-style STFT (n_fft 4096, hop 1024, periodic Hann, centre + reflect),
//!   with the Nyquist bin and two edge frames dropped, as [L re, L im, R re, R im];
//! - the network returns a complex spectrogram and a waveform per source; the spectrogram goes
//!   through the inverse STFT and the two are summed;
//! - segments are blended with triangular weights, and the normalisation is undone.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::StemError;

pub const SR: u32 = 44100;
/// training segment: 7.8 s at 44.1 kHz
pub const SEGMENT: usize = 343_980;
const NFFT: usize = 4096;
const HOP: usize = 1024;
const BINS: usize = NFFT / 2;
/// ceil(SEGMENT / HOP)
const FRAMES: usize = SEGMENT.div_ceil(HOP);
/// reflect padding before the STFT, so that frames line up with the time branch
const PAD: usize = HOP / 2 * 3;
const OVERLAP: f64 = 0.25;
/// htdemucs's four sources, in the network's output order
pub const SOURCES: [&str; 4] = ["drums", "bass", "other", "vocals"];
/// htdemucs_6s's six: guitar and piano get their own stems, and "other" is what is left
pub const SOURCES_6: [&str; 6] = ["drums", "bass", "other", "vocals", "guitar", "piano"];

/// The sources a network gives, from how many it returned.
pub fn sources_for(count: usize) -> Option<&'static [&'static str]> {
    match count {
        4 => Some(&SOURCES),
        6 => Some(&SOURCES_6),
        _ => None,
    }
}

/// What a separation gives: the network's sources by name, and `stems[source][channel]`.
pub struct Separated {
    pub sources: &'static [&'static str],
    pub stems: Vec<[Vec<f32>; 2]>,
}

impl Separated {
    /// Takes one source out (empty afterwards); None if this network has no such source.
    pub fn take(&mut self, name: &str) -> Option<[Vec<f32>; 2]> {
        let i = self.sources.iter().position(|s| *s == name)?;
        Some(std::mem::take(&mut self.stems[i]))
    }
}

/// Index of a source in [`SOURCES`].
pub fn source_index(name: &str) -> Option<usize> {
    SOURCES.iter().position(|s| *s == name)
}

/// Reflect padding without repeating the edge sample (torch's `mode="reflect"`).
fn reflect_pad(x: &[f32], left: usize, right: usize) -> Vec<f32> {
    let n = x.len() as isize;
    (-(left as isize)..n + right as isize)
        .map(|i| {
            let mut j = i;
            // a short input can need more than one reflection
            loop {
                if j < 0 {
                    j = -j;
                } else if j >= n {
                    j = 2 * (n - 1) - j;
                } else {
                    break;
                }
            }
            x[j as usize]
        })
        .collect()
}

/// The STFT pair HTDemucs was trained with.
pub struct Spectral {
    window: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
}

impl Default for Spectral {
    fn default() -> Self {
        Self::new()
    }
}

impl Spectral {
    pub fn new() -> Self {
        let window = (0..NFFT).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / NFFT as f64).cos()) as f32).collect();
        let mut planner = RealFftPlanner::<f32>::new();
        Spectral { window, fwd: planner.plan_fft_forward(NFFT), inv: planner.plan_fft_inverse(NFFT) }
    }

    /// `HTDemucs._spec` + `_magnitude` (cac) for one stereo segment of [`SEGMENT`] samples:
    /// returns [4, BINS, FRAMES], row-major.
    pub fn spec(&self, ch: [&[f32]; 2]) -> Vec<f32> {
        let norm = 1.0 / (NFFT as f32).sqrt();
        let mut out = vec![0f32; 4 * BINS * FRAMES];
        let mut frame = self.fwd.make_input_vec();
        let mut bins = self.fwd.make_output_vec();
        for (c, x) in ch.iter().enumerate() {
            debug_assert_eq!(x.len(), SEGMENT);
            // demucs' own padding, then torch.stft's centre padding
            let x1 = reflect_pad(x, PAD, PAD + FRAMES * HOP - x.len());
            let x2 = reflect_pad(&x1, NFFT / 2, NFFT / 2);
            // torch gives FRAMES + 4 frames; demucs keeps 2..2 + FRAMES
            for t in 0..FRAMES {
                let s0 = (t + 2) * HOP;
                for (k, v) in frame.iter_mut().enumerate() {
                    *v = x2[s0 + k] * self.window[k];
                }
                self.fwd.process(&mut frame, &mut bins).expect("FFT sizes match");
                for f in 0..BINS {
                    out[((2 * c) * BINS + f) * FRAMES + t] = bins[f].re * norm;
                    out[((2 * c + 1) * BINS + f) * FRAMES + t] = bins[f].im * norm;
                }
            }
        }
        out
    }

    /// `HTDemucs._mask` (cac) + `_ispec` for one source's [4, BINS, FRAMES] output: two
    /// channels of [`SEGMENT`] samples, added onto `acc`.
    pub fn ispec_add(&self, z: &[f32], acc: [&mut [f32]; 2]) {
        // the spectrogram gets the Nyquist bin back (zero) and two empty frames on each side
        let total_frames = FRAMES + 4;
        let le = HOP * FRAMES + 2 * PAD;
        // torch.istft: centre=True, so the signal starts NFFT/2 into the overlap-add buffer
        let ola_len = NFFT + HOP * (total_frames - 1);
        let mut wsum = vec![0f32; ola_len];
        for t in 0..total_frames {
            for k in 0..NFFT {
                wsum[t * HOP + k] += self.window[k] * self.window[k];
            }
        }
        // normalized=True: frames scaled by sqrt(n_fft); realfft's inverse is unscaled (x n_fft)
        let scale = (NFFT as f32).sqrt() / NFFT as f32;
        let mut bins = self.inv.make_input_vec();
        let mut frame = self.inv.make_output_vec();
        for (c, out) in acc.into_iter().enumerate() {
            let mut ola = vec![0f32; ola_len];
            // the padded frames are all zero, so only the real ones contribute
            for t in 0..FRAMES {
                for f in 0..BINS {
                    bins[f] = Complex32::new(z[((2 * c) * BINS + f) * FRAMES + t], z[((2 * c + 1) * BINS + f) * FRAMES + t]);
                }
                bins[0].im = 0.0;
                bins[BINS] = Complex32::new(0.0, 0.0);
                self.inv.process(&mut bins, &mut frame).expect("FFT sizes match");
                let at = (t + 2) * HOP;
                for k in 0..NFFT {
                    ola[at + k] += frame[k] * scale * self.window[k];
                }
            }
            // keep [NFFT/2, NFFT/2 + le), then demucs crops [PAD, PAD + SEGMENT) of that
            let start = NFFT / 2 + PAD;
            debug_assert!(start + SEGMENT <= NFFT / 2 + le);
            for (i, o) in out.iter_mut().enumerate().take(SEGMENT) {
                let w = wsum[start + i];
                if w > 1e-11 {
                    *o += ola[start + i] / w;
                }
            }
        }
    }
}

/// Runs the network core: (mix [2, SEGMENT], spectrogram [4, BINS, FRAMES]) ->
/// (spectrogram [4 sources, 4, BINS, FRAMES], waveform [4 sources, 2, SEGMENT]).
pub trait Core {
    fn run(&mut self, mix: Vec<f32>, mag: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), StemError>;
}

/// The network core in onnxruntime, loaded from the pinned library and verified model bytes.
pub struct OrtCore {
    session: ort::session::Session,
}

pub(crate) fn ort_err(e: impl std::fmt::Display) -> StemError {
    StemError::Model(e.to_string())
}

static ORT_ENV: std::sync::OnceLock<Result<ort::environment::Environment, String>> = std::sync::OnceLock::new();

/// An onnxruntime session on a verified library and verified model bytes.
pub(crate) fn ort_session(lib: &std::path::Path, model: &[u8], threads: usize) -> Result<ort::session::Session, StemError> {
    // the library is loaded once per process
    let env = ORT_ENV
        .get_or_init(|| ort::init_from(lib).map_err(|e| e.to_string())?.with_name("woodshed").build().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| StemError::Model(format!("onnxruntime could not be loaded: {e}")))?;
    let threads = if threads == 0 { std::thread::available_parallelism().map_or(4, |n| n.get()) } else { threads };
    let session = ort::session::Session::builder(env)
        .map_err(ort_err)?
        .with_intra_threads(threads)
        .map_err(ort_err)?
        .commit_from_memory(model)
        .map_err(ort_err)?;
    Ok(session)
}

impl OrtCore {
    /// `lib` must come from [`crate::store::ModelStore::verified_runtime`], `model` from
    /// [`crate::store::ModelStore::load`]. Uses up to `threads` cores (0: all of them).
    pub fn new(lib: &std::path::Path, model: &[u8], threads: usize) -> Result<Self, StemError> {
        let session = ort_session(lib, model, threads)?;
        Ok(OrtCore { session })
    }
}

impl Core for OrtCore {
    fn run(&mut self, mix: Vec<f32>, mag: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), StemError> {
        let mix = ort::value::Tensor::from_array((MIX_IN, mix)).map_err(ort_err)?;
        let mag = ort::value::Tensor::from_array((SPEC_IN, mag)).map_err(ort_err)?;
        let out = self.session.run(ort::inputs![mix, mag]).map_err(ort_err)?;
        let (_, spec) = out[0].try_extract_tensor::<f32>().map_err(ort_err)?;
        let (_, wave) = out[1].try_extract_tensor::<f32>().map_err(ort_err)?;
        Ok((spec.to_vec(), wave.to_vec()))
    }
}

pub const SPEC_IN: [usize; 4] = [1, 4, BINS, FRAMES];
pub const MIX_IN: [usize; 3] = [1, 2, SEGMENT];
const SPEC_PER_SOURCE: usize = 4 * BINS * FRAMES;
const WAVE_PER_SOURCE: usize = 2 * SEGMENT;

/// One segment of the track with its neighbours, as `TensorChunk.padded(SEGMENT)` gives it.
fn padded_segment(x: &[f32], offset: usize, len: usize) -> Vec<f32> {
    let delta = SEGMENT - len;
    let start = offset as isize - (delta / 2) as isize;
    (0..SEGMENT as isize)
        .map(|i| {
            let j = start + i;
            if j >= 0 && (j as usize) < x.len() { x[j as usize] } else { 0.0 }
        })
        .collect()
}

/// Separates a 44.1 kHz stereo track into the network's sources (four for htdemucs, six for
/// htdemucs_6s, told apart by the size of what it returns). `progress` gets (segments done, total).
pub fn separate(core: &mut dyn Core, left: &[f32], right: &[f32], progress: &mut dyn FnMut(usize, usize)) -> Result<Separated, StemError> {
    let n = left.len().min(right.len());
    if n == 0 {
        return Ok(Separated { sources: &SOURCES, stems: Vec::new() });
    }
    // demucs.api: normalise by the mono mix's mean and (unbiased) standard deviation
    let mono: Vec<f64> = (0..n).map(|i| (left[i] as f64 + right[i] as f64) / 2.0).collect();
    let mean = mono.iter().sum::<f64>() / n as f64;
    let var = if n > 1 { mono.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64 } else { 0.0 };
    let std = var.sqrt() + 1e-8;
    let norm = |x: &[f32]| -> Vec<f32> { x[..n].iter().map(|v| ((*v as f64 - mean) / std) as f32).collect() };
    let (l, r) = (norm(left), norm(right));

    let stride = ((1.0 - OVERLAP) * SEGMENT as f64) as usize;
    // triangle, peak 1 in the middle (transition_power 1)
    let half = SEGMENT / 2;
    let peak = half.max(SEGMENT - half) as f32;
    let weight: Vec<f32> = (1..=half).chain((1..=SEGMENT - half).rev()).map(|v| v as f32 / peak).collect();

    let spectral = Spectral::new();
    let mut out: Vec<[Vec<f32>; 2]> = Vec::new();
    let mut sources: &'static [&'static str] = &SOURCES;
    let mut wsum = vec![0f32; n];
    let offsets: Vec<usize> = (0..n).step_by(stride).collect();
    for (done, &offset) in offsets.iter().enumerate() {
        let len = SEGMENT.min(n - offset);
        let (sl, sr) = (padded_segment(&l, offset, len), padded_segment(&r, offset, len));
        let mag = spectral.spec([&sl, &sr]);
        let mut mix = sl;
        mix.extend_from_slice(&sr);
        let (spec, wave) = core.run(mix, mag)?;
        let count = spec.len() / SPEC_PER_SOURCE;
        let Some(names) = sources_for(count).filter(|_| spec.len() == count * SPEC_PER_SOURCE && wave.len() == count * WAVE_PER_SOURCE)
        else {
            return Err(StemError::Model(format!("unexpected output sizes {} and {}", spec.len(), wave.len())));
        };
        if out.is_empty() {
            sources = names;
            out = names.iter().map(|_| [vec![0f32; n], vec![0f32; n]]).collect();
        } else if names.len() != out.len() {
            return Err(StemError::Model("the network changed its number of sources mid-track".into()));
        }
        // centre_trim back to the segment's real length
        let trim = (SEGMENT - len) / 2;
        for (s, stem) in out.iter_mut().enumerate() {
            let mut seg =
                [wave[(s * 2) * SEGMENT..(s * 2 + 1) * SEGMENT].to_vec(), wave[(s * 2 + 1) * SEGMENT..(s * 2 + 2) * SEGMENT].to_vec()];
            let [a, b] = &mut seg;
            spectral.ispec_add(&spec[s * 4 * BINS * FRAMES..(s + 1) * 4 * BINS * FRAMES], [a, b]);
            for (c, ch) in stem.iter_mut().enumerate() {
                for i in 0..len {
                    ch[offset + i] += weight[i] * seg[c][trim + i];
                }
            }
        }
        for i in 0..len {
            wsum[offset + i] += weight[i];
        }
        progress(done + 1, offsets.len());
    }
    for stem in &mut out {
        for ch in stem.iter_mut() {
            for (v, w) in ch.iter_mut().zip(&wsum) {
                *v = ((*v / w) as f64 * std + mean) as f32;
            }
        }
    }
    Ok(Separated { sources, stems: out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflect_pad_matches_torch() {
        // torch.nn.functional.pad(tensor([[1., 2., 3.]]), (2, 2), mode="reflect")
        assert_eq!(reflect_pad(&[1.0, 2.0, 3.0], 2, 2), vec![3.0, 2.0, 1.0, 2.0, 3.0, 2.0, 1.0]);
    }

    #[test]
    fn spec_then_ispec_gives_the_segment_back() {
        let s = Spectral::new();
        let l: Vec<f32> = (0..SEGMENT).map(|i| (i as f32 * 0.013).sin() * 0.5 + (i as f32 * 0.0011).cos() * 0.2).collect();
        let r: Vec<f32> = (0..SEGMENT).map(|i| (i as f32 * 0.007).sin() * 0.3).collect();
        let z = s.spec([&l, &r]);
        let (mut a, mut b) = (vec![0f32; SEGMENT], vec![0f32; SEGMENT]);
        s.ispec_add(&z, [&mut a, &mut b]);
        // the dropped Nyquist bin and edge frames only matter at the very ends
        let err = |x: &[f32], y: &[f32]| {
            x[NFFT..SEGMENT - NFFT].iter().zip(&y[NFFT..SEGMENT - NFFT]).map(|(p, q)| (p - q).abs()).fold(0f32, f32::max)
        };
        assert!(err(&l, &a) < 1e-4, "{}", err(&l, &a));
        assert!(err(&r, &b) < 1e-4, "{}", err(&r, &b));
    }

    #[test]
    fn padded_segment_centres_short_tails() {
        let x: Vec<f32> = (0..10).map(|v| v as f32 + 1.0).collect();
        let p = padded_segment(&x, 8, 2);
        assert_eq!(p.len(), SEGMENT);
        // the two real samples sit in the middle, with real audio before them
        let mid = (SEGMENT - 2) / 2;
        assert_eq!(&p[mid..mid + 2], &[9.0, 10.0]);
        assert_eq!(p[mid - 1], 8.0);
        assert_eq!(p[mid + 2], 0.0);
    }
}

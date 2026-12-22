//! Pitch tracking for monophonic lines inside a full mix.
//!
//! Pipeline (Melodia-inspired, Salamon & Gómez 2012): STFT -> spectral peaks (parabolic
//! interpolation) -> harmonic-summation salience over 20-cent f0 bins -> Viterbi over
//! (f0 bins + unvoiced) with an L1 pitch-jump cost computed in O(K) per frame by a distance
//! transform -> contour-level voicing filter -> per-frame f0 refinement from the harmonic peaks.
//! Also produces onset-strength envelopes (SuperFlux, Böck & Widmer 2013) for beats and
//! re-articulation.

use crate::dsp::{RealFft, hann, hz_to_midi};
use crate::js::{cmp_f32, cmp_f64, f32s, jround};
use crate::types::Instrument;

#[derive(Debug, Clone)]
pub struct PitchParams {
    pub sr: f64,
    /// analysis window (samples)
    pub win: usize,
    /// zero-padded FFT size
    pub nfft: usize,
    /// hop (samples)
    pub hop: usize,
    pub midi_lo: f64,
    pub midi_hi: f64,
    /// salience resolution
    pub bin_cents: f64,
    pub harmonics: usize,
    /// harmonic weight decay
    pub alpha: f64,
    pub max_peaks: usize,
    /// Hz: below this, peaks count less (the part's register starts here)
    pub tilt_lo: f64,
    /// Hz: above this, peaks count less
    pub tilt_hi: f64,
    /// false: onsets only (the chord part needs no lead line)
    pub salience: bool,
}

pub fn default_params(instrument: Instrument, sr: f64) -> PitchParams {
    let bass = instrument == Instrument::Bass;
    PitchParams {
        sr,
        win: if bass { 2048 } else { 1024 },
        nfft: if bass { 8192 } else { 4096 },
        hop: 128,
        midi_lo: if bass { 23.0 } else { 38.0 },
        midi_hi: if bass { 70.0 } else { 95.0 },
        bin_cents: 20.0,
        harmonics: 10,
        alpha: 0.8,
        max_peaks: 40,
        // a bass line lives in the low end; a lead line between the bass and the cymbals
        tilt_lo: if bass { 35.0 } else { 150.0 },
        tilt_hi: if bass { 600.0 } else { 4000.0 },
        salience: true,
    }
}

pub struct FrameData {
    pub params: PitchParams,
    pub n_frames: usize,
    /// number of salience bins
    pub k: usize,
    pub peak_off: Vec<u32>,
    pub peak_f: Vec<f32>,
    pub peak_a: Vec<f32>,
    pub sal: Vec<f32>,
    pub sal_max: Vec<f32>,
    /// SuperFlux onset strength (full band)
    pub flux: Vec<f32>,
    /// low band (kick) flux, for downbeats
    pub flux_low: Vec<f32>,
    /// 250 Hz..3 kHz flux: strummed chords, fewer kicks and cymbals
    pub flux_mid: Vec<f32>,
    pub rms: Vec<f32>,
}

impl FrameData {
    pub fn frame_time(&self, i: usize) -> f64 {
        (i as f64 * self.params.hop as f64 + self.params.win as f64 / 2.0) / self.params.sr
    }
}

fn fmin_of(p: &PitchParams) -> f64 {
    440.0 * 2f64.powf((p.midi_lo - 69.0) / 12.0)
}

pub fn analyse_frames(x: &[f32], params: &PitchParams, progress: &mut dyn FnMut(f64)) -> FrameData {
    let p = params;
    let (sr, win, nfft, hop) = (p.sr, p.win, p.nfft, p.hop);
    let n_frames = (((x.len() as f64 - win as f64) / hop as f64).floor() as i64 + 1).max(1) as usize;
    let k_bins = jround(((p.midi_hi - p.midi_lo) * 100.0) / p.bin_cents) as usize + 1;
    let fmin = fmin_of(p);
    let mut fft = RealFft::new(nfft);
    let w = hann(win);
    let mut frame = vec![0.0f64; nfft];
    let nb = nfft / 2 + 1;
    let mut mag = vec![0.0f64; nb];
    let bin_hz = sr / nfft as f64;

    // SuperFlux on a compact log spectrum: average zero-padded bins into groups
    let flux_lo_bin = (80.0 / bin_hz).floor() as usize;
    let flux_hi_bin = (nb - 1).min((8000.0 / bin_hz).floor() as usize);
    let low_hi = (160.0 / bin_hz).floor() as usize;
    let low_lo = (35.0 / bin_hz).floor() as usize;
    let group = (jround(nfft as f64 / win as f64) as usize).max(1);
    let n_g = (flux_hi_bin - flux_lo_bin).div_ceil(group);
    let lag = 2usize;
    let mut hist: Vec<Vec<f64>> = (0..=lag).map(|_| vec![0.0; n_g]).collect();

    let mut peak_off: Vec<u32> = vec![0];
    let mut peak_f: Vec<f32> = Vec::new();
    let mut peak_a: Vec<f32> = Vec::new();
    let mut sal = vec![0f32; if p.salience { n_frames * k_bins } else { k_bins }];
    let mut sal_max = vec![0f32; n_frames];
    let mut flux = vec![0f32; n_frames];
    let mut flux_low = vec![0f32; n_frames];
    let mut flux_mid = vec![0f32; n_frames];
    let mid_g0 = (((250.0 / bin_hz - flux_lo_bin as f64) / group as f64).floor()).max(0.0) as usize;
    let mid_g1 = ((3000.0 / bin_hz - flux_lo_bin as f64) / group as f64).floor() as usize;
    let mut rms = vec![0f32; n_frames];
    let bins_per_semi = 100.0 / p.bin_cents;
    let spread = bins_per_semi; // ±1 semitone
    let fhi_cand = 440.0 * 2f64.powf((p.midi_hi + 1.0 - 69.0) / 12.0);
    let flo_cand = fmin * 2f64.powf(-1.0 / 12.0);
    let mut low_log_mag = vec![0.0f64; low_hi + 1];
    let mut prev_low: Option<Vec<f64>> = None;

    let mut pf: Vec<f64> = Vec::new();
    let mut pa: Vec<f64> = Vec::new();
    let mut order: Vec<usize> = Vec::new();
    let xs = |i: usize| -> f64 { if i < x.len() { x[i] as f64 } else { f64::NAN } };

    for i in 0..n_frames {
        let off = i * hop;
        let mut e = 0.0f64;
        for k in 0..win {
            let v = xs(off + k);
            frame[k] = v * w[k];
            e += v * v;
        }
        for v in frame[win..].iter_mut() {
            *v = 0.0;
        }
        rms[i] = f32s((e / win as f64).sqrt());
        fft.magnitude(&frame, &mut mag);

        // ---- SuperFlux (log magnitude, max-filtered reference `lag` frames back)
        {
            let cur = &mut hist[i % (lag + 1)];
            for g in 0..n_g {
                let mut s = 0.0;
                let k0 = flux_lo_bin + g * group;
                let mut k = k0;
                while k < k0 + group && k < flux_hi_bin {
                    s += mag[k];
                    k += 1;
                }
                cur[g] = (100.0 * s / group as f64).ln_1p();
            }
        }
        if i >= lag {
            let cur = &hist[i % (lag + 1)];
            let rf = &hist[(i - lag) % (lag + 1)];
            let (mut f, mut fm) = (0.0f64, 0.0f64);
            for g in 0..n_g {
                let left = if g > 0 { rf[g - 1] } else { 0.0 };
                let right = if g < n_g - 1 { rf[g + 1] } else { 0.0 };
                let r = rf[g].max(left).max(right);
                let d = cur[g] - r;
                if d > 0.0 {
                    f += d;
                    if g >= mid_g0 && g <= mid_g1 {
                        fm += d;
                    }
                }
            }
            flux[i] = f32s(f);
            flux_mid[i] = f32s(fm);
        }
        for k in low_lo..=low_hi {
            low_log_mag[k] = (100.0 * mag[k]).ln_1p();
        }
        match prev_low.as_mut() {
            Some(prev) => {
                let mut f = 0.0;
                for k in low_lo..=low_hi {
                    let d = low_log_mag[k] - prev[k];
                    if d > 0.0 {
                        f += d;
                    }
                }
                flux_low[i] = f32s(f);
                prev.copy_from_slice(&low_log_mag);
            }
            None => prev_low = Some(low_log_mag.clone()),
        }

        // ---- spectral peaks
        pf.clear();
        pa.clear();
        let mut max_a = 0.0f64;
        let k_lo = (((60f64.min(fmin * 0.94)) / bin_hz).floor() as usize).max(2);
        let k_hi = (nb - 2).min((5000.0 / bin_hz).floor() as usize);
        for k in k_lo..=k_hi {
            if mag[k] > max_a {
                max_a = mag[k];
            }
        }
        let thr = max_a * 0.0032; // -50 dB
        if max_a > 1e-7 {
            for k in k_lo..=k_hi {
                let m = mag[k];
                if m <= thr || m <= mag[k - 1] || m < mag[k + 1] {
                    continue;
                }
                let a = 20.0 * (mag[k - 1] + 1e-12).log10();
                let b = 20.0 * (m + 1e-12).log10();
                let c = 20.0 * (mag[k + 1] + 1e-12).log10();
                let den = a - 2.0 * b + c;
                let pp = if den != 0.0 { (0.5 * (a - c)) / den } else { 0.0 };
                pf.push((k as f64 + pp) * bin_hz);
                pa.push(10f64.powf((b - 0.25 * (a - c) * pp) / 20.0));
            }
        }
        // keep the strongest peaks
        let (keep_f, keep_a): (Vec<f64>, Vec<f64>) = if pf.len() > p.max_peaks {
            order.clear();
            order.extend(0..pf.len());
            order.sort_by(|u, v| cmp_f64(&pa[*v], &pa[*u]));
            order[..p.max_peaks].iter().map(|&j| (pf[j], pa[j])).unzip()
        } else {
            (pf.clone(), pa.clone())
        };
        for j in 0..keep_f.len() {
            peak_f.push(keep_f[j] as f32);
            peak_a.push(keep_a[j] as f32);
        }
        peak_off.push(peak_f.len() as u32);

        // ---- harmonic summation salience
        let base = i * k_bins;
        if p.salience {
            for j in 0..keep_f.len() {
                let f = keep_f[j];
                // gentle spectral tilt toward the part's register
                let tilt = if f < p.tilt_lo {
                    f / p.tilt_lo
                } else if f > p.tilt_hi {
                    p.tilt_hi / f
                } else {
                    1.0
                };
                let a = keep_a[j] * tilt;
                let mut hw = 1.0f64;
                for h in 1..=p.harmonics {
                    let f0 = f / h as f64;
                    if f0 < flo_cand {
                        break;
                    }
                    if f0 > fhi_cand {
                        hw *= p.alpha;
                        continue;
                    }
                    let c = (1200.0 * (f0 / fmin).log2()) / p.bin_cents;
                    let b0 = ((c - spread).ceil() as i64).max(0);
                    let b1 = ((c + spread).floor() as i64).min(k_bins as i64 - 1);
                    let mut b = b0;
                    while b <= b1 {
                        let d = (b as f64 - c).abs() / spread;
                        let cw = (d * std::f64::consts::PI * 0.5).cos();
                        let slot = &mut sal[base + b as usize];
                        *slot = f32s(*slot as f64 + a * hw * cw * cw);
                        b += 1;
                    }
                    hw *= p.alpha;
                }
            }
        }
        let mut sm = 0f32;
        if p.salience {
            for b in 0..k_bins {
                if sal[base + b] > sm {
                    sm = sal[base + b];
                }
            }
        }
        sal_max[i] = sm;
        if i & 511 == 0 {
            progress(i as f64 / n_frames as f64);
        }
    }

    FrameData { params: params.clone(), n_frames, k: k_bins, peak_off, peak_f, peak_a, sal, sal_max, flux, flux_low, flux_mid, rms }
}

pub struct Track {
    /// Viterbi bin per frame, -1 = unvoiced
    pub bin: Vec<i32>,
    /// refined pitch (MIDI float), NaN = unvoiced
    pub midi: Vec<f64>,
    /// salience on path / global reference (0..~2)
    pub strength: Vec<f32>,
    pub voicing: Vec<f32>,
    /// lead harmonic energy (dB)
    pub energy: Vec<f32>,
    /// energy of harmonics 3..8 (dB): jumps when the string is picked
    pub bright: Vec<f32>,
    /// global salience reference (strength = salience / ref)
    pub reference: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct TrackOptions {
    /// cost per semitone of pitch movement between frames
    pub jump_per_semitone: f64,
    /// max cost of any jump (lets melodies leap)
    pub jump_cap: f64,
    /// cost of switching voiced/unvoiced
    pub voicing_switch: f64,
    /// exponent applied to normalised salience
    pub sharpen: f64,
    /// voicing ramp (fraction of reference salience)
    pub v_lo: f64,
    pub v_hi: f64,
}

pub const DEFAULT_TRACK_OPTIONS: TrackOptions =
    TrackOptions { jump_per_semitone: 1.2, jump_cap: 3.2, voicing_switch: 3.0, sharpen: 3.0, v_lo: 0.08, v_hi: 0.3 };

fn quantile_f32(arr: &[f32], q: f64) -> f64 {
    let mut s = arr.to_vec();
    s.sort_by(cmp_f32);
    let idx = ((q * (s.len() as f64 - 1.0)).floor().max(0.0) as usize).min(s.len() - 1);
    s[idx] as f64
}

pub fn track_lead(fd: &FrameData, opt: &TrackOptions) -> Track {
    let (t_n, k_n) = (fd.n_frames, fd.k);
    let (sal, sal_max) = (&fd.sal, &fd.sal_max);
    let p = &fd.params;
    let reference = quantile_f32(sal_max, 0.9).max(1e-9);
    let lam = opt.jump_per_semitone / (100.0 / p.bin_cents); // per bin

    let mut voicing = vec![0f32; t_n];
    for t in 0..t_n {
        let r = sal_max[t] as f64 / reference;
        voicing[t] = f32s(((r - opt.v_lo) / (opt.v_hi - opt.v_lo)).clamp(0.02, 0.98));
    }

    // Viterbi. State K = unvoiced.
    let ks = k_n + 1;
    let mut back = vec![0u16; t_n * ks];
    let mut dd = vec![0.0f64; ks];
    let mut nn = vec![0.0f64; ks];
    let mut fw = vec![0.0f64; k_n];
    let mut fw_arg = vec![0usize; k_n];
    let mut obs = vec![0.0f64; k_n];

    let fill_obs = |t: usize, obs: &mut [f64]| -> f64 {
        let base = t * k_n;
        let m = (sal_max[t] as f64).max(1e-12);
        let lv = -(voicing[t] as f64).ln();
        for b in 0..k_n {
            obs[b] = lv - opt.sharpen * (sal[base + b] as f64 / m + 0.01).ln();
        }
        -(1.0 - voicing[t] as f64).ln()
    };

    {
        let ou = fill_obs(0, &mut obs);
        for b in 0..k_n {
            dd[b] = obs[b] + opt.voicing_switch * 0.5;
        }
        dd[k_n] = ou;
    }
    for t in 1..t_n {
        let ou = fill_obs(t, &mut obs);
        // distance transform (L1) over voiced states
        fw[0] = dd[0];
        fw_arg[0] = 0;
        for b in 1..k_n {
            let c = fw[b - 1] + lam;
            if c < dd[b] {
                fw[b] = c;
                fw_arg[b] = fw_arg[b - 1];
            } else {
                fw[b] = dd[b];
                fw_arg[b] = b;
            }
        }
        for b in (0..k_n.saturating_sub(1)).rev() {
            let c = fw[b + 1] + lam;
            if c < fw[b] {
                fw[b] = c;
                fw_arg[b] = fw_arg[b + 1];
            }
        }
        let (mut min_v, mut min_arg) = (f64::INFINITY, 0usize);
        for b in 0..k_n {
            if dd[b] < min_v {
                min_v = dd[b];
                min_arg = b;
            }
        }
        let cap_cost = min_v + opt.jump_cap;
        let from_u = dd[k_n] + opt.voicing_switch;
        let base = t * ks;
        for b in 0..k_n {
            let (mut best, mut arg) = (fw[b], fw_arg[b]);
            if cap_cost < best {
                best = cap_cost;
                arg = min_arg;
            }
            if from_u < best {
                best = from_u;
                arg = k_n;
            }
            nn[b] = best + obs[b];
            back[base + b] = arg as u16;
        }
        // unvoiced
        let to_u = min_v + opt.voicing_switch;
        if to_u < dd[k_n] {
            nn[k_n] = to_u + ou;
            back[base + k_n] = min_arg as u16;
        } else {
            nn[k_n] = dd[k_n] + ou;
            back[base + k_n] = k_n as u16;
        }
        std::mem::swap(&mut dd, &mut nn);
        // renormalise to avoid drift
        let mn = dd.iter().fold(f64::INFINITY, |a, v| a.min(*v));
        for v in dd.iter_mut() {
            *v -= mn;
        }
    }
    let (mut s, mut best_end) = (0usize, f64::INFINITY);
    for b in 0..=k_n {
        if dd[b] < best_end {
            best_end = dd[b];
            s = b;
        }
    }
    let mut bin = vec![-1i32; t_n];
    for t in (0..t_n).rev() {
        bin[t] = if s == k_n { -1 } else { s as i32 };
        if t > 0 {
            s = back[t * ks + s] as usize;
        }
    }

    let mut tr = Track {
        bin,
        midi: vec![f64::NAN; t_n],
        strength: vec![0f32; t_n],
        voicing,
        energy: vec![-120f32; t_n],
        bright: vec![-120f32; t_n],
        reference,
    };
    for t in 0..t_n {
        let b = tr.bin[t];
        if b >= 0 {
            refine_frame(fd, &mut tr, t, b as usize);
        }
    }
    tr
}

/// Exact f0 from the harmonic peaks near bin `b`, plus the lead's harmonic energy.
fn refine_frame(fd: &FrameData, tr: &mut Track, t: usize, b: usize) {
    let p = &fd.params;
    let k_n = fd.k;
    let fmin = fmin_of(p);
    tr.bin[t] = b as i32;
    tr.strength[t] = f32s(fd.sal[t * k_n + b] as f64 / tr.reference);
    let f0 = fmin * 2f64.powf((b as f64 * p.bin_cents) / 1200.0);
    let (o0, o1) = (fd.peak_off[t] as usize, fd.peak_off[t + 1] as usize);
    let (mut num, mut den, mut e, mut eh) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for h in 1..=8usize {
        let target = f0 * h as f64;
        let (mut best_a, mut best_f) = (0.0f64, 0.0f64);
        for j in o0..o1 {
            let f = fd.peak_f[j] as f64;
            let c = (1200.0 * (f / target).log2()).abs();
            if c < 45.0 && fd.peak_a[j] as f64 > best_a {
                best_a = fd.peak_a[j] as f64;
                best_f = f;
            }
        }
        if best_a > 0.0 {
            let wgt = best_a / (h as f64).sqrt();
            num += wgt * (best_f / h as f64);
            den += wgt;
            e += best_a * best_a;
            if h >= 3 {
                eh += best_a * best_a;
            }
        }
    }
    tr.midi[t] = hz_to_midi(if den > 0.0 { num / den } else { f0 });
    tr.energy[t] = f32s(10.0 * (e + 1e-12).log10());
    tr.bright[t] = f32s(10.0 * (eh + 1e-12).log10());
}

/// Bass lines: the tracker can lock onto the octave above the played note (a guitar doubles the
/// root there and the even harmonics of a low note line up with it). Where the sub-octave
/// fundamental is clearly present through most of a steady run, the run moves down. Returns the
/// number of runs moved.
pub fn prefer_sub_octave(fd: &FrameData, tr: &mut Track) -> usize {
    let p = &fd.params;
    let fmin = fmin_of(p);
    let shift = jround(1200.0 / p.bin_cents) as i32;
    let t_n = tr.bin.len();
    let peak_near = |t: usize, f: f64| -> f64 {
        let mut a = 0.0f64;
        for j in fd.peak_off[t] as usize..fd.peak_off[t + 1] as usize {
            if (1200.0 * (fd.peak_f[j] as f64 / f).log2()).abs() < 45.0 {
                a = a.max(fd.peak_a[j] as f64);
            }
        }
        a
    };
    let mut moved = 0;
    let mut t = 0usize;
    while t < t_n {
        if tr.bin[t] < 0 {
            t += 1;
            continue;
        }
        let mut e = t + 1;
        while e < t_n && tr.bin[e] >= 0 && (tr.midi[e] - tr.midi[t]).abs() < 1.0 {
            e += 1;
        }
        if e - t >= 3 && tr.bin[t] - shift >= 0 {
            let mut yes = 0usize;
            for u in t..e {
                let f0 = fmin * 2f64.powf((tr.bin[u] as f64 * p.bin_cents) / 1200.0);
                if peak_near(u, f0 / 2.0) > 0.3 * peak_near(u, f0) {
                    yes += 1;
                }
            }
            if yes as f64 >= 0.5 * (e - t) as f64 {
                for u in t..e {
                    if tr.bin[u] - shift >= 0 {
                        let nb = (tr.bin[u] - shift) as usize;
                        refine_frame(fd, tr, u, nb);
                    }
                }
                moved += 1;
            }
        }
        t = e;
    }
    moved
}

/// Follow each surviving contour past the point where frame-level voicing gave up: a ringing,
/// slid or legato note that is still the strongest pitch in the frame is the same note. Only
/// extends existing notes, so it cannot invent new ones.
pub fn extend_tails(fd: &FrameData, tr: &mut Track, max_sec: f64) {
    let (k_n, sal, sal_max) = (fd.k, &fd.sal, &fd.sal_max);
    let t_n = tr.midi.len();
    let p = &fd.params;
    let max_frames = jround((max_sec * p.sr) / p.hop as f64) as i64;
    let reach = jround(150.0 / p.bin_cents) as i64; // follow glides up to 1.5 semitones per frame
    let mut t = 1usize;
    while t < t_n {
        if !tr.midi[t].is_nan() || tr.midi[t - 1].is_nan() || tr.bin[t - 1] < 0 {
            t += 1;
            continue;
        }
        let mut pk = 0.0f64;
        let mut j = t as i64 - 1;
        while j >= 0 && j > t as i64 - 1 - max_frames && !tr.midi[j as usize].is_nan() {
            pk = pk.max(sal[j as usize * k_n + tr.bin[j as usize] as usize] as f64);
            j -= 1;
        }
        let mut b = tr.bin[t - 1] as i64;
        let mut u = t;
        while u < t_n && tr.midi[u].is_nan() && ((u - t) as i64) < max_frames {
            let base = u * k_n;
            let (mut bb, mut bv) = (-1i64, 0.0f64);
            let lo = (b - reach).max(1);
            let hi = (b + reach).min(k_n as i64 - 2);
            let mut k = lo;
            while k <= hi {
                let v = sal[base + k as usize] as f64;
                if v > bv && v >= sal[base + k as usize - 1] as f64 && v >= sal[base + k as usize + 1] as f64 {
                    bv = v;
                    bb = k;
                }
                k += 1;
            }
            if bb < 0 || bv < 0.05 * pk || bv < 0.6 * sal_max[u] as f64 || bv < 0.01 * tr.reference {
                break;
            }
            refine_frame(fd, tr, u, bb as usize);
            b = bb;
            u += 1;
        }
        t = u + 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Above,
}

/// Accompaniment guard: drop weak contours far below (or, for a bass line, far above) the
/// surrounding line. Returns the number of contours dropped.
pub fn drop_accompaniment(tr: &mut Track, hop_sec: f64, side: Side) -> usize {
    let t_n = tr.midi.len();
    struct C {
        a: usize,
        b: usize,
        pitch: f64,
        strength: f64,
    }
    let mut cs: Vec<C> = Vec::new();
    let mut t = 0usize;
    while t < t_n {
        if tr.midi[t].is_nan() {
            t += 1;
            continue;
        }
        let mut e = t;
        while e + 1 < t_n && !tr.midi[e + 1].is_nan() && (tr.midi[e + 1] - tr.midi[e]).abs() < 1.5 {
            e += 1;
        }
        let mut ps: Vec<f64> = Vec::with_capacity(e - t + 1);
        let mut ss = 0.0f64;
        for k in t..=e {
            ps.push(tr.midi[k]);
            ss += tr.strength[k] as f64;
        }
        ps.sort_by(cmp_f64);
        cs.push(C { a: t, b: e + 1, pitch: ps[ps.len() >> 1], strength: ss / (e - t + 1) as f64 });
        t = e + 1;
    }
    if cs.len() < 4 {
        return 0;
    }
    let mut strs: Vec<f64> = cs.iter().map(|c| c.strength).collect();
    strs.sort_by(cmp_f64);
    let typical = strs[(strs.len() as f64 * 0.6).floor() as usize];
    let w = 4.0 / hop_sec;
    let mut dropped = 0;
    for ci in 0..cs.len() {
        let c = &cs[ci];
        if c.strength >= 0.6 * typical {
            continue;
        }
        let mid = (c.a + c.b) as f64 / 2.0;
        let mut near: Vec<(f64, f64)> = Vec::new();
        for (di, d) in cs.iter().enumerate() {
            if di != ci && d.strength >= 1.5 * c.strength && ((d.a + d.b) as f64 / 2.0 - mid).abs() < w {
                near.push((d.pitch, (d.b - d.a) as f64 * d.strength));
            }
        }
        if near.len() < 3 {
            continue;
        }
        near.sort_by(|x, y| cmp_f64(&x.0, &y.0));
        let tot: f64 = near.iter().map(|x| x.1).sum();
        let (mut acc, mut med) = (0.0, near[near.len() - 1].0);
        for &(pp, wt) in &near {
            acc += wt;
            if acc >= tot / 2.0 {
                med = pp;
                break;
            }
        }
        let keep = match side {
            Side::Below => c.pitch > med - 16.0,
            Side::Above => c.pitch < med + 16.0,
        };
        if keep {
            continue;
        }
        for k in c.a..c.b {
            tr.midi[k] = f64::NAN;
            tr.bin[k] = -1;
        }
        dropped += 1;
    }
    dropped
}

/// Contour-level voicing: drop weak or tiny contours (accompaniment leaking into gaps).
pub fn filter_contours(tr: &mut Track, min_frames: usize, rel_thresh: f64) {
    let t_n = tr.midi.len();
    let mut voiced: Vec<f64> = (0..t_n).filter(|&t| !tr.midi[t].is_nan()).map(|t| tr.strength[t] as f64).collect();
    if voiced.is_empty() {
        return;
    }
    voiced.sort_by(cmp_f64);
    let reference = voiced[(voiced.len() as f64 * 0.75).floor() as usize];
    let mut t = 0usize;
    while t < t_n {
        if tr.midi[t].is_nan() {
            t += 1;
            continue;
        }
        let mut e = t;
        // a contour ends at an unvoiced frame or a large jump
        while e + 1 < t_n && !tr.midi[e + 1].is_nan() && (tr.midi[e + 1] - tr.midi[e]).abs() < 1.5 {
            e += 1;
        }
        let m: f64 = (t..=e).map(|k| tr.strength[k] as f64).sum::<f64>() / (e - t + 1) as f64;
        let len = e - t + 1;
        if len < min_frames || m < rel_thresh * reference {
            for k in t..=e {
                tr.midi[k] = f64::NAN;
                tr.bin[k] = -1;
            }
        }
        t = e + 1;
    }
}

/// Sustained low-band level per frame, in dB below the track's loud bass passages.
///
/// A bass note leaves energy low in the spectrum for as long as it rings. A kick drum leaves only
/// a burst, and a guitar solo next to nothing. So: spectral-peak power between 30 and 220 Hz in
/// each frame, then a running median over ~240 ms (anything shorter than ~120 ms, like a kick,
/// is removed), then measured against the 95th percentile, where the bass is plainly playing.
/// 0 dB is "as loud as the bass gets in this track"; −40 dB is next to silence.
pub fn bass_presence(fd: &FrameData) -> Vec<f32> {
    let n = fd.n_frames;
    let mut low = vec![0f32; n];
    for (t, v) in low.iter_mut().enumerate() {
        for j in fd.peak_off[t] as usize..fd.peak_off[t + 1] as usize {
            let f = fd.peak_f[j];
            if (30.0..=220.0).contains(&f) {
                *v += fd.peak_a[j] * fd.peak_a[j];
            }
        }
    }
    let hop = fd.params.hop as f64 / fd.params.sr;
    let half = ((0.12 / hop).round() as usize).max(1);
    let mut sus = vec![0f32; n];
    let mut win: Vec<f32> = Vec::with_capacity(2 * half + 1);
    for (t, s) in sus.iter_mut().enumerate() {
        win.clear();
        win.extend_from_slice(&low[t.saturating_sub(half)..(t + half + 1).min(n)]);
        win.sort_by(cmp_f32);
        *s = win[win.len() / 2];
    }
    let mut sorted: Vec<f32> = sus.iter().copied().filter(|v| *v > 0.0).collect();
    if sorted.is_empty() {
        return vec![-120.0; n];
    }
    sorted.sort_by(cmp_f32);
    let reference = sorted[((sorted.len() as f64 * 0.95) as usize).min(sorted.len() - 1)].max(1e-12);
    sus.iter().map(|&v| if v > 0.0 { 10.0 * (v / reference).log10() } else { -120.0 }).collect()
}

/// Drop the contours of a bass track that sound where no bass is playing: fewer than half of
/// their frames reach `floor_db` on [`bass_presence`]. Returns the number of contours dropped.
pub fn drop_where_no_bass(presence: &[f32], tr: &mut Track, floor_db: f32) -> usize {
    let t_n = tr.midi.len().min(presence.len());
    let mut dropped = 0;
    let mut t = 0usize;
    while t < t_n {
        if tr.midi[t].is_nan() {
            t += 1;
            continue;
        }
        let mut e = t;
        while e + 1 < t_n && !tr.midi[e + 1].is_nan() && (tr.midi[e + 1] - tr.midi[e]).abs() < 1.5 {
            e += 1;
        }
        let present = (t..=e).filter(|&k| presence[k] >= floor_db).count();
        if present * 2 < e - t + 1 {
            for k in t..=e {
                tr.midi[k] = f64::NAN;
                tr.bin[k] = -1;
            }
            dropped += 1;
        }
        t = e + 1;
    }
    dropped
}

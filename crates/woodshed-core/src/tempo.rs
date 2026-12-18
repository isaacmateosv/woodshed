//! Tempo and beat grid: autocorrelation tempo estimate with a log-normal prior around 120 BPM,
//! then dynamic-programming beat tracking (Ellis 2007). Downbeat phase from low-band (kick)
//! accents; the chord pass may move it later.

use crate::js::{cmp_f64, fixed, jround};
use crate::types::BeatGrid;

fn upper_median(a: &[f64]) -> f64 {
    let mut s = a.to_vec();
    s.sort_by(cmp_f64);
    if s.is_empty() { 0.0 } else { s[s.len() >> 1] }
}

pub fn track_beats(flux: &[f32], flux_low: &[f32], hop: f64, t0: f64, bpm_hint: Option<f64>) -> BeatGrid {
    let t_n = flux.len();
    if t_n < 50 {
        return BeatGrid { bpm: 120.0, beats: vec![], downbeat: 0, beats_per_bar: 4, confidence: 0.0 };
    }
    // normalise the onset envelope (high-pass by subtracting a local mean)
    let mut o = vec![0.0f64; t_n];
    let w = jround(0.4 / hop) as usize;
    let mut pre = vec![0.0f64; t_n + 1];
    let mut run = 0.0;
    for t in 0..t_n {
        run += flux[t] as f64;
        pre[t + 1] = run;
    }
    for t in 0..t_n {
        let a = t.saturating_sub(w);
        let b = t_n.min(t + w + 1);
        o[t] = (flux[t] as f64 - (pre[b] - pre[a]) / (b - a) as f64).max(0.0);
    }
    let mut sd = (o.iter().map(|v| v * v).sum::<f64>() / t_n as f64).sqrt();
    if sd == 0.0 || sd.is_nan() {
        sd = 1.0;
    }
    for v in o.iter_mut() {
        *v /= sd;
    }

    // ---- tempo by autocorrelation
    let min_lag = jround(60.0 / 220.0 / hop) as usize;
    let max_lag = (t_n - 1).min(jround(60.0 / 45.0 / hop) as usize);
    let mut best_lag = jround(60.0 / 120.0 / hop) as usize;
    let mut best = f64::NEG_INFINITY;
    let mut ac = vec![0.0f64; max_lag + 2];
    for lag in min_lag..=max_lag + 1 {
        let mut s = 0.0;
        for t in lag..t_n {
            s += o[t] * o[t - lag];
        }
        ac[lag] = s / (t_n as f64 - lag as f64);
    }
    let mut ac_mean = 0.0;
    for lag in min_lag..=max_lag {
        ac_mean += ac[lag];
    }
    ac_mean /= (max_lag - min_lag + 1) as f64;
    let center = bpm_hint.unwrap_or(120.0);
    let width = if bpm_hint.is_some() { 0.08 } else { 0.9 };
    for lag in min_lag..=max_lag {
        let bpm = 60.0 / (lag as f64 * hop);
        let prior = (-0.5 * ((bpm / center).log2() / width).powi(2)).exp();
        // reward lags whose double also correlates (metrical support)
        let support = if lag * 2 <= max_lag + 1 { 0.5 * ac[lag * 2] } else { 0.0 };
        let s = (ac[lag] + support) * prior;
        if s > best && ac[lag] >= ac[lag - 1] && ac[lag] >= ac[lag + 1] {
            best = s;
            best_lag = lag;
        }
    }
    // parabolic refinement
    let (y0, y1, y2) = (ac[best_lag - 1], ac[best_lag], ac[best_lag + 1]);
    let den = y0 - 2.0 * y1 + y2;
    let period = best_lag as f64 + if den != 0.0 { (0.5 * (y0 - y2)) / den } else { 0.0 };
    let confidence = ((y1 - ac_mean) / (y1.abs() + 1e-9)).clamp(0.0, 1.0);

    // ---- DP beat tracking
    let tight = 100.0;
    let mut c = vec![0.0f64; t_n];
    let mut p = vec![-1i64; t_n];
    let lo = jround(period / 2.0) as i64;
    let hi = jround(period * 2.0) as i64;
    for t in 0..t_n as i64 {
        let (mut best_s, mut arg) = (0.0f64, -1i64);
        let mut tau = t - hi;
        while tau <= t - lo {
            if tau >= 0 {
                let r = ((t - tau) as f64 / period).ln();
                let s = c[tau as usize] - tight * r * r;
                if arg < 0 || s > best_s {
                    best_s = s;
                    arg = tau;
                }
            }
            tau += 1;
        }
        c[t as usize] = o[t as usize] + if arg >= 0 { best_s } else { 0.0 };
        p[t as usize] = arg;
    }
    // best end within the last period
    let (mut end, mut end_s) = (t_n - 1, f64::NEG_INFINITY);
    for t in t_n.saturating_sub(jround(period) as usize)..t_n {
        if c[t] > end_s {
            end_s = c[t];
            end = t;
        }
    }
    let mut idx: Vec<usize> = Vec::new();
    let mut t = end as i64;
    while t >= 0 {
        idx.push(t as usize);
        if p[t as usize] < 0 {
            break;
        }
        t = p[t as usize];
    }
    idx.reverse();
    // extend the grid to both ends so early and late notes have beats
    let mut beats: Vec<f64> = idx.iter().map(|&i| t0 + i as f64 * hop).collect();
    let ibi = if beats.len() > 2 {
        let d: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
        upper_median(&d)
    } else {
        period * hop
    };
    while !beats.is_empty() && beats[0] - ibi > -ibi * 0.5 {
        beats.insert(0, beats[0] - ibi);
    }
    let last_t = t0 + t_n as f64 * hop;
    while !beats.is_empty() && beats[beats.len() - 1] + ibi < last_t + ibi {
        let b = beats[beats.len() - 1] + ibi;
        beats.push(b);
    }

    // ---- downbeat phase from kick accents (picks beat 1 or 3; the user can shift it)
    let at = |time: f64| -> f64 {
        let f = jround((time - t0) / hop) as i64;
        let mut m = 0.0f64;
        for j in (f - 3).max(0)..=(f + 3).min(t_n as i64 - 1) {
            m = m.max(flux_low[j as usize] as f64);
        }
        m
    };
    let mut phase = [0.0f64; 4];
    for (i, &b) in beats.iter().enumerate() {
        phase[i % 4] += at(b);
    }
    let mut downbeat = 0usize;
    for k in 1..4 {
        if phase[k] > phase[downbeat] {
            downbeat = k;
        }
    }

    BeatGrid {
        bpm: fixed(60.0 / ibi, 1),
        beats: beats.iter().map(|b| fixed(*b, 4)).collect(),
        downbeat,
        beats_per_bar: 4,
        confidence: fixed(confidence, 2),
    }
}

/// Re-grid with a fixed BPM (user override), keeping the phase of the detected grid.
pub fn regrid(grid: &BeatGrid, bpm: f64, duration: f64) -> BeatGrid {
    let ibi = 60.0 / bpm;
    let anchor = if grid.beats.is_empty() { 0.0 } else { grid.beats[grid.downbeat.min(grid.beats.len() - 1)] };
    let mut b = anchor;
    while b - ibi > -ibi * 0.5 {
        b -= ibi;
    }
    let mut beats = Vec::new();
    while b < duration + ibi {
        beats.push(fixed(b, 4));
        b += ibi;
    }
    let first = beats.iter().position(|x| (x - anchor).abs() < ibi / 2.0).unwrap_or(0);
    BeatGrid { bpm, beats, downbeat: first % 4, ..grid.clone() }
}

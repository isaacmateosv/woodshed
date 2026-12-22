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
        return BeatGrid::new(120.0, vec![], 0, 4, 0.0);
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
    let (period, confidence) = period_of(&o, hop, bpm_hint.unwrap_or(120.0), if bpm_hint.is_some() { 0.08 } else { 0.9 });

    // ---- DP beat tracking
    let mut idx = dp_beats(&o, period);
    // a song that changes tempo gets each section tracked at its own tempo
    let sections = if bpm_hint.is_none() { tempo_sections(&o, hop, period) } else { vec![] };
    let mut changes = sections.len() >= 2;
    if changes {
        let mut split: Vec<usize> = Vec::new();
        for &(a, b, p) in &sections {
            for i in dp_beats(&o[a..b], p) {
                let f = a + i;
                // where two sections meet, a beat too close to the last one is the same beat
                if split.last().is_none_or(|&l| (f - l) as f64 > 0.5 * p) {
                    split.push(f);
                }
            }
        }
        let fit = |ix: &[usize]| ix.iter().map(|&i| o[i]).sum::<f64>() / ix.len().max(1) as f64;
        // how unevenly the beats fall against the tempo they should keep (mean |log ratio|)
        let uneven = |ix: &[usize], expect: &dyn Fn(usize) -> f64| {
            ix.windows(2).map(|w| ((w[1] - w[0]) as f64 / expect(w[0])).ln().abs()).sum::<f64>() / ix.len().saturating_sub(1).max(1) as f64
        };
        let local = |f: usize| sections.iter().find(|s| f >= s.0 && f < s.1).map_or(period, |s| s.2);
        let (u_split, u_one) = (uneven(&split, &local), uneven(&idx, &|_| period));
        // believed when the beats land on more onsets, or on as many while keeping a far
        // steadier pulse (in an even stream of notes any grid lands on onsets; only one keeps time)
        if fit(&split) > SECTIONS_GAIN * fit(&idx) || (fit(&split) >= 0.97 * fit(&idx) && u_split < 0.5 * u_one) {
            idx = split;
        } else {
            changes = false;
        }
    }
    // extend the grid to both ends so early and late notes have beats
    let mut beats: Vec<f64> = idx.iter().map(|&i| t0 + i as f64 * hop).collect();
    let ibi = if beats.len() > 2 {
        let d: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
        upper_median(&d)
    } else {
        period * hop
    };
    // after a tempo change the ends keep their own sections' tempo
    let (ibi_head, ibi_tail) = if changes { (sections[0].2 * hop, sections[sections.len() - 1].2 * hop) } else { (ibi, ibi) };
    while !beats.is_empty() && beats[0] - ibi_head > -ibi_head * 0.5 {
        beats.insert(0, beats[0] - ibi_head);
    }
    let last_t = t0 + t_n as f64 * hop;
    while !beats.is_empty() && beats[beats.len() - 1] + ibi_tail < last_t + ibi_tail {
        let b = beats[beats.len() - 1] + ibi_tail;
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

    BeatGrid::new(fixed(60.0 / ibi, 1), beats.iter().map(|b| fixed(*b, 4)).collect(), downbeat, 4, fixed(confidence, 2))
}

/// The beat period (in frames) of an onset envelope by autocorrelation, with a log-normal prior
/// on the tempo around `center` BPM, and how clearly it stands out (0..1).
fn period_of(o: &[f64], hop: f64, center: f64, width: f64) -> (f64, f64) {
    let t_n = o.len();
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
    (period, confidence)
}

/// Beat frames by dynamic programming (Ellis 2007): onsets rewarded, gaps far from `period`
/// penalised.
fn dp_beats(o: &[f64], period: f64) -> Vec<usize> {
    dp_beats_tight(o, period, 100.0)
}

fn dp_beats_tight(o: &[f64], period: f64, tight: f64) -> Vec<usize> {
    let t_n = o.len();
    if t_n == 0 {
        return vec![];
    }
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
    idx
}

/// How firmly the steady pulse holds its tempo: a beat 2% early or late costs little (a band
/// drifts), one 15% off costs more than any onset is worth (a soloist's note, not the beat).
const STEADY: f64 = 1500.0;

/// The period within 8% of `period` at which the onsets recur most strongly, listening for the
/// beat and its half in stretches of `PULSE_SPAN` frames (so a slow drift does not blur it).
/// Choosing by how well tracked beats score would favour faster tempi: more beats, more score.
fn pulse_period(o: &[f64], period: f64) -> f64 {
    let strength = |p: f64| -> f64 {
        o.chunks(PULSE_SPAN)
            .filter(|c| c.len() * 2 >= PULSE_SPAN || o.len() < PULSE_SPAN)
            .map(|c| {
                let line = |harmonic: f64| {
                    let w = std::f64::consts::TAU * harmonic / p;
                    let (re, im) = c.iter().enumerate().fold((0.0, 0.0), |(re, im), (t, v)| {
                        let (s, c) = (w * t as f64).sin_cos();
                        (re + v * c, im + v * s)
                    });
                    re.hypot(im)
                };
                line(1.0) + 0.5 * line(2.0)
            })
            .sum()
    };
    (-40..=40)
        .map(|k| period * (1.0 + 0.002 * k as f64))
        .map(|p| (strength(p), p))
        .fold((f64::NEG_INFINITY, period), |a, b| if b.0 > a.0 { b } else { a })
        .1
}

/// About 24 seconds.
const PULSE_SPAN: usize = 4096;

/// The steady pulse under the onsets: beat times in frames. [`dp_beats`] rides from onset to
/// onset, so a soloist's syncopations pull its beats about; this holds the tempo a rhythm
/// section would, at the tempo of [`pulse_period`].
fn steady_beats(o: &[f64], period: f64) -> Vec<f64> {
    let n = o.len();
    if n == 0 {
        return vec![];
    }
    // an onset a frame or two off the beat still counts
    let kernel = [0.25, 0.6, 1.0, 0.6, 0.25];
    let soft: Vec<f64> = (0..n)
        .map(|t| kernel.iter().enumerate().map(|(k, w)| (t + k).checked_sub(2).and_then(|i| o.get(i)).map_or(0.0, |v| w * v)).sum())
        .collect();
    let mean = soft.iter().sum::<f64>() / n as f64;
    let level: Vec<f64> = soft.iter().map(|v| v - mean).collect();
    let period = pulse_period(&level, period);
    let idx = dp_beats_tight(&level, period, STEADY);
    // frames are 6 ms apart: a line through the neighbouring beats takes out the rounding
    (0..idx.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(4), (i + 5).min(idx.len()));
            let m = (b - a) as f64;
            let (mx, my) = ((a + b - 1) as f64 / 2.0, idx[a..b].iter().sum::<usize>() as f64 / m);
            let (sxy, sxx) = (a..b).fold((0.0, 0.0), |(xy, xx), j| {
                let dx = j as f64 - mx;
                (xy + dx * (idx[j] as f64 - my), xx + dx * dx)
            });
            my + if sxx > 0.0 { sxy / sxx * (i as f64 - mx) } else { 0.0 }
        })
        .collect()
}

/// The pulse to click along to: the song's beat held steady, with the bar lines of `grid`.
/// None where a steady pulse would be wrong: a song that changes tempo, a bar counted in
/// eighths, or free time, where it lands on far fewer onsets than the grid does.
///
/// It listens to the kick and the bass (`flux_low`) wherever there are any: a solo is the
/// loudest thing in its register, and plays around the beat rather than on it.
pub fn steady_pulse(flux: &[f32], flux_low: &[f32], hop: f64, t0: f64, grid: &BeatGrid) -> Option<BeatGrid> {
    if flux.len() < 50 || grid.beats.len() < 8 || grid.beat_unit != 4 {
        return None;
    }
    let o = onset_envelope(flux, hop);
    let period = 60.0 / grid.bpm / hop;
    if tempo_sections(&o, hop, period).len() >= 2 {
        return None;
    }
    let low = onset_envelope(flux_low, hop);
    // a guitar on its own has nothing down there to follow
    let band = low.iter().filter(|v| **v > 1.0).count() as f64 * hop > 0.02 * flux.len() as f64 * hop;
    let lead: Vec<f64> = if band { low.iter().zip(&o).map(|(l, a)| l + 0.25 * a).collect() } else { o.clone() };
    let mut beats: Vec<f64> = steady_beats(&lead, period).iter().map(|f| t0 + f * hop).collect();
    if beats.len() < 8 {
        return None;
    }
    // the strongest onset within 25 ms of each beat
    let near = jround(0.025 / hop) as i64;
    let fit = |b: &[f64]| {
        let at = |t: f64| {
            let f = jround((t - t0) / hop) as i64;
            (f - near..=f + near).filter_map(|i| usize::try_from(i).ok().and_then(|i| o.get(i))).fold(0.0, |m: f64, v| m.max(*v))
        };
        b.iter().map(|&t| at(t)).sum::<f64>() / b.len() as f64
    };
    if fit(&beats) < 0.6 * fit(&grid.beats) {
        return None;
    }
    let mut ioi: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    ioi.sort_by(cmp_f64);
    let ibi = ioi[ioi.len() / 2];
    while beats[0] - ibi > -0.5 * ibi {
        beats.insert(0, beats[0] - ibi);
    }
    let end = t0 + flux.len() as f64 * hop;
    while beats[beats.len() - 1] < end {
        beats.push(beats[beats.len() - 1] + ibi);
    }
    // the bar line most of the grid's own bar lines agree on
    let bar = grid.beats_per_bar.max(1);
    let mut votes = vec![0usize; bar];
    for &t in grid.beats.iter().skip(grid.downbeat).step_by(bar) {
        let k = beats.partition_point(|&b| b < t);
        let k = if k > 0 && (k == beats.len() || t - beats[k - 1] < beats[k] - t) { k - 1 } else { k };
        votes[k % bar] += 1;
    }
    let downbeat = (0..bar).max_by_key(|&k| (votes[k], bar - k)).unwrap_or(0);
    let beats = beats.iter().map(|b| fixed(*b, 4)).collect();
    Some(BeatGrid { bpm: fixed(60.0 / ibi, 1), beats, downbeat, ..grid.clone() })
}

/// Seconds of music a tempo estimate listens to, and how far apart the estimates are.
const TEMPO_WINDOW: f64 = 6.0;
const TEMPO_STEP: f64 = 1.0;
/// Two tempi this far apart (ratio) are different tempi, not drift.
const TEMPO_CHANGE: f64 = 0.07;
/// A tempo must hold this long (seconds) to be a section of its own: shorter stretches are a
/// half-time feel or a fill, which the beat tracker rides through at the song's tempo.
const MIN_TEMPO_SECTION: f64 = 15.0;
/// How much better (mean onset strength on the beats) the sectioned grid must fit the music
/// than one tempo throughout, for the sections to be believed.
const SECTIONS_GAIN: f64 = 1.15;

/// Where the tempo changes: sections (first frame, end frame, period in frames). Fewer than two
/// sections when the song keeps one tempo.
///
/// The tempo is measured in short windows, each restricted to near the song's overall tempo so
/// it cannot jump to half or double time; runs of windows agreeing on a tempo clearly away from
/// their neighbours' become sections, which [`dp_beats`] then tracks one by one.
fn tempo_sections(o: &[f64], hop: f64, period: f64) -> Vec<(usize, usize, f64)> {
    let t_n = o.len();
    let win = jround(TEMPO_WINDOW / hop) as usize;
    let step = jround(TEMPO_STEP / hop) as usize;
    if t_n < 2 * win || step == 0 {
        return vec![];
    }
    let local = |a: usize| -> f64 {
        let w = &o[a..(a + win).min(t_n)];
        // the strongest autocorrelation peak between 0.6x and 1.7x the overall period
        let (lo, hi) = ((period * 0.6) as usize, ((period * 1.7) as usize).min(w.len() - 2));
        let ac = |lag: usize| (lag..w.len()).map(|t| w[t] * w[t - lag]).sum::<f64>() / (w.len() - lag) as f64;
        let vals: Vec<f64> = (lo.saturating_sub(1)..=hi + 1).map(ac).collect();
        let peaks: Vec<usize> = (1..vals.len() - 1).filter(|&k| vals[k] >= vals[k - 1] && vals[k] >= vals[k + 1]).collect();
        let top = peaks.iter().map(|&k| vals[k]).fold(f64::NEG_INFINITY, f64::max);
        // the fastest pulse nearly as strong as the strongest: an even run of eighths correlates
        // at the quarter and the half note alike, and the beat is the quarter
        let Some(&k) = peaks.iter().find(|&&k| vals[k] >= 0.8 * top) else { return period };
        let den = vals[k - 1] - 2.0 * vals[k] + vals[k + 1];
        let off = if den != 0.0 { 0.5 * (vals[k - 1] - vals[k + 1]) / den } else { 0.0 };
        (lo.saturating_sub(1) + k) as f64 + off
    };
    let starts: Vec<usize> = (0..=t_n - win).step_by(step).collect();
    let raw: Vec<f64> = starts.iter().map(|&a| local(a)).collect();
    // median of three steadies single odd windows
    let est: Vec<f64> = (0..raw.len())
        .map(|i| {
            let mut v = [raw[i.saturating_sub(1)], raw[i], raw[(i + 1).min(raw.len() - 1)]];
            v.sort_by(cmp_f64);
            v[1]
        })
        .collect();
    // runs of windows agreeing with the run's first window
    let mut runs: Vec<(usize, usize)> = Vec::new(); // window index range [a, b]
    let mut a = 0;
    for i in 1..=est.len() {
        if i == est.len() || (est[i] / est[a] - 1.0).abs() > TEMPO_CHANGE {
            runs.push((a, i - 1));
            a = i;
        }
    }
    // windows lying wholly inside a section of that length
    let min_windows = ((MIN_TEMPO_SECTION - TEMPO_WINDOW) / TEMPO_STEP).round() as usize + 1;
    let long: Vec<(usize, usize)> = runs.into_iter().filter(|r| r.1 - r.0 + 1 >= min_windows).collect();
    if long.len() < 2 {
        return vec![];
    }
    let median = |r: &(usize, usize)| {
        let mut v = est[r.0..=r.1].to_vec();
        v.sort_by(cmp_f64);
        v[v.len() / 2]
    };
    // neighbouring long runs at the same tempo are one section
    let mut merged: Vec<((usize, usize), f64)> = Vec::new();
    for r in long {
        let p = median(&r);
        match merged.last_mut() {
            Some((m, mp)) if (p / *mp - 1.0).abs() <= TEMPO_CHANGE => {
                m.1 = r.1;
            }
            _ => merged.push((r, p)),
        }
    }
    if merged.len() < 2 {
        return vec![];
    }
    // boundaries halfway between the windows' centres where one tempo ends and the next begins
    let centre = |w: usize| starts[w] + win / 2;
    let mut out = Vec::new();
    for (k, &((_, b), p)) in merged.iter().enumerate() {
        let from = if k == 0 { 0 } else { (centre(merged[k - 1].0.1) + centre(merged[k].0.0)) / 2 };
        let to = if k + 1 == merged.len() { t_n } else { (centre(b) + centre(merged[k + 1].0.0)) / 2 };
        out.push((from, to, p));
    }
    out
}

/// Beat times at a fixed pulse period (seconds), placed on the onsets by [`dp_beats`]: the
/// eighth-note grid of a bar counted in eighths.
pub fn pulse_grid(flux: &[f32], hop: f64, t0: f64, period_s: f64) -> Vec<f64> {
    let t_n = flux.len();
    if t_n < 50 || period_s <= 0.0 {
        return vec![];
    }
    let o = onset_envelope(flux, hop);
    let period = period_s / hop;
    let idx = dp_beats(&o, period);
    let mut beats: Vec<f64> = idx.iter().map(|&i| t0 + i as f64 * hop).collect();
    while !beats.is_empty() && beats[0] - period_s > -period_s * 0.5 {
        beats.insert(0, beats[0] - period_s);
    }
    let last_t = t0 + t_n as f64 * hop;
    while !beats.is_empty() && beats[beats.len() - 1] + period_s < last_t + period_s {
        let b = beats[beats.len() - 1] + period_s;
        beats.push(b);
    }
    beats.iter().map(|b| fixed(*b, 4)).collect()
}

/// The onset envelope the trackers work on: flux minus its local mean, rectified, unit RMS.
fn onset_envelope(flux: &[f32], hop: f64) -> Vec<f64> {
    let t_n = flux.len();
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
    o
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
    BeatGrid { bpm, beats, downbeat: first % grid.beats_per_bar.max(1), ..grid.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A steady drum pulse at 138 BPM under a line full of strong off-beat notes.
    #[test]
    fn the_click_keeps_time_under_a_syncopated_line() {
        let hop = 256.0 / 44100.0;
        let (mut flux, mut low) = (vec![0.02f32; (40.0 / hop) as usize], vec![0.01f32; (40.0 / hop) as usize]);
        let ibi = 60.0 / 138.0;
        let hit = |x: &mut [f32], t: f64, a: f32| {
            if let Some(v) = x.get_mut(jround(t / hop) as usize) {
                *v += a;
            }
        };
        for k in 0..92 {
            hit(&mut flux, 0.2 + ibi * k as f64, 1.0);
            hit(&mut low, 0.2 + ibi * k as f64, 1.0);
            // the solo pushes and drags around the beat, louder than the drums at times
            if k % 3 != 0 {
                hit(&mut flux, 0.2 + ibi * (k as f64 + [0.18, 0.75, 0.86, 0.31][k % 4]), 1.5);
            }
        }
        let grid = track_beats(&flux, &flux, hop, 0.0, None);
        let p = steady_pulse(&flux, &low, hop, 0.0, &grid).expect("a steady song has a pulse");
        assert!((p.bpm - 138.0).abs() < 1.0, "{}", p.bpm);
        for w in p.beats.windows(2) {
            assert!(((w[1] - w[0]) / ibi - 1.0).abs() < 0.04, "{w:?}");
        }
        let off = p.beats.iter().filter(|&&t| (((t - 0.2) / ibi + 0.5).rem_euclid(1.0) - 0.5).abs() > 0.1).count();
        assert_eq!(off, 0, "on the drums, not between them");
    }
}

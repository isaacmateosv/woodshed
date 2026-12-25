//! Strum attacks from a full mix. Candidates come from the mid-band spectral flux (sharp timing);
//! each is then checked for tonal evidence: a strum lights up new partials (sharp spectral peaks)
//! while a hi-hat, snare or kick lifts every frequency alike. Candidates outside any chord drop.

use crate::dsp::{RealFft, hann};
use crate::js::{cmp_f64, fixed, jround};
use crate::notes::pick_onsets;
use crate::types::{Chord, ChordQuality, StrumHit};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub t: f64,
    pub v: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoredCandidate {
    pub t: f64,
    pub v: f64,
    pub tonal: f64,
    pub ratio: f64,
}

/// Attack candidates from a mid-band flux envelope: one per strum sweep (merged within 70 ms).
pub fn strum_candidates(flux_mid: &[f32], hop: f64, t0: f64) -> Vec<Candidate> {
    let on = pick_onsets(flux_mid, hop, 1.8);
    let mut merged: Vec<Candidate> = Vec::new();
    for (t, &v) in on.iter().enumerate() {
        if v <= 0.0 {
            continue;
        }
        let r = Candidate { t: t0 + t as f64 * hop, v: v as f64 };
        match merged.last_mut() {
            Some(last) if r.t - last.t < 0.07 => {
                if r.v > last.v {
                    last.v = r.v;
                    last.t = r.t;
                }
            }
            _ => merged.push(r),
        }
    }
    merged
}

/// Tonal evidence for each candidate: how much more the new partials rise than the noise floor.
pub fn score_strums(x: &[f32], sr: f64, chords: &[Chord], cands: &[Candidate]) -> Vec<ScoredCandidate> {
    const N: usize = 2048;
    let mut fft = RealFft::new(N);
    let win = hann(N);
    let mut buf = vec![0.0f64; N];
    let mut mag = vec![0.0f64; N / 2 + 1];
    let k0 = ((300.0 * N as f64) / sr).ceil() as usize;
    let k1 = (N / 2 - 1).min(((4000.0 * N as f64) / sr).floor() as usize);
    let kk = k1 - k0 + 1;
    let played: Vec<&Chord> = chords.iter().filter(|c| c.q != ChordQuality::N).collect();
    let chord_at = |time: f64| -> Option<&Chord> {
        let (mut lo, mut hi, mut j) = (0i64, played.len() as i64 - 1, -1i64);
        while lo <= hi {
            let m = (lo + hi) >> 1;
            if played[m as usize].t - 0.02 <= time {
                j = m;
                lo = m + 1;
            } else {
                hi = m - 1;
            }
        }
        if j < 0 {
            return None;
        }
        let c = played[j as usize];
        if time < c.t + c.d { Some(c) } else { None }
    };
    let mut spec = |center: f64, out: &mut [f64]| {
        let s0 = jround(center * sr) as i64 - N as i64 / 2;
        for i in 0..N {
            let j = s0 + i as i64;
            buf[i] = if j >= 0 && (j as usize) < x.len() { x[j as usize] as f64 * win[i] } else { 0.0 };
        }
        fft.magnitude(&buf, &mut mag);
        for k in 0..kk {
            out[k] = (100.0 * mag[k + k0]).ln_1p();
        }
    };
    let mut before = vec![0.0f64; kk];
    let mut after = vec![0.0f64; kk];
    let half = N as f64 / 2.0 / sr;
    let mut is_peak = vec![false; kk];
    cands
        .iter()
        .map(|c| {
            if chord_at(c.t + 0.06).or_else(|| chord_at(c.t)).is_none() {
                return ScoredCandidate { t: c.t, v: c.v, tonal: 0.0, ratio: 0.0 };
            }
            spec(c.t - half - 0.004, &mut before);
            spec(c.t + half + 0.012, &mut after);
            // the rise on the after-spectrum's prominent peaks (new partials) against the rise in
            // the valleys between them
            let (mut s_p, mut n_p, mut s_v, mut n_v) = (0.0f64, 0usize, 0.0f64, 0usize);
            is_peak.iter_mut().for_each(|v| *v = false);
            for k in 3..kk - 3 {
                let a = after[k];
                if a < after[k - 1] || a < after[k + 1] {
                    continue;
                }
                let lo = after[k - 3..=k + 3].iter().fold(f64::INFINITY, |m, v| m.min(*v));
                if a - lo > 1.0 {
                    is_peak[k] = true;
                }
            }
            for k in 3..kk - 3 {
                let d = (after[k] - before[k]).max(0.0);
                if is_peak[k] {
                    s_p += d;
                    n_p += 1;
                } else if !is_peak[k - 1] && !is_peak[k + 1] {
                    s_v += d;
                    n_v += 1;
                }
            }
            let pv = s_p / n_p.max(1) as f64;
            let vv = s_v / n_v.max(1) as f64;
            ScoredCandidate { t: c.t, v: c.v, tonal: pv - vv, ratio: pv / (vv + 0.02) }
        })
        .collect()
}

/// On a lone ringing chord the usual flux reference can be the noise floor.
/// Look for an actual increase in high-frequency energy, but only gate sparse
/// recordings where nearly all candidates lack a fresh attack.
fn gate_resonance(x: &[f32], sr: f64, hits: &mut Vec<&ScoredCandidate>) {
    if hits.len() < 8 {
        return;
    }
    let power = |a: usize, b: usize| {
        let v = &x[a..b];
        v.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64
    };
    let attacks: Vec<_> = hits
        .iter()
        .map(|h| {
            let at = ((h.t * sr) as usize).min(x.len());
            let before = power(at.saturating_sub((0.07 * sr) as usize), at);
            let after = power(at, (at + (0.12 * sr) as usize).min(x.len()));
            (after, after > 1.6 * before)
        })
        .collect();
    if attacks.iter().filter(|a| a.1).count() * 5 > hits.len() {
        return;
    }
    let mut levels: Vec<_> = attacks.iter().map(|a| a.0).collect();
    levels.sort_by(f64::total_cmp);
    let peak = levels[levels.len() - 1];
    if peak < 32.0 * levels[levels.len() / 2] {
        return;
    }
    // Allow a much softer second stroke, down to 1/100 of the peak power.
    let mut it = attacks.into_iter();
    hits.retain(|_| {
        let (level, rising) = it.next().unwrap();
        rising && level >= 0.01 * peak
    });
}

/// Strums: candidates with tonal evidence, strength relative to the track's strong attacks.
pub fn detect_strums(x: &[f32], sr: f64, chords: &[Chord], cands: &[Candidate]) -> Vec<StrumHit> {
    let scored = score_strums(x, sr, chords, cands);
    let mut tonals: Vec<f64> = scored.iter().map(|s| s.tonal).filter(|v| *v > 0.0).collect();
    tonals.sort_by(cmp_f64);
    let tref = if tonals.is_empty() { 1.0 } else { tonals[(tonals.len() as f64 * 0.9).floor() as usize] };
    let mut kept: Vec<&ScoredCandidate> = scored.iter().filter(|s| s.tonal >= 0.25 * tref).collect();
    gate_resonance(x, sr, &mut kept);
    let strength = |s: &ScoredCandidate| s.v * (s.tonal / (0.5 * tref)).min(1.0);
    let mut vals: Vec<f64> = kept.iter().map(|s| strength(s)).collect();
    vals.sort_by(cmp_f64);
    let reference = if vals.is_empty() { 1.0 } else { vals[(vals.len() as f64 * 0.9).floor() as usize] };
    let reference = if reference == 0.0 { 1.0 } else { reference };
    kept.iter().map(|s| StrumHit { t: fixed(s.t, 3), a: fixed((strength(s) / reference).min(1.0), 2) }).collect()
}

#[test]
fn a_long_resonance_does_not_strum_itself_or_mask_a_quieter_stroke() {
    let candidates: Vec<_> = (1..=12).map(|i| ScoredCandidate { t: i as f64 / 4.0, v: 1.0, tonal: 1.0, ratio: 1.0 }).collect();
    let mut hits: Vec<_> = candidates.iter().collect();
    let mut samples = vec![0.0; 3500];
    for (start, level) in [(500, 1.0), (2000, 0.15)] {
        for (i, v) in samples[start..start + 100].iter_mut().enumerate() {
            *v = if i % 2 == 0 { level } else { -level };
        }
    }
    gate_resonance(&samples, 1000.0, &mut hits);
    assert_eq!(hits.iter().map(|h| h.t).collect::<Vec<_>>(), [0.5, 2.0]);
}

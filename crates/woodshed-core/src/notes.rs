//! Contour -> notes. Turns a frame-level pitch contour into musically meaningful notes, keeping
//! what happens inside a note (bends, releases, vibrato, slides, dives, tremolo) as attributes,
//! the way a guitarist thinks about it ("fret 15, bend a whole step, release").
//!
//! Abrupt pitch steps (hammer-ons, pull-offs, taps, new picked notes) make the contour jump, so it
//! is first cut into continuous pieces at jumps and gaps. Inside a piece every change is
//! continuous (a bend, release, slide, whammy move or vibrato) and is read from a low-passed copy
//! of the contour so vibrato does not fragment the note.

use std::collections::HashMap;

use crate::js::{cmp_f64, fixed, jround};
use crate::types::{Articulation, CONTOUR_STEP, Note, SlideIn, SlideOut, VibKind, Vibrato};

pub struct ContourInput<'a> {
    /// MIDI float per frame (NaN unvoiced), not tuning-corrected
    pub midi: &'a [f64],
    /// lead harmonic energy, dB
    pub energy: &'a [f32],
    /// energy of the upper harmonics, dB (a pick resets them)
    pub bright: Option<&'a [f32]>,
    pub strength: &'a [f32],
    /// onset strength
    pub flux: &'a [f32],
    /// seconds per frame
    pub hop: f64,
    /// time of frame 0's centre
    pub t0: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evidence {
    /// flux peak at the note start (MAD units)
    pub os: f64,
    /// lead-energy rise (dB)
    pub rise: f64,
}

pub struct Segmented {
    pub notes: Vec<Note>,
    pub tuning_cents: f64,
    pub corrected: Vec<f64>,
    pub evidence: HashMap<String, Evidence>,
}

#[derive(Debug, Clone, Copy)]
pub struct SegmentOptions {
    /// shortest note kept (s)
    pub min_note: f64,
    /// semitones per frame that counts as an abrupt step
    pub jump: f64,
    /// lead-energy rise (dB) that marks a fresh attack
    pub pick_db: f64,
    /// semitones/s below which the smoothed contour counts as resting
    pub stable_slope: f64,
}

pub const DEFAULT_SEGMENT_OPTIONS: SegmentOptions = SegmentOptions { min_note: 0.035, jump: 0.35, pick_db: 4.0, stable_slope: 4.0 };

#[inline]
fn is_num(v: f64) -> bool {
    !v.is_nan()
}

/// Quantile by rounded index of a sorted copy (NaN for an empty input).
pub(crate) fn quant(arr: &[f64], q: f64) -> f64 {
    if arr.is_empty() {
        return f64::NAN;
    }
    let mut s = arr.to_vec();
    s.sort_by(cmp_f64);
    let i = (jround(q * (s.len() as f64 - 1.0)).max(0.0) as usize).min(s.len() - 1);
    s[i]
}

/// Weighted circular mean of fractional semitone deviations over stable frames (semitones).
pub fn estimate_tuning(midi: &[f64], strength: &[f32]) -> f64 {
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    if midi.len() >= 7 {
        for t in 3..midi.len() - 3 {
            let (a, b, c) = (midi[t - 3], midi[t], midi[t + 3]);
            if !is_num(a) || !is_num(b) || !is_num(c) {
                continue;
            }
            if (c - a).abs() > 0.08 || (b - (a + c) / 2.0).abs() > 0.05 {
                continue;
            }
            let w = (strength[t] as f64).min(2.0);
            let ang = 2.0 * std::f64::consts::PI * b;
            sx += w * ang.cos();
            sy += w * ang.sin();
        }
    }
    if sx == 0.0 && sy == 0.0 {
        return 0.0;
    }
    sy.atan2(sx) / (2.0 * std::f64::consts::PI)
}

/// Onset peaks: flux above an adaptive (median + k·MAD) threshold, local max within ±30 ms.
pub fn pick_onsets(flux: &[f32], hop: f64, k: f64) -> Vec<f32> {
    let t_n = flux.len() as i64;
    let half = jround(0.15 / hop) as i64;
    let w = jround(0.03 / hop) as i64;
    let mut out = vec![0f32; flux.len()];
    let mut win: Vec<f64> = Vec::new();
    for t in 0..t_n {
        let ft = flux[t as usize];
        let mut is_max = true;
        for j in (t - w).max(0)..=(t + w).min(t_n - 1) {
            if flux[j as usize] > ft {
                is_max = false;
                break;
            }
        }
        if !is_max || ft <= 0.0 {
            continue;
        }
        win.clear();
        let mut j = (t - half).max(0);
        while j < t_n.min(t + half + 1) {
            win.push(flux[j as usize] as f64);
            j += 2;
        }
        win.sort_by(cmp_f64);
        let med = win[win.len() >> 1];
        let mut dev: Vec<f64> = win.iter().map(|v| (v - med).abs()).collect();
        dev.sort_by(cmp_f64);
        let mad = dev[dev.len() >> 1] + 1e-6;
        if ft as f64 > med + k * mad {
            out[t as usize] = ((ft as f64 - med) / mad) as f32;
        }
    }
    out
}

fn moving_average(m: &[f64], a: usize, b: usize, half: usize) -> Vec<f64> {
    let n = b - a;
    let mut pre = vec![0.0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + m[a + i];
    }
    (0..n)
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = n.min(i + half + 1);
            (pre[hi] - pre[lo]) / (hi - lo) as f64
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Plateau {
    a: usize,
    b: usize,
    level: f64,
    base: i32,
    vib: bool,
}

/// Vibrato-proof smoothing: where the contour oscillates (3–11 Hz, at least 1.5 cycles, under
/// ±1.2 semitones), re-smooth with a window of exactly one vibrato period.
fn de_vibrato(m: &[f64], a: usize, b: usize, lp: Vec<f64>, hop: f64) -> Vec<f64> {
    let n = b - a;
    let mut cross: Vec<usize> = Vec::new();
    let mut sign = 0i32;
    for i in 0..n {
        let d = m[a + i] - lp[i];
        let sg = if d > 0.05 {
            1
        } else if d < -0.05 {
            -1
        } else {
            0
        };
        if sg != 0 && sg != sign {
            if sign != 0 {
                cross.push(i);
            }
            sign = sg;
        }
    }
    let mut out = lp.clone();
    let mut r0 = 0usize;
    for k in 1..=cross.len() {
        let gap = if k < cross.len() { (cross[k] - cross[k - 1]) as f64 * hop } else { 0.0 };
        if k < cross.len() && (0.045..=0.17).contains(&gap) {
            continue;
        }
        let halves = (k - 1) as i64 - r0 as i64;
        if halves >= 3 {
            let period = (2.0 * (cross[k - 1] - cross[r0]) as f64) / halves as f64;
            let half = (jround(period / 2.0) as usize).max(2);
            let i0 = cross[r0].saturating_sub(half);
            let i1 = n.min(cross[k - 1] + half);
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in i0..i1 {
                let d = m[a + i] - lp[i];
                lo = lo.min(d);
                hi = hi.max(d);
            }
            if hi - lo <= 2.4 {
                let ma = moving_average(m, a, b, half);
                out[i0..i1].copy_from_slice(&ma[i0..i1]);
            }
        }
        r0 = k;
    }
    out
}

fn vibrato_of(m: &[f64], lp: &[f64], a: usize, b: usize, off: usize, hop: f64) -> Option<Vibrato> {
    let n = b - a;
    if (n as f64) * hop < 0.16 {
        return None;
    }
    let d: Vec<f64> = (a..b).map(|t| m[t] - lp[t - off]).collect();
    let (mut sign, mut cross, mut first, mut last) = (0i32, 0i32, -1i64, -1i64);
    for (i, v) in d.iter().enumerate() {
        let sg = if *v > 0.04 {
            1
        } else if *v < -0.04 {
            -1
        } else {
            0
        };
        if sg != 0 && sg != sign {
            if sign != 0 {
                cross += 1;
                if first < 0 {
                    first = i as i64;
                }
                last = i as i64;
            }
            sign = sg;
        }
    }
    if cross < 3 {
        return None;
    }
    let span = (last - first) as f64 * hop;
    let rate = if span > 0.0 { (cross - 1) as f64 / 2.0 / span } else { 0.0 };
    let ss: f64 = d.iter().map(|v| v * v).sum();
    let depth = 2.0 * std::f64::consts::SQRT_2 * (ss / d.len() as f64).sqrt();
    if !(3.0..=11.0).contains(&rate) || depth < 0.2 {
        return None;
    }
    Some(Vibrato { rate: fixed(rate, 1), depth: fixed(depth, 2), kind: VibKind::Finger })
}

/// Resting points of a piece: frames where the low-passed contour moves slower than
/// `stable_slope`, grouped while they stay within ±0.45 semitone.
fn plateaus_of(m: &[f64], lp: &[f64], a: usize, b: usize, hop: f64, min_len: usize, stable_slope: f64) -> Vec<Plateau> {
    let n = b - a;
    let k = 3usize;
    let mut out = Vec::new();
    let stable: Vec<bool> = (0..n)
        .map(|i| {
            let i0 = i.saturating_sub(k);
            let i1 = (n - 1).min(i + k);
            let slope = if i1 > i0 { (lp[i1] - lp[i0]).abs() / ((i1 - i0) as f64 * hop) } else { 0.0 };
            slope < stable_slope
        })
        .collect();
    let mut i = 0usize;
    while i < n {
        if !stable[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut vals: Vec<f64> = Vec::new();
        let mut reference = lp[i];
        while j < n && stable[j] && (lp[j] - reference).abs() <= 0.45 {
            vals.push(lp[j]);
            if vals.len() == 8 {
                reference = quant(&vals, 0.5);
            }
            j += 1;
        }
        if j - i >= min_len {
            let raw: Vec<f64> = (a + i..a + j).map(|t| m[t]).collect();
            let center = quant(&vals, 0.5);
            let lo = quant(&raw, 0.1);
            let spread = quant(&raw, 0.9) - lo;
            let mut base = jround(center) as i32;
            let mut vib = false;
            if spread > 0.35 {
                vib = true;
                // finger vibrato only pushes up from the fretted pitch; a bar swings around it
                let err_c = (center - jround(center)).abs();
                let err_lo = (lo - jround(lo)).abs();
                base = if err_lo + 0.05 < err_c { jround(lo) as i32 } else { jround(center) as i32 };
            }
            out.push(Plateau { a: a + i, b: a + j, level: center, base, vib });
        }
        i = if j > i { j } else { i + 1 };
    }
    out
}

fn contour(m: &[f64], a: usize, b: usize, p: i32, hop: f64) -> Vec<f64> {
    let step = (jround(CONTOUR_STEP / hop) as usize).max(1);
    let mut c = Vec::new();
    let mut j = a;
    while j < b {
        c.push(if is_num(m[j]) { fixed(m[j] - p as f64, 2) } else { 0.0 });
        j += step;
    }
    c
}

pub fn segment(input: &ContourInput, opt: &SegmentOptions) -> Segmented {
    let (hop, t0, energy) = (input.hop, input.t0, input.energy);
    let t_n = input.midi.len();
    let tuning = estimate_tuning(input.midi, input.strength);
    let mut m: Vec<f64> = input.midi.iter().map(|v| v - tuning).collect();

    // close 1-2 frame holes inside a continuous line
    if t_n >= 3 {
        for t in 1..t_n - 2 {
            if !is_num(m[t]) && is_num(m[t - 1]) {
                let nxt = if is_num(m[t + 1]) {
                    t + 1
                } else if is_num(m[t + 2]) {
                    t + 2
                } else {
                    0
                };
                if nxt > 0 && (m[nxt] - m[t - 1]).abs() < 0.3 {
                    let (a, z) = (m[t - 1], m[nxt]);
                    for j in t..nxt {
                        m[j] = a + ((z - a) * (j - t + 1) as f64) / (nxt - t + 1) as f64;
                    }
                }
            }
        }
    }
    let min_frames = (jround(opt.min_note / hop) as usize).max(3);
    let onsets = pick_onsets(input.flux, hop, 2.2);
    let time = |i: usize| t0 + i as f64 * hop;

    let ev: Vec<f64> = (0..t_n).filter(|&t| is_num(m[t])).map(|t| energy[t] as f64).collect();
    let e_ref = if ev.is_empty() { 0.0 } else { quant(&ev, 0.95) };
    let r = |x: f64| jround(x) as usize;

    let onset_near = |f: usize| -> f64 {
        let w = 4usize;
        let mut best = 0.0f64;
        for j in f.saturating_sub(w)..=(t_n - 1).min(f + w) {
            if onsets[j] as f64 > best {
                best = onsets[j] as f64;
            }
        }
        best
    };
    let rise_of = |e: &[f32], f: usize| -> f64 {
        let (mut pk, mut mn) = (-200.0f64, 200.0f64);
        for j in f..t_n.min(f + r(0.03 / hop)) {
            pk = pk.max(e[j] as f64);
        }
        for j in f.saturating_sub(r(0.025 / hop))..f {
            mn = mn.min(e[j] as f64);
        }
        if mn == 200.0 { 12.0 } else { pk - mn }
    };
    let attack_rise = |f: usize| rise_of(energy, f);
    // re-picking a ringing string: the pick stops it for a moment (a dip), then it rings again
    let repick_rise = |f: usize| -> f64 {
        let (mut pk, mut mn) = (-200.0f64, 200.0f64);
        for j in f..t_n.min(f + r(0.04 / hop)) {
            pk = pk.max(energy[j] as f64);
        }
        for j in f.saturating_sub(r(0.025 / hop))..t_n.min(f + r(0.02 / hop)) {
            mn = mn.min(energy[j] as f64);
        }
        pk - mn
    };
    // a pick (not a drum hit) re-excites the upper harmonics of the note that is already ringing
    let bright_rise = |f: usize| match input.bright {
        Some(b) => rise_of(b, f),
        None => 0.0,
    };

    // ---- pieces: continuous runs between gaps and abrupt steps
    struct Piece {
        a: usize,
        b: usize,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let low_start = |m: &[f64], t: usize, e: usize| -> f64 {
        let v: Vec<f64> = (t..e.min(t + r(0.08 / hop))).map(|j| m[j]).collect();
        quant(&v, 0.1)
    };
    {
        let mut t = 0usize;
        while t < t_n {
            if !is_num(m[t]) {
                t += 1;
                continue;
            }
            let mut e = t + 1;
            loop {
                while e < t_n && is_num(m[e]) && (m[e] - m[e - 1]).abs() < opt.jump {
                    e += 1;
                }
                // a fast bend release drops abruptly, but back onto the fretted pitch: same note
                if e < t_n && is_num(m[e]) && m[e] < m[e - 1] && (e - t) as f64 > jround(0.08 / hop) {
                    let base = low_start(&m, t, e);
                    let up = m[e - 1] - base;
                    if (0.9..=3.4).contains(&up) && (m[e] - base).abs() <= 0.6 {
                        e += 1;
                        continue;
                    }
                }
                break;
            }
            pieces.push(Piece { a: t, b: e });
            t = e;
        }
    }

    let mut nid = 0usize;
    let mut notes: Vec<Note> = Vec::new();
    let mut evidence: HashMap<String, Evidence> = HashMap::new();
    let mut make = |s: usize, e: usize, p: i32, art: Articulation, evidence: &mut HashMap<String, Evidence>| -> Note {
        let mut pk = -200.0f64;
        for j in s..e.min(s + r(0.05 / hop)) {
            pk = pk.max(energy[j] as f64);
        }
        let mut cf = 0.0f64;
        for j in s..e {
            cf += (input.strength[j] as f64).min(1.0);
        }
        let id = format!("n{nid}");
        nid += 1;
        evidence.insert(id.clone(), Evidence { os: fixed(onset_near(s), 1), rise: fixed(attack_rise(s), 1) });
        let mut n = Note::new(id, time(s), (e - s) as f64 * hop, p);
        n.vel = fixed(10f64.powf((pk - e_ref) / 40.0).clamp(0.05, 1.0), 2);
        n.conf = fixed(cf / (e - s).max(1) as f64, 2);
        n.art = art;
        n
    };
    // provisional: attached to the previous note -> legato; refine_articulation decides
    let start_art = |notes: &[Note], a: usize| -> Articulation {
        match notes.last() {
            None => Articulation::Pick,
            Some(prev) => {
                let gap = time(a) - (prev.t + prev.d);
                if gap > 0.05 { Articulation::Pick } else { Articulation::Legato }
            }
        }
    };

    for pc in &pieces {
        let len = pc.b - pc.a;
        if len < min_frames {
            // tiny fragment: keep only if it bridges a fast legato run (handled by merge below)
            if len >= 3 {
                let raw: Vec<f64> = (pc.a..pc.b).map(|t| m[t]).collect();
                let art = start_art(&notes, pc.a);
                let mut n = make(pc.a, pc.b, jround(quant(&raw, 0.5)) as i32, art, &mut evidence);
                n.conf *= 0.5;
                notes.push(n);
            }
            continue;
        }
        let half = (r(0.06 / hop)).max(2);
        let lp = de_vibrato(&m, pc.a, pc.b, moving_average(&m, pc.a, pc.b, half), hop);
        let pls = plateaus_of(&m, &lp, pc.a, pc.b, hop, r(0.03 / hop).max(4), opt.stable_slope);
        let art0 = start_art(&notes, pc.a);

        if pls.is_empty() {
            // a pure glide: dive bomb, fall-off, or a slide with no resting point
            let (s_p, e_p) = (lp[0], lp[len - 1]);
            let mut n = make(pc.a, pc.b, jround(s_p) as i32, art0, &mut evidence);
            if s_p - e_p > 4.0 && len as f64 * hop > 0.2 {
                n.dive = Some(fixed(s_p - e_p, 1));
            } else if s_p - e_p > 0.8 {
                n.slide_out = Some(SlideOut::Down);
            } else if e_p - s_p > 0.8 {
                n.p = jround(e_p) as i32;
                n.slide_in = Some(SlideIn::Below);
            }
            n.cont = Some(contour(&m, pc.a, pc.b, n.p, hop));
            notes.push(n);
            continue;
        }

        let mut cur = make(pc.a, pls[0].b, pls[0].base, art0, &mut evidence);
        let mut cur_start = pc.a;
        let mut base = pls[0].base;
        let mut bent = 0.0f64;
        // entry glide before the first resting point
        let lead = pls[0].a - pc.a;
        if lead as f64 * hop > 0.035 {
            let s_p = lp[0];
            if s_p < base as f64 - 0.7 {
                let amt = base - jround(s_p) as i32;
                if amt <= 3 && art0 == Articulation::Pick {
                    cur.p = base - amt;
                    cur.bend = Some(amt as f64);
                    bent = amt as f64;
                    base = cur.p;
                } else {
                    cur.slide_in = Some(SlideIn::Below);
                }
            } else if s_p > base as f64 + 0.7 {
                cur.slide_in = Some(SlideIn::Above);
            }
        }
        let mut vibs: Vec<(usize, usize)> = Vec::new();
        if pls[0].vib {
            vibs.push((pls[0].a, pls[0].b));
        }

        for k in 1..pls.len() {
            let (pa, pb) = (pls[k - 1], pls[k]);
            let from_base = pb.level - base as f64;
            let step = pb.level - pa.level;
            if pb.vib {
                vibs.push((pb.a, pb.b));
            }
            if step.abs() < 0.5 {
                continue; // same resting pitch, keep going
            }
            // glide time over the middle 60% of the move, on the raw contour
            let lo20 = pa.level + 0.2 * step;
            let hi80 = pa.level + 0.8 * step;
            let past = |v: f64, x: f64| if step > 0.0 { v >= x } else { v <= x };
            let mut g1 = pb.a;
            for f in pa.a.max(pa.b.saturating_sub(1))..pb.b {
                if past(m[f], hi80) {
                    g1 = f;
                    break;
                }
            }
            let mut g0 = g1;
            while g0 > pa.a && past(m[g0 - 1], lo20) {
                g0 -= 1;
            }
            let glide_sec = (g1 as f64 - g0 as f64 + 1.0).max(1.0) * hop / 0.6;
            // whammy / slow moves of more than 4 semitones stay one gesture
            if step.abs() > 4.0 && glide_sec > 0.2 {
                if step < 0.0 {
                    cur.dive = Some(fixed(cur.dive.unwrap_or(0.0).max(base as f64 + bent - pb.level), 1));
                }
                continue;
            }
            let quick_slide = bent == 0.0 && glide_sec < 0.095 && step.abs() >= 1.5;
            if from_base > 0.55 && from_base <= 3.3 && !quick_slide {
                bent = jround(from_base * 2.0) / 2.0;
                cur.bend = Some(cur.bend.unwrap_or(0.0).max(bent));
                continue;
            }
            if bent > 0.0 && from_base.abs() < 0.5 {
                cur.release = true;
                bent = 0.0;
                continue;
            }
            if bent == 0.0
                && k == 1
                && (-3.3..-0.55).contains(&step)
                && art0 == Articulation::Pick
                && (pa.b - pa.a) as f64 * hop < 0.3
                && cur.slide_in.is_none()
            {
                cur.p = pb.base;
                cur.prebend = true;
                cur.release = true;
                cur.bend = Some(jround((pa.level - pb.base as f64) * 2.0) / 2.0);
                base = cur.p;
                bent = 0.0;
                continue;
            }
            // Keep the whole glide on the destination note. Its contour drives both the
            // string and the fingertip, so splitting halfway through would lose the attack.
            let split = g0.saturating_sub((g1 - g0 + 1).div_ceil(3)).clamp(pa.b, pb.a);
            cur.d = (split - cur_start) as f64 * hop;
            cur.cont = Some(contour(&m, cur_start, split, cur.p, hop));
            notes.push(cur);
            cur = make(split, pb.b, pb.base, Articulation::Slide, &mut evidence);
            cur_start = split;
            base = pb.base;
            bent = 0.0;
        }
        // exit glide after the last resting point
        let last = pls[pls.len() - 1];
        let tail = pc.b - last.b;
        if tail as f64 * hop > 0.04 {
            let e_p = lp[len - 1];
            let drop = last.level - e_p;
            if drop > 4.0 && tail as f64 * hop > 0.2 {
                cur.dive = Some(fixed(cur.dive.unwrap_or(0.0).max(drop), 1));
            } else if drop > 0.9 {
                if bent > 0.0 && (e_p - base as f64).abs() < 0.6 {
                    cur.release = true;
                } else {
                    cur.slide_out = Some(SlideOut::Down);
                }
            } else if drop < -0.9 {
                // rising at the very end: a bend (slow, at most ~3 semitones) or a slide off upward
                let rise = -drop;
                let hi80 = last.level + 0.8 * rise;
                let lo20 = last.level + 0.2 * rise;
                let mut g1 = pc.b - 1;
                for f in last.b.saturating_sub(1)..pc.b {
                    if m[f] >= hi80 {
                        g1 = f;
                        break;
                    }
                }
                let mut g0 = g1;
                while g0 > last.a && m[g0 - 1] >= lo20 {
                    g0 -= 1;
                }
                let glide_sec = (g1 as f64 - g0 as f64 + 1.0).max(1.0) * hop / 0.6;
                if rise <= 3.3 && glide_sec >= 0.07 && bent == 0.0 {
                    cur.bend = Some(cur.bend.unwrap_or(0.0).max(jround(rise * 2.0) / 2.0));
                } else {
                    cur.slide_out = Some(SlideOut::Up);
                }
            }
        }
        cur.d = (pc.b - cur_start) as f64 * hop;
        cur.cont = Some(contour(&m, cur_start, pc.b, cur.p, hop));
        notes.push(cur);
        // vibrato on the resting points, assigned to the note that owns them
        for &(va, vb) in &vibs {
            let tv = time(va);
            let Some(oi) = (0..notes.len()).rev().find(|&i| tv >= notes[i].t - 1e-6 && tv < notes[i].t + notes[i].d) else {
                continue;
            };
            if notes[oi].vib.is_some() {
                continue;
            }
            let v = vibrato_of(&m, &lp, va, vb, pc.a, hop);
            let owner = &mut notes[oi];
            if v.is_none() && owner.bent().is_none() && owner.d >= 0.2 && (vb - va) as f64 * hop >= 0.15 {
                // one wide, held wiggle (a quick bend and release) rather than a sustained vibrato
                let ex: Vec<f64> = (va..vb).map(|j| m[j] - owner.p as f64).collect();
                let peak = quant(&ex, 0.95);
                let end_v = ex[ex.len() - 1];
                let held = ex.iter().filter(|x| **x >= peak - 0.35).count() as f64 * hop;
                if (0.7..=3.3).contains(&peak) && held >= 0.06 {
                    owner.bend = Some(jround(peak * 2.0) / 2.0);
                    if end_v < peak - 0.5 {
                        owner.release = true;
                    }
                }
            }
            if let Some(mut v) = v {
                let held_bend = match owner.bent() {
                    Some(b) if !owner.release => b,
                    _ => 0.0,
                };
                let seg: Vec<f64> = (va..vb).map(|j| m[j] - owner.p as f64 - held_bend).collect();
                v.kind = if quant(&seg, 0.08) < -0.2 { VibKind::Bar } else { VibKind::Finger };
                owner.vib = Some(v);
            }
        }
    }

    // ---- merge fragments: very short notes glued between same-pitch neighbours
    let mut merged: Vec<Note> = Vec::new();
    for n in notes {
        if let Some(prev) = merged.last_mut() {
            let prev_dive = prev.dive.filter(|d| *d != 0.0).is_some();
            if n.p == prev.p && n.t - (prev.t + prev.d) < 0.02 && n.art != Articulation::Pick && n.bent().is_none() && !prev_dive {
                prev.d = n.t + n.d - prev.t;
                if let (Some(nc), Some(pc)) = (n.cont.as_ref(), prev.cont.as_mut()) {
                    pc.extend_from_slice(nc);
                }
                if n.vib.is_some() && prev.vib.is_none() {
                    prev.vib = n.vib.clone();
                }
                if n.slide_out.is_some() {
                    prev.slide_out = n.slide_out;
                }
                continue;
            }
        }
        merged.push(n);
    }

    // ---- octave slips: a short note an octave away from both neighbours that agree
    if merged.len() >= 3 {
        for i in 1..merged.len() - 1 {
            let (ap, np, bp, nd) = (merged[i - 1].p, merged[i].p, merged[i + 1].p, merged[i].d);
            // A short octave with a clear attack can be deliberate (string skip, tap).
            // Correct only a continuous, weak excursion, never across a rest.
            let n = &merged[i];
            if nd > 0.2
                || (ap - bp).abs() > 2
                || n.conf >= 0.6
                || n.t - merged[i - 1].end() > 0.035
                || merged[i + 1].t - n.end() > 0.035
                || evidence.get(&n.id).is_some_and(|e| e.os >= 6.0 && e.rise >= opt.pick_db)
            {
                continue;
            }
            for o in [12, -12] {
                if (np - o - ap).abs() <= 2 && (np - o - bp).abs() <= 2 {
                    merged[i].p -= o;
                    merged[i].conf *= 0.7;
                    break;
                }
            }
        }
    }

    // ---- tremolo picking (energy autocorrelation) and repeated picking of one pitch
    let mut out: Vec<Note> = Vec::new();
    for mut n in merged {
        let a = jround((n.t - t0) / hop).max(0.0) as usize;
        let b = jround((n.t + n.d - t0) / hop).max(0.0) as usize;
        if n.d >= 0.3 && n.dive.filter(|d| *d != 0.0).is_none() && b <= t_n && b > a {
            let seg: Vec<f64> = (a..b).map(|j| energy[j] as f64).collect();
            let mean = seg.iter().sum::<f64>() / seg.len() as f64;
            let x: Vec<f64> = seg.iter().map(|v| v - mean).collect();
            let e0: f64 = x.iter().map(|v| v * v).sum();
            let l0 = jround(0.04 / hop) as usize;
            let l1 = jround(0.17 / hop) as usize;
            let mut acv: Vec<f64> = Vec::new();
            for lag in (l0 - 1)..=(l1 + 1) {
                let mut c = 0.0;
                for j in lag..x.len() {
                    c += x[j] * x[j - lag];
                }
                acv.push(c / if e0 != 0.0 { e0 } else { 1.0 });
            }
            // first clear local peak (alternate picking often makes the 2-stroke lag strongest)
            let (mut best, mut best_lag, mut top) = (0.0f64, 0usize, 0.0f64);
            for i in 1..acv.len() - 1 {
                if acv[i] > acv[i - 1] && acv[i] >= acv[i + 1] {
                    top = top.max(acv[i]);
                }
            }
            for i in 1..acv.len() - 1 {
                if acv[i] > acv[i - 1] && acv[i] >= acv[i + 1] && acv[i] >= 0.6 * top {
                    best = acv[i];
                    best_lag = l0 - 1 + i;
                    break;
                }
            }
            // require the energy to actually pulse (>= 3 dB swing) and repeat
            let swing = quant(&seg, 0.9) - quant(&seg, 0.1);
            if best > 0.3 && swing > 3.0 && n.d / (best_lag as f64 * hop) >= 3.0 {
                n.trem = Some(fixed(1.0 / (best_lag as f64 * hop), 1));
                n.art = Articulation::Pick;
            }
        }
        let mut cuts: Vec<usize> = Vec::new();
        if n.trem.is_none() && n.d > 0.15 {
            // only where the pitch still sits on the fretted note (a bend or dive starts a gesture)
            let mut steady = b as i64;
            let gesture = n.bent().is_some() || n.dive.filter(|d| *d != 0.0).is_some() || n.slide_in.is_some();
            if gesture && let Some(cont) = n.cont.as_ref() {
                let k = cont.iter().position(|v| v.abs() > 0.5);
                steady = match k {
                    None => b as i64,
                    Some(_) if n.slide_in.is_some() => a as i64,
                    Some(k) => (b as i64).min(a as i64 + jround((k as f64 * CONTOUR_STEP) / hop) as i64 - 2),
                };
            }
            let hi = steady.min(b as i64 - min_frames as i64);
            let mut j = (a + min_frames) as i64;
            while j < hi {
                let ju = j as usize;
                if ju < t_n {
                    let rise = attack_rise(ju);
                    if onsets[ju] > 6.0
                        && (rise > opt.pick_db + 3.0 || repick_rise(ju) > opt.pick_db + 2.0 || bright_rise(ju) > 9.0)
                        && (cuts.is_empty() || ju - cuts[cuts.len() - 1] >= min_frames * 2)
                    {
                        cuts.push(ju);
                    }
                }
                j += 1;
            }
        }
        if cuts.is_empty() {
            out.push(n);
            continue;
        }
        let mut bounds = vec![a];
        bounds.extend_from_slice(&cuts);
        bounds.push(b);
        for i in 0..bounds.len() - 1 {
            let mut part = n.clone();
            if i > 0 {
                part.id = format!("{}r{}", n.id, i);
            }
            part.t = time(bounds[i]);
            part.d = (bounds[i + 1] - bounds[i]) as f64 * hop;
            part.art = if i == 0 { n.art } else { Articulation::Pick };
            if i > 0 {
                evidence.insert(part.id.clone(), Evidence { os: 99.0, rise: 99.0 });
            }
            if i < bounds.len() - 2 {
                part.slide_out = None;
                part.dive = None;
                part.vib = None;
            }
            if i > 0 {
                part.slide_in = None;
            }
            if let Some(c) = n.cont.as_ref() {
                let s0 = jround((part.t - n.t) / CONTOUR_STEP).max(0.0) as usize;
                let s1 = jround((part.t + part.d - n.t) / CONTOUR_STEP).max(0.0) as usize;
                let e = (s0 + 1).max(s1).min(c.len());
                part.cont = Some(if s0 < e { c[s0..e].to_vec() } else { Vec::new() });
            }
            out.push(part);
        }
    }

    let notes: Vec<Note> = out.into_iter().filter(|n| n.d >= 0.025 && (n.d >= opt.min_note || n.art != Articulation::Pick)).collect();
    Segmented { notes, tuning_cents: jround(tuning * 100.0), corrected: m, evidence }
}

/// Decide articulations with musical context. In high-gain recordings, taps, pull-offs and pick
/// strokes all look percussive, so onset evidence only tips the balance outside fast runs.
pub fn refine_articulation(notes: &mut [Note], evidence: Option<&HashMap<String, Evidence>>) {
    let ev = |n: &Note| evidence.and_then(|e| e.get(&n.id).copied()).unwrap_or(Evidence { os: 0.0, rise: 0.0 });
    let len = notes.len();
    // fast runs: consecutive notes with short inter-onset intervals and no real gaps
    let mut run_id = vec![-1i64; len];
    let mut rid = 0i64;
    for i in 1..len {
        let (a, b) = (&notes[i - 1], &notes[i]);
        let ioi = b.t - a.t;
        let gap = b.t - (a.t + a.d);
        if ioi < 0.17 && gap < 0.045 {
            if run_id[i - 1] < 0 {
                run_id[i - 1] = rid;
                rid += 1;
            }
            run_id[i] = run_id[i - 1];
        }
    }
    for i in 0..len {
        if notes[i].trem.is_some() {
            notes[i].art = Articulation::Pick;
            continue;
        }
        if i == 0 {
            if notes[i].art == Articulation::Legato {
                notes[i].art = Articulation::Pick;
            }
            continue;
        }
        let (pt, pd, pp) = (notes[i - 1].t, notes[i - 1].d, notes[i - 1].p);
        let gap = notes[i].t - (pt + pd);
        if gap > 0.06 && notes[i].art != Articulation::Slide {
            notes[i].art = Articulation::Pick;
            continue;
        }
        if notes[i].art != Articulation::Legato {
            continue;
        }
        let e = ev(&notes[i]);
        let in_run = run_id[i] >= 0 && run_id[i] == run_id[i - 1];
        let picked = if in_run { e.os > 30.0 && e.rise > 9.0 } else { !(e.os < 3.0 && e.rise < 3.0) };
        let np = notes[i].p;
        notes[i].art = if picked || np == pp {
            Articulation::Pick
        } else if np > pp {
            Articulation::Hammer
        } else {
            Articulation::Pull
        };
    }
    // A single wide interval can be a picked string skip. Require a recurring peak or a
    // repeated cell before assigning it to the picking hand.
    let is_peak = |notes: &[Note], i: usize| -> bool {
        if i == 0 || i + 1 >= notes.len() {
            return false;
        }
        let (n, prev, next) = (&notes[i], &notes[i - 1], &notes[i + 1]);
        run_id[i] >= 0
            && run_id[i + 1] == run_id[i]
            && n.art != Articulation::Slide
            && n.bent().is_none()
            && n.d < 0.2
            && n.p > prev.p
            && n.p > next.p
    };
    let mut run_cycles: HashMap<i64, bool> = HashMap::new();
    let mut cycles = |notes: &[Note], r: i64| -> bool {
        if let Some(v) = run_cycles.get(&r) {
            return *v;
        }
        let ps: Vec<i32> = (0..notes.len()).filter(|&i| run_id[i] == r).map(|i| notes[i].p).collect();
        let mut ok = false;
        let mut k = 3usize;
        while k <= 8 && !ok {
            if ps.len() < 2 * k {
                break;
            }
            let mut same = 0usize;
            for i in 0..ps.len() - k {
                if ps[i] == ps[i + k] {
                    same += 1;
                }
            }
            ok = same as f64 >= 0.8 * (ps.len() - k) as f64;
            k += 1;
        }
        run_cycles.insert(r, ok);
        ok
    };
    let drop_within3 = |notes: &[Note], i: usize| -> i32 {
        let mut lowest = notes[i + 1].p;
        let mut j = i + 1;
        while j < notes.len().min(i + 4) && run_id[j] == run_id[i] {
            lowest = lowest.min(notes[j].p);
            j += 1;
        }
        notes[i].p - lowest
    };
    let mut peaks = HashMap::new();
    let mut taps = vec![false; len];
    if len >= 2 {
        for i in 1..len - 1 {
            if is_peak(notes, i) && drop_within3(notes, i) >= 5 {
                *peaks.entry((run_id[i], notes[i].p)).or_insert(0) += 1;
            }
        }
        for i in 1..len - 1 {
            if is_peak(notes, i)
                && let Some(&count) = peaks.get(&(run_id[i], notes[i].p))
            {
                taps[i] = count >= 2 || cycles(notes, run_id[i]);
            }
        }
    }
    // Limit the inference to the pull-off and return within the cell. A tap later in a
    // fast phrase says nothing about how its first notes were attacked.
    for i in 1..len {
        if taps[i] {
            notes[i].art = Articulation::Tap;
            continue;
        }
        if run_id[i] < 0 || !(i.saturating_sub(2)..i).any(|j| taps[j] && run_id[j] == run_id[i]) {
            continue;
        }
        let pp = notes[i - 1].p;
        let n = &mut notes[i];
        if n.art != Articulation::Slide {
            n.art = if n.p > pp {
                Articulation::Hammer
            } else if n.p < pp {
                Articulation::Pull
            } else {
                n.art
            };
        }
    }
}

//! Chord recognition from a full mix, beat by beat.
//!
//! Spectral peaks from two windows (4096 samples for the treble, 8192 for the bass, at 22 kHz)
//! -> a pitch spectrum folded into a treble chroma (G2..C7) and a bass chroma (E1..G3) per frame
//! -> averaged over each beat -> every beat scored against harmonic chord templates plus a bonus
//! when the bass plays the root -> Viterbi over beats with a change penalty, a simplicity prior,
//! a metre pass, a key prior and a song-vocabulary pass -> chord spans.

use crate::dsp::{RealFft, hann};
use crate::js::{cmp_f64, f32s, fixed, jround};
use crate::tempo::pulse_grid;
use crate::types::{BeatGrid, Chord, ChordQuality};

pub struct ChordType {
    pub q: ChordQuality,
    pub tones: &'static [i32],
    pub suffix: &'static str,
    pub prior: f64,
    pub label: &'static str,
}

pub const CHORD_TYPES: [ChordType; 9] = [
    ChordType { q: ChordQuality::Maj, tones: &[0, 4, 7], suffix: "", prior: 0.0, label: "major" },
    ChordType { q: ChordQuality::Min, tones: &[0, 3, 7], suffix: "m", prior: 0.0, label: "minor" },
    ChordType { q: ChordQuality::Five, tones: &[0, 7], suffix: "5", prior: 0.02, label: "power chord" },
    ChordType { q: ChordQuality::Seven, tones: &[0, 4, 7, 10], suffix: "7", prior: 0.035, label: "dominant 7th" },
    ChordType { q: ChordQuality::Min7, tones: &[0, 3, 7, 10], suffix: "m7", prior: 0.035, label: "minor 7th" },
    ChordType { q: ChordQuality::Maj7, tones: &[0, 4, 7, 11], suffix: "maj7", prior: 0.045, label: "major 7th" },
    ChordType { q: ChordQuality::Sus4, tones: &[0, 5, 7], suffix: "sus4", prior: 0.045, label: "suspended 4th" },
    ChordType { q: ChordQuality::Sus2, tones: &[0, 2, 7], suffix: "sus2", prior: 0.05, label: "suspended 2nd" },
    ChordType { q: ChordQuality::Dim, tones: &[0, 3, 6], suffix: "dim", prior: 0.06, label: "diminished" },
];

pub fn chord_type(q: ChordQuality) -> Option<&'static ChordType> {
    CHORD_TYPES.iter().find(|c| c.q == q)
}

pub fn chord_tones(root: i32, q: ChordQuality) -> Vec<i32> {
    chord_type(q).map(|c| c.tones.iter().map(|t| (root + t).rem_euclid(12)).collect()).unwrap_or_default()
}

/// The chord sounding at time t (chords sorted by time); None in gaps and N spans.
pub fn chord_at_time(chords: &[Chord], t: f64) -> Option<&Chord> {
    chord_index_at_time(chords, t).map(|i| &chords[i])
}

/// Index of the chord sounding at time t: chord spans have an identity (two spans of the same
/// chord are different chords to a bass line walking between them).
pub fn chord_index_at_time(chords: &[Chord], t: f64) -> Option<usize> {
    let (mut lo, mut hi, mut j) = (0i64, chords.len() as i64 - 1, -1i64);
    while lo <= hi {
        let m = (lo + hi) >> 1;
        if chords[m as usize].t <= t {
            j = m;
            lo = m + 1;
        } else {
            hi = m - 1;
        }
    }
    if j < 0 {
        return None;
    }
    let c = &chords[j as usize];
    if c.q != ChordQuality::N && t < c.t + c.d { Some(j as usize) } else { None }
}

const HOP: usize = 1024;

pub struct Chroma {
    pub n: usize,
    pub hop: f64,
    pub t0: f64,
    pub tune: f64,
    pub treble: Vec<f32>,
    pub bass: Vec<f32>,
    pub energy: Vec<f32>,
}

fn peaks_of(mag: &[f64], size: usize, sr: f64, lo: f64, hi: f64, out: &mut Vec<(f64, f64)>) {
    out.clear();
    let bin_hz = sr / size as f64;
    let k0 = (((440.0 * 2f64.powf((lo - 69.5) / 12.0)) / bin_hz).floor() as usize).max(2);
    let k1 = (mag.len() - 2).min(((440.0 * 2f64.powf((hi - 68.5) / 12.0)) / bin_hz).ceil() as usize);
    let mut mx = 0.0f64;
    for k in k0..=k1 {
        if mag[k] > mx {
            mx = mag[k];
        }
    }
    let thr = mx * 0.0018; // -55 dB
    for k in k0..=k1 {
        let m = mag[k];
        if m <= thr || m <= mag[k - 1] || m < mag[k + 1] {
            continue;
        }
        let a = (mag[k - 1] + 1e-12).ln();
        let b = (m + 1e-12).ln();
        let c = (mag[k + 1] + 1e-12).ln();
        let den = a - 2.0 * b + c;
        let p = if den != 0.0 { (0.5 * (a - c)) / den } else { 0.0 };
        out.push(((k as f64 + p) * bin_hz, (b - 0.25 * (a - c) * p).exp()));
    }
}

/// Per-frame treble and bass chroma from spectral peaks. Frames are centred at t0 + i·hop.
pub fn chromagram(x: &[f32], sr: f64) -> Chroma {
    let (w_t, w_b) = (4096usize, 8192usize);
    let n = (((x.len() as f64 - w_t as f64) / HOP as f64).floor() as i64 + 1).max(1) as usize;
    let mut f_t = RealFft::new(w_t);
    let mut f_b = RealFft::new(w_b);
    let (h_t, h_b) = (hann(w_t), hann(w_b));
    let mut buf_t = vec![0.0f64; w_t];
    let mut buf_b = vec![0.0f64; w_b];
    let mut mag_t = vec![0.0f64; w_t / 2 + 1];
    let mut mag_b = vec![0.0f64; w_b / 2 + 1];
    let mut treble = vec![0f32; n * 12];
    let mut bass = vec![0f32; n * 12];
    let mut energy = vec![0f32; n];
    let xs = |i: usize| -> f64 { if i < x.len() { x[i] as f64 } else { f64::NAN } };
    let mut pk: Vec<(f64, f64)> = Vec::new();
    // pass 1: tuning (weighted circular mean of the peaks' deviation from equal temperament)
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    let mut i = 0;
    while i < n {
        for k in 0..w_t {
            buf_t[k] = xs(i * HOP + k) * h_t[k];
        }
        f_t.magnitude(&buf_t, &mut mag_t);
        peaks_of(&mag_t, w_t, sr, 48.0, 96.0, &mut pk);
        for &(f, a) in &pk {
            let d = 69.0 + 12.0 * (f / 440.0).log2();
            let ang = 2.0 * std::f64::consts::PI * (d - jround(d));
            let w = a.sqrt();
            sx += w * ang.cos();
            sy += w * ang.sin();
        }
        i += 4;
    }
    let tune = sy.atan2(sx) / (2.0 * std::f64::consts::PI);
    let fold = |pks: &[(f64, f64)], out: &mut [f32], i: usize| -> f64 {
        let mut e = 0.0;
        for &(f, a) in pks {
            let m = 69.0 + 12.0 * (f / 440.0).log2() - tune;
            let d = m - jround(m);
            let w = (std::f64::consts::PI * d).cos().powi(2) * a.sqrt();
            let slot = &mut out[i * 12 + (jround(m) as i64).rem_euclid(12) as usize];
            *slot = f32s(*slot as f64 + w);
            e += w;
        }
        e
    };
    for i in 0..n {
        let off = i * HOP;
        for k in 0..w_t {
            buf_t[k] = xs(off + k) * h_t[k];
        }
        f_t.magnitude(&buf_t, &mut mag_t);
        peaks_of(&mag_t, w_t, sr, 43.0, 96.0, &mut pk);
        energy[i] = f32s(fold(&pk, &mut treble, i));
        let off_b = off as i64 + w_t as i64 / 2 - w_b as i64 / 2;
        for k in 0..w_b {
            let j = off_b + k as i64;
            buf_b[k] = if j >= 0 && (j as usize) < x.len() { x[j as usize] as f64 * h_b[k] } else { 0.0 };
        }
        f_b.magnitude(&buf_b, &mut mag_b);
        peaks_of(&mag_b, w_b, sr, 28.0, 55.0, &mut pk);
        fold(&pk, &mut bass, i);
    }
    Chroma { n, hop: HOP as f64 / sr, t0: w_t as f64 / 2.0 / sr, tune, treble, bass, energy }
}

/// A held grip can outlast both a quiet count-in and a noisy release. Check
/// uncertain open-chord readings against individual string fundamentals before
/// folding octaves together. Leave progressions and confident readings alone.
pub(crate) fn check_held_grip(x: &[f32], sr: f64, chords: &mut [Chord], tuning: &crate::types::Tuning) {
    use crate::chordshapes::chord_shape;
    use ChordQuality::*;
    let duration = x.len() as f64 / sr;
    let Some(main) = chords.iter().find(|c| c.q != N && c.d >= 1.0 && c.d > duration * 0.5) else { return };
    let power = |c: &Chord| {
        let index = |t: f64| ((t * sr) as usize).min(x.len());
        let span = &x[index(c.t)..index(c.t + c.d)];
        span.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / span.len().max(1) as f64
    };
    let reference = power(main);
    let root = main.root;
    let held = chord_tones(root, main.q);
    for c in chords.iter_mut().filter(|c| !c.locked && c.q != N && c.root != root) {
        // At the clip edges, room noise and the release can win a partial beat.
        // Require most of the stable pitch energy to support the new grip.
        if c.d < 0.85 && (c.t < 0.1 || duration - c.t - c.d < 0.15) {
            let levels = sustained_levels(x, sr, c);
            let tones = chord_tones(c.root, c.q);
            let mut total = 0.0;
            let mut inside = 0.0;
            let mut fresh = 0.0;
            for (m, amp) in levels.iter().enumerate().take(77).skip(36) {
                total += amp * amp;
                if tones.contains(&((m % 12) as i32)) {
                    inside += amp * amp;
                    if !held.contains(&((m % 12) as i32)) {
                        fresh += amp * amp;
                    }
                }
            }
            // A fragment shorter than one treble analysis window cannot
            // establish a change from ringing upper partials alone.
            let low_root = (36..60).any(|m| m % 12 == c.root && levels[m as usize] >= 0.1);
            if (c.d * sr < 4096.0 && !low_root)
                || (c.d < 0.5 && power(c) < 0.063 * reference)
                || inside <= 0.5 * total
                || fresh < 0.15 * total
            {
                (c.q, c.bass, c.conf) = (N, None, 0.0);
            }
        }
    }
    let Some(c) = chords.iter_mut().find(|c| c.d > duration * 0.5) else { return };
    if c.locked || c.conf >= 0.65 || !matches!(c.q, Five | Maj7) || c.bass.is_some() {
        return;
    }
    let levels = sustained_levels(x, sr, c);
    let strength = |m: i32| levels.get(m as usize).copied().unwrap_or(0.0);
    let pitch = |i: usize, f: i32| tuning.strings[i] + f;
    for q in [Maj, Min] {
        if c.q == Maj7 && q == Min {
            continue;
        }
        let Some(shape) = chord_shape(c.root, q, tuning).filter(|s| s.form == "open") else { continue };
        let has_root =
            shape.frets.iter().enumerate().any(|(i, f)| f.is_some_and(|f| pitch(i, f) % 12 == c.root && strength(pitch(i, f)) >= 0.1));
        if !has_root {
            continue;
        }
        let supports = shape.frets.iter().enumerate().any(|(i, f)| {
            let Some(f) = f else { return false };
            let m = pitch(i, *f);
            if c.q == Five {
                // A sustained third at the actual string octave, well clear
                // of the competing third. A fifth alone keeps the power chord.
                let (third, other) = if q == Maj { (4, m - 1) } else { (3, m + 1) };
                (m - c.root) % 12 == third && strength(m) >= 0.06 && strength(m) > 3.0 * strength(other)
            } else {
                // One fret distinguishes the two grips on this string.
                (m - c.root) % 12 == 0
                    && chord_shape(c.root, Maj7, tuning).is_some_and(|s| s.frets[i] == Some(f - 1))
                    && strength(m) >= 0.2
                    && strength(m) > 3.0 * strength(m - 1)
            }
        });
        if supports {
            c.q = q;
            break;
        }
    }
}

/// Median peak amplitude relative to the loudest fundamental in each of
/// five windows in the middle half of the held chord.
fn sustained_levels(x: &[f32], sr: f64, c: &Chord) -> [f64; 80] {
    let size = if c.d >= 0.75 {
        8192
    } else if c.d >= 0.35 {
        4096
    } else {
        2048
    };
    let mut fft = RealFft::new(size);
    let win = hann(size);
    let mut buf = vec![0.0; size];
    let mut mag = vec![0.0; size / 2 + 1];
    let mut peaks = vec![];
    let mut levels = [[0.0_f64; 5]; 80];
    for k in 0..5 {
        let center = ((c.t + (0.25 + k as f64 * 0.125) * c.d) * sr) as usize;
        let start = center.saturating_sub(size / 2);
        let Some(span) = x.get(start..start + size) else { continue };
        for i in 0..size {
            buf[i] = span[i] as f64 * win[i];
        }
        fft.magnitude(&buf, &mut mag);
        peaks_of(&mag, size, sr, 32.0, 78.0, &mut peaks);
        let peak = peaks.iter().map(|p| p.1).fold(1e-12, f64::max);
        for &(hz, a) in &peaks {
            let m = 69.0 + 12.0 * (hz / 440.0).log2();
            if (m - m.round()).abs() < 0.4
                && let Some(row) = levels.get_mut(m.round() as usize)
            {
                row[k] = row[k].max(a / peak);
            }
        }
    }
    levels.map(|mut row| {
        row.sort_by(f64::total_cmp);
        row[2]
    })
}

/// Harmonic template: each chord tone with its first overtones, z-normalised.
fn template(root: usize, tones: &[i32]) -> [f64; 12] {
    let mut v = [0.0f64; 12];
    const H: [(usize, f64); 5] = [(0, 1.0), (0, 0.6), (7, 0.36), (0, 0.22), (4, 0.13)];
    for &t in tones {
        for &(o, w) in &H {
            v[(root + t as usize + o) % 12] += w;
        }
    }
    znorm(&v)
}

fn znorm(v: &[f64]) -> [f64; 12] {
    let m = v[..12].iter().sum::<f64>() / 12.0;
    let mut out = [0.0f64; 12];
    let mut s = 0.0;
    for i in 0..12 {
        out[i] = v[i] - m;
        s += out[i] * out[i];
    }
    let s = (s / 12.0).sqrt();
    if s < 1e-9 {
        return [0.0; 12];
    }
    for o in out.iter_mut() {
        *o /= s;
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct ChordOptions {
    pub change: f64,
    pub key_bonus: f64,
    pub vocab_penalty: f64,
}

pub const DEFAULT_CHORD_OPTIONS: ChordOptions = ChordOptions { change: 0.14, key_bonus: 0.04, vocab_penalty: 0.1 };

/// Beat-level chord recognition over the grid's beats; returns chord spans in seconds, and the
/// recording's tuning offset (semitones) found on the way.
pub fn recognize_chords(x: &[f32], sr: f64, grid: &BeatGrid, duration: f64, opt: &ChordOptions) -> (Vec<Chord>, f64) {
    let ch = chromagram(x, sr);
    // beat boundaries covering the whole clip
    let mut beats: Vec<f64> = if grid.beats.is_empty() { vec![0.0] } else { grid.beats.clone() };
    let bd = if beats.len() > 1 { (beats[beats.len() - 1] - beats[0]) / (beats.len() - 1) as f64 } else { 0.5 };
    while beats[0] > 0.05 {
        beats.insert(0, (beats[0] - bd).max(0.0));
    }
    while beats[beats.len() - 1] < duration - 0.05 {
        let b = beats[beats.len() - 1] + bd;
        beats.push(b);
    }
    if beats.len() < 2 {
        return (vec![], ch.tune);
    }
    let nb = beats.len() - 1;
    // beat-synchronous chroma
    let mut tre = vec![0.0f64; nb * 12];
    let mut bas = vec![0.0f64; nb * 12];
    let mut en = vec![0.0f64; nb];
    for i in 0..ch.n {
        let t = ch.t0 + i as f64 * ch.hop;
        let (mut b, mut lo, mut hi) = (0i64, 0i64, nb as i64 - 1);
        while lo <= hi {
            let mid = (lo + hi) >> 1;
            if beats[mid as usize] <= t {
                b = mid;
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        if t >= beats[nb] {
            continue;
        }
        let b = b as usize;
        for k in 0..12 {
            tre[b * 12 + k] += ch.treble[i * 12 + k] as f64;
            bas[b * 12 + k] += ch.bass[i * 12 + k] as f64;
        }
        en[b] += ch.energy[i] as f64;
    }
    let mut ens: Vec<f64> = en.iter().copied().filter(|v| *v > 0.0).collect();
    ens.sort_by(cmp_f64);
    let e_med = if ens.is_empty() { 1.0 } else { ens[ens.len() >> 1] };

    let ns = CHORD_TYPES.len() * 12; // + 1 for N
    let st = ns + 1;
    let templates: Vec<[f64; 12]> = CHORD_TYPES.iter().flat_map(|ct| (0..12).map(move |r| template(r, ct.tones))).collect();
    let mut score = vec![0.0f64; nb * st];
    for b in 0..nb {
        let z = znorm(&tre[b * 12..b * 12 + 12]);
        let (mut bm, mut bsum) = (0.0f64, 0.0f64);
        for k in 0..12 {
            bm = bm.max(bas[b * 12 + k]);
            bsum += bas[b * 12 + k];
        }
        let quiet = en[b] < 0.08 * e_med;
        for s in 0..ns {
            let ct = &CHORD_TYPES[s / 12];
            let r = s % 12;
            let mut c = 0.0;
            for k in 0..12 {
                c += z[k] * templates[s][k];
            }
            c /= 12.0;
            let bass_bonus = if bm > 0.0 { 0.22 * (bas[b * 12 + r] / bm - bsum / bm / 12.0) } else { 0.0 };
            score[b * st + s] = if quiet { 0.0 } else { c + bass_bonus - ct.prior };
        }
        score[b * st + ns] = if quiet { 1.0 } else { 0.28 };
    }

    let decode = |change_at: &dyn Fn(usize) -> f64, bonus: &dyn Fn(usize) -> f64| -> Vec<usize> {
        let mut back = vec![0u32; nb * st];
        let mut d: Vec<f64> = (0..st).map(|s| score[s] + bonus(s)).collect();
        let mut nxt = vec![0.0f64; st];
        for b in 1..nb {
            let (mut best, mut arg) = (f64::NEG_INFINITY, 0usize);
            for s in 0..st {
                if d[s] > best {
                    best = d[s];
                    arg = s;
                }
            }
            let pen = change_at(b);
            for s in 0..st {
                let (stay, mv) = (d[s], best - pen);
                if stay >= mv {
                    nxt[s] = stay;
                    back[b * st + s] = s as u32;
                } else {
                    nxt[s] = mv;
                    back[b * st + s] = arg as u32;
                }
                nxt[s] += score[b * st + s] + bonus(s);
            }
            std::mem::swap(&mut d, &mut nxt);
        }
        let mut s = 0usize;
        for k in 1..st {
            if d[k] > d[s] {
                s = k;
            }
        }
        let mut path = vec![0usize; nb];
        for b in (0..nb).rev() {
            path[b] = s;
            s = back[b * st + s] as usize;
        }
        path
    };

    let flat = |_: usize| opt.change;
    let none = |_: usize| 0.0;
    let mut path = decode(&flat, &none);
    // metre: harmony changes on the bar line, sometimes mid-bar, rarely on beats 2 and 4. The
    // phase where the first pass changes chord most often is taken as beat 1.
    let mut metre: Option<usize> = None;
    {
        let mut ph = [0usize; 4];
        let mut n = 0usize;
        for b in 1..nb {
            if path[b] != path[b - 1] && path[b] != ns {
                ph[b % 4] += 1;
                n += 1;
            }
        }
        let mut one = 0usize;
        for k in 1..4 {
            if ph[k] > ph[one] {
                one = k;
            }
        }
        if n >= 4 && ph[one] as f64 >= 0.35 * n as f64 {
            metre = Some(one);
        }
    }
    let mult = [0.7, 2.2, 1.1, 2.2];
    let metred = |b: usize| match metre {
        Some(one) => opt.change * mult[(b + 4 - one) % 4],
        None => opt.change,
    };
    if metre.is_some() {
        path = decode(&metred, &none);
    }
    // key prior: chords that belong to the key the first pass implies get a small bonus
    let key = key_of_path(&path, &beats, ns);
    let in_key: Option<[bool; 12]> = key.map(|(tonic, minor)| {
        let scale: &[i32] = if minor { &[0, 2, 3, 5, 7, 8, 10, 11] } else { &[0, 2, 4, 5, 7, 9, 11] };
        let mut set = [false; 12];
        for d in scale {
            set[((tonic + d) % 12) as usize] = true;
        }
        set
    });
    let key_bonus = |s: usize| -> f64 {
        match in_key {
            Some(set) if s != ns => {
                let ct = &CHORD_TYPES[s / 12];
                let r = (s % 12) as i32;
                if ct.tones.iter().all(|t| set[((r + t) % 12) as usize]) { opt.key_bonus } else { 0.0 }
            }
            _ => 0.0,
        }
    };
    if in_key.is_some() {
        path = decode(&metred, &key_bonus);
    }
    // song vocabulary: chords held for less than a bar and a half in total must now beat the
    // established ones by a margin; the plain triad or power chord on a known root stays cheap.
    if nb >= 16 {
        let mut held = vec![0usize; st];
        for b in 0..nb {
            held[path[b]] += 1;
        }
        let vocab: Vec<usize> = (0..ns).filter(|&s| held[s] >= 6).collect();
        if vocab.len() >= 2 {
            let mut roots = [false; 12];
            for &s in &vocab {
                roots[s % 12] = true;
            }
            let vocab_bonus = |s: usize| -> f64 {
                if s == ns || vocab.contains(&s) {
                    return key_bonus(s);
                }
                let q = CHORD_TYPES[s / 12].q;
                let plain = roots[s % 12] && matches!(q, ChordQuality::Maj | ChordQuality::Min | ChordQuality::Five);
                key_bonus(s) - if plain { 0.03 } else { opt.vocab_penalty }
            };
            path = decode(&metred, &vocab_bonus);
        }
    }

    // spans
    let mut out: Vec<Chord> = Vec::new();
    let mut b = 0usize;
    while b < nb {
        let mut e = b + 1;
        while e < nb && path[e] == path[b] {
            e += 1;
        }
        let s = path[b];
        let mut margin = 0.0;
        for k in b..e {
            let row = &score[k * st..(k + 1) * st];
            let mut second = f64::NEG_INFINITY;
            for j in 0..st {
                if j != s && row[j] > second {
                    second = row[j];
                }
            }
            margin += ((row[s] - second) / 0.15 + 0.5).clamp(0.0, 1.0);
        }
        let root = if s == ns { 0 } else { (s % 12) as i32 };
        let q = if s == ns { ChordQuality::N } else { CHORD_TYPES[s / 12].q };
        let start = beats[b].max(0.0);
        if beats[e] - start < 0.05 {
            b = e;
            continue;
        }
        let mut chord = Chord {
            t: fixed(start, 3),
            d: fixed(duration.min(beats[e]) - start, 3),
            root,
            q,
            bass: None,
            conf: fixed(margin / (e - b) as f64, 2),
            locked: false,
        };
        if q != ChordQuality::N {
            // slash chord: a chord tone other than the root clearly owns the bass
            let mut bv = [0.0f64; 12];
            for k in b..e {
                for j in 0..12 {
                    bv[j] += bas[k * 12 + j];
                }
            }
            let mut top = 0usize;
            for j in 1..12 {
                if bv[j] > bv[top] {
                    top = j;
                }
            }
            if top as i32 != root && chord_tones(root, q).contains(&(top as i32)) && bv[top] > 1.6 * bv[root as usize] {
                chord.bass = Some(top as i32);
            }
        }
        out.push(chord);
        b = e;
    }
    (out, ch.tune)
}

/// Bar phase from the harmony: chords tend to change on the bar line, so the beat (mod
/// beats-per-bar) that collects the most chord-change weight is the downbeat. None when the
/// evidence is thin or split; keeps the tracker's phase on a near tie.
pub fn downbeat_from_chords(grid: &BeatGrid, chords: &[Chord]) -> Option<usize> {
    let bpb = if grid.beats_per_bar == 0 { 4 } else { grid.beats_per_bar };
    if grid.beats.len() < bpb * 2 || chords.len() < 3 {
        return None;
    }
    let mut w = vec![0.0f64; bpb];
    let mut total = 0.0;
    for (j, wt) in change_weights(grid, chords) {
        w[j % bpb] += wt;
        total += wt;
    }
    if total < 1.5 {
        return None;
    }
    let mut best = 0usize;
    for k in 1..bpb {
        if w[k] > w[best] {
            best = k;
        }
    }
    if w[best] < 0.45 * total {
        return None;
    }
    let cur = grid.downbeat % bpb;
    Some(if w[cur] >= 0.85 * w[best] { cur } else { best })
}

/// Chord changes as (beat index, weight): each change snapped to its nearest beat, weighted by
/// how long the chords on both sides are held and how sure the recogniser was.
fn change_weights(grid: &BeatGrid, chords: &[Chord]) -> Vec<(usize, f64)> {
    let beats = &grid.beats;
    let mut out = Vec::new();
    if beats.is_empty() {
        return out;
    }
    let ibi = 60.0 / grid.bpm;
    for i in 1..chords.len() {
        let (a, c) = (&chords[i - 1], &chords[i]);
        if c.q == ChordQuality::N {
            continue; // stopping is not a change to count
        }
        let (mut j, mut lo, mut hi) = (0i64, 0i64, beats.len() as i64 - 1);
        while lo <= hi {
            let m = (lo + hi) >> 1;
            if beats[m as usize] <= c.t {
                j = m;
                lo = m + 1;
            } else {
                hi = m - 1;
            }
        }
        let mut j = j as usize;
        if j + 1 < beats.len() && beats[j + 1] - c.t < c.t - beats[j] {
            j += 1;
        }
        if (beats[j] - c.t).abs() > 0.3 * ibi {
            continue;
        }
        let held = (c.d / (2.0 * ibi)).min(1.0) * if a.q == ChordQuality::N { 0.5 } else { (a.d / (2.0 * ibi)).min(1.0) };
        out.push((j, held * c.conf.max(0.05).sqrt()));
    }
    out
}

/// Beats per bar from the harmony, for songs that are not in four: chords change on the bar
/// line, so in the right meter nearly every change falls on one beat of the bar. Four stays
/// unless another meter gathers the changes clearly better (a 4/4 song changing every two beats
/// must not become 2/4 or 6/4). None when the evidence is thin.
pub fn meter_from_chords(grid: &BeatGrid, chords: &[Chord]) -> Option<usize> {
    let changes = change_weights(grid, chords);
    let total: f64 = changes.iter().map(|c| c.1).sum();
    if changes.len() < 6 || total < 3.0 {
        return None;
    }
    // the share of the change weight on the bar's busiest beat, for each meter
    let focus = |m: usize| {
        let mut w = vec![0.0f64; m];
        for &(j, wt) in &changes {
            w[j % m] += wt;
        }
        w.iter().copied().fold(0.0, f64::max) / total
    };
    let four = focus(4);
    let (best_m, best) = [3usize, 5, 7].iter().map(|&m| (m, focus(m))).fold((4, four), |b, x| if x.1 > b.1 { x } else { b });
    (best_m != 4 && best >= 0.75 && best > four + 0.25).then_some(best_m)
}

/// An uneven bar counted in eighths (7/8 as 2+2+3, 5/8, 11/8...), for songs whose chords change
/// on no whole beat of the tracked grid: the beat tracker follows the uneven groups and lands on
/// a beat that does not divide the bar. The eighth-note pulse does: the grid is rebuilt on it,
/// the bar length found where the chord changes gather, and the grouping (where the 2s and 3s
/// fall) from the accents. None for music in a steady beat, which keeps the tracker's grid.
///
/// `hear` recognises the chords on a grid: the chords heard on the tracker's beats change only
/// on those beats, so each candidate grid hears them again. Returns the grid and its chords.
pub fn eighth_meter(
    grid: &BeatGrid,
    chords: &[Chord],
    flux: &[f32],
    hop: f64,
    t0: f64,
    hear: &dyn Fn(&BeatGrid) -> Vec<Chord>,
) -> Option<(BeatGrid, Vec<Chord>)> {
    let focus_on = |g: &BeatGrid, chords: &[Chord], m: usize| {
        let changes = change_weights(g, chords);
        let total: f64 = changes.iter().map(|c| c.1).sum();
        if changes.len() < 6 || total < 3.0 {
            return (0.0, 0);
        }
        let mut w = vec![0.0f64; m];
        for &(j, wt) in &changes {
            w[j % m] += wt;
        }
        let (k, best) = w.iter().enumerate().fold((0, 0.0), |b, (k, &v)| if v > b.1 { (k, v) } else { b });
        (best / total, k)
    };
    // music that keeps a steady bar on the tracked beat is left alone
    if [3usize, 4, 5, 6, 7].iter().any(|&m| focus_on(grid, chords, m).0 >= 0.6) {
        return None;
    }
    let mut gaps: Vec<f64> = grid.beats.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.len() < 8 {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    let ibi = gaps[gaps.len() / 2];
    let mut best: Option<(f64, BeatGrid, Vec<Chord>)> = None;
    for div in [2.0, 3.0, 4.0] {
        let eighth = ibi / div;
        if !(60.0 / 600.0..=60.0 / 200.0).contains(&eighth) {
            continue;
        }
        let beats = pulse_grid(flux, hop, t0, eighth);
        let g = BeatGrid { bpm: fixed(60.0 / eighth, 1), beats, beat_unit: 8, ..grid.clone() };
        let heard = hear(&g);
        // the bar in eighths: odd lengths only (an even one is a steady beat the tracker missed)
        let scored: Vec<(usize, f64, usize)> = (4..=16)
            .map(|m| {
                let (f, k) = focus_on(&g, &heard, m);
                (m, f, k)
            })
            .collect();
        let (m, f, k) = scored.iter().copied().fold((0, 0.0, 0), |b, x| if x.1 > b.1 + 1e-9 { x } else { b });
        if m % 2 == 0 || f < 0.75 {
            continue;
        }
        if best.as_ref().is_none_or(|b| f > b.0) {
            let groups = grouping(&g, m, k, flux, hop, t0);
            best = Some((f, BeatGrid { beats_per_bar: m, downbeat: k, groups, ..g }, heard));
        }
    }
    best.map(|b| (b.1, b.2))
}

/// How the eighths of an `m`-eighth bar group into 2s and 3s: the grouping whose group starts
/// carry the strongest accents (onset strength averaged over every bar).
fn grouping(g: &BeatGrid, m: usize, downbeat: usize, flux: &[f32], hop: f64, t0: f64) -> Vec<usize> {
    let mut acc = vec![0.0f64; m];
    let mut cnt = vec![0usize; m];
    for (i, &b) in g.beats.iter().enumerate() {
        if i < downbeat {
            continue;
        }
        let f = ((b - t0) / hop).round() as i64;
        let peak = (f - 3..=f + 3).filter(|&j| j >= 0 && (j as usize) < flux.len()).map(|j| flux[j as usize] as f64).fold(0.0, f64::max);
        acc[(i - downbeat) % m] += peak;
        cnt[(i - downbeat) % m] += 1;
    }
    for k in 0..m {
        acc[k] /= cnt[k].max(1) as f64;
    }
    // every way to split m into 2s and 3s
    fn splits(m: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if m == 0 {
            out.push(cur.clone());
            return;
        }
        for p in [2usize, 3] {
            if p <= m {
                cur.push(p);
                splits(m - p, cur, out);
                cur.pop();
            }
        }
    }
    let mut all = Vec::new();
    splits(m, &mut Vec::new(), &mut all);
    let score = |gr: &Vec<usize>| {
        let mut starts = vec![false; m];
        let mut at = 0;
        for &p in gr {
            starts[at] = true;
            at += p;
        }
        let (on, off): (Vec<f64>, Vec<f64>) = (0..m).map(|k| (starts[k], acc[k])).fold((vec![], vec![]), |(mut a, mut b), (s, v)| {
            if s {
                a.push(v)
            } else {
                b.push(v)
            }
            (a, b)
        });
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        mean(&on) - mean(&off)
    };
    all.into_iter().max_by(|a, b| score(a).total_cmp(&score(b))).unwrap_or_else(|| vec![m])
}

/// Krumhansl-Kessler key of a chord path (duration-weighted chord tones): (tonic, minor).
fn key_of_path(path: &[usize], beats: &[f64], ns: usize) -> Option<(i32, bool)> {
    let mut h = [0.0f64; 12];
    for (b, &s) in path.iter().enumerate() {
        if s == ns {
            continue;
        }
        let ct = &CHORD_TYPES[s / 12];
        let r = (s % 12) as i32;
        let d = beats[b + 1] - beats[b];
        for (i, t) in ct.tones.iter().enumerate() {
            h[((r + t) % 12) as usize] += d * if i == 0 { 1.5 } else { 1.0 };
        }
    }
    if h.iter().all(|v| *v == 0.0) {
        return None;
    }
    let k = key_of_histogram(&h);
    Some((k.tonic, k.minor))
}

const KK_MAJ: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MIN: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyGuess {
    pub tonic: i32,
    pub minor: bool,
    pub score: f64,
}

pub fn key_of_histogram(h: &[f64]) -> KeyGuess {
    let corr = |p: &[f64; 12], r: usize| -> f64 {
        let (mut mx, mut my) = (0.0, 0.0);
        for i in 0..12 {
            mx += h[(i + r) % 12];
            my += p[i];
        }
        mx /= 12.0;
        my /= 12.0;
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let a = h[(i + r) % 12] - mx;
            let b = p[i] - my;
            sxy += a * b;
            sxx += a * a;
            syy += b * b;
        }
        sxy / (sxx * syy + 1e-12).sqrt()
    };
    let mut best = KeyGuess { tonic: 0, minor: false, score: -2.0 };
    for r in 0..12 {
        let a = corr(&KK_MAJ, r);
        let b = corr(&KK_MIN, r);
        if a > best.score {
            best = KeyGuess { tonic: r as i32, minor: false, score: a };
        }
        if b > best.score {
            best = KeyGuess { tonic: r as i32, minor: true, score: b };
        }
    }
    best
}

#[test]
fn an_ambiguous_held_grip_requires_a_sustained_third_and_respects_locks() {
    use ChordQuality::*;
    let sr = 22050.0;
    let tuning = crate::fretboard::tuning_by_id("std");
    let check = |third: Option<f64>, locked: bool| {
        let x: Vec<f32> = (0..44100)
            .map(|i| {
                let phase = i as f64 * std::f64::consts::TAU / sr;
                ((phase * 146.83).sin() + (phase * 220.0).sin() + (phase * third.unwrap_or(0.0)).sin()) as f32
            })
            .collect();
        let mut chords = [Chord { conf: 0.5, locked, ..Chord::new(0.0, 2.0, 2, Five) }];
        check_held_grip(&x, sr, &mut chords, &tuning);
        chords[0].q
    };
    assert_eq!(check(None, false), Five);
    assert_eq!(check(Some(369.99), false), Maj);
    assert_eq!(check(Some(349.23), false), Min);
    assert_eq!(check(Some(369.99), true), Five);
}

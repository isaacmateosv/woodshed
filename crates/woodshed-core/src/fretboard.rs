//! Fretboard: tunings, fingering optimisation (Viterbi over string/fret candidates), boxes.

use crate::types::{Articulation, Note, Tuning};

pub const FRETS: i32 = 24;

pub fn tunings() -> Vec<Tuning> {
    let t = |id: &str, name: &str, strings: &[i32]| Tuning { id: id.into(), name: name.into(), strings: strings.to_vec() };
    vec![
        t("std", "Standard E", &[40, 45, 50, 55, 59, 64]),
        t("eb", "Half step down (E♭)", &[39, 44, 49, 54, 58, 63]),
        t("d", "Whole step down (D)", &[38, 43, 48, 53, 57, 62]),
        t("dropd", "Drop D", &[38, 45, 50, 55, 59, 64]),
        t("dropc", "Drop C", &[36, 43, 48, 53, 57, 62]),
        t("bass", "Bass, standard E", &[28, 33, 38, 43]),
        t("basseb", "Bass, half step down", &[27, 32, 37, 42]),
        t("bass5", "Bass, 5-string", &[23, 28, 33, 38, 43]),
    ]
}

pub fn tuning_by_id(id: &str) -> Tuning {
    let all = tunings();
    all.iter().find(|t| t.id == id).cloned().unwrap_or_else(|| all[0].clone())
}

const SHARP_LETTERS: [&str; 12] = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
const FLAT_LETTERS: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"];

/// Tab line labels, high string first (as tab is printed).
pub fn string_labels(t: &Tuning) -> Vec<String> {
    let top = t.strings.len() - 1;
    let flats = t.strings.iter().any(|p| [1, 3, 6, 8, 10].contains(&p.rem_euclid(12)));
    let mut out: Vec<String> = t
        .strings
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = if flats { FLAT_LETTERS } else { SHARP_LETTERS }[p.rem_euclid(12) as usize];
            if i == top && t.strings.len() == 6 { name.to_lowercase() } else { name.to_string() }
        })
        .collect();
    out.reverse();
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Cand {
    s: usize,
    f: i32,
    harm: bool,
}

fn candidates(n: &Note, t: &Tuning) -> Vec<Cand> {
    if n.locked
        && let (Some(s), Some(f)) = (n.string, n.fret)
    {
        return vec![Cand { s, f, harm: n.harm }];
    }
    let mut out = Vec::new();
    let add = |out: &mut Vec<Cand>, p: i32, harm: bool| {
        for (s, o) in t.strings.iter().enumerate() {
            let f = p - o;
            if (0..=FRETS).contains(&f) {
                out.push(Cand { s, f, harm });
            }
        }
    };
    add(&mut out, n.p, false);
    if out.is_empty() {
        let top = t.strings[t.strings.len() - 1] + FRETS;
        if n.p > top {
            for k in [12, 19, 24, 28] {
                add(&mut out, n.p - k, true);
                if !out.is_empty() {
                    break;
                }
            }
        } else {
            // below the lowest string: an octave error; the web engine tries one octave, we keep
            // going so a stray very low note cannot leave a note without a place to sit
            let mut up = 12;
            while out.is_empty() && up <= 48 {
                add(&mut out, n.p + up, false);
                up += 12;
            }
        }
    }
    if out.is_empty() {
        out.push(Cand { s: 0, f: 0, harm: false });
    }
    out
}

fn legato_art(n: &Note) -> bool {
    matches!(n.art, Articulation::Hammer | Articulation::Pull | Articulation::Tap | Articulation::Slide | Articulation::Legato)
}

/// Assign strings and frets minimising hand movement, honouring legato/tap/slide physics.
pub fn assign_fingering(notes: &mut [Note], t: &Tuning) {
    if notes.is_empty() {
        return;
    }
    let cs: Vec<Vec<Cand>> = notes.iter().map(|n| candidates(n, t)).collect();
    let top = t.strings.len() as f64 - 1.0;
    let unary = |n: &Note, c: &Cand| -> f64 {
        // lower positions win ties; taps live on the top strings in practice
        let mut u = 0.012 * (c.f - 4).max(0) as f64;
        if n.art == Articulation::Tap {
            u += 0.15 * (top - c.s as f64);
        }
        if c.f == 0 {
            u += if n.vib.is_some() || n.bent().is_some() || n.trem.is_some_and(|v| v != 0.0 && !v.is_nan()) { 0.8 } else { 0.15 };
        }
        if n.bent().is_some() && c.s <= 1 && t.strings.len() >= 6 {
            u += 0.6;
        }
        if c.f > 19 {
            u += 0.04 * (c.f - 19) as f64;
        }
        if c.harm {
            u += 0.3;
        }
        u
    };
    let pair = |a: &Note, ca: &Cand, b: &Note, cb: &Cand| -> f64 {
        let ioi = b.t - a.t;
        let mut cost = 0.0;
        let legato = legato_art(b) && b.t - (a.t + a.d) < 0.06;
        if legato && ca.s != cb.s {
            cost += 5.0;
        }
        if b.art == Articulation::Tap || a.art == Articulation::Tap {
            return cost + if ca.s != cb.s { 0.5 } else { 0.0 };
        }
        let rest = b.t - (a.t + a.d);
        if ca.f > 0 && cb.f > 0 {
            let d = (cb.f - ca.f).abs() as f64;
            let mut mv = if d <= 3.0 { 0.1 * d } else { 0.3 + 0.45 * (d - 3.0) };
            if b.art == Articulation::Slide {
                mv *= 0.3; // slides are moves by definition
            }
            if ioi < 0.12 {
                mv *= 1.5;
            }
            if rest > 0.25 {
                mv *= 0.15; // the hand can travel during a rest
            }
            cost += mv;
        } else if ca.f == 0 && cb.f == 0 {
            cost += 0.0;
        } else {
            cost += 0.1;
        }
        let ds = (cb.s as i64 - ca.s as i64).abs() as f64;
        cost += 0.08 * ds + if ds > 1.0 { 0.12 * (ds - 1.0) } else { 0.0 };
        if matches!(b.art, Articulation::Hammer | Articulation::Pull) && (cb.f - ca.f).abs() > 5 {
            cost += 1.5;
        }
        cost
    };
    // Viterbi
    let mut dist: Vec<f64> = cs[0].iter().map(|c| unary(&notes[0], c)).collect();
    let mut back: Vec<Vec<usize>> = vec![vec![0; cs[0].len()]];
    for i in 1..notes.len() {
        let mut nd = Vec::with_capacity(cs[i].len());
        let mut bk = Vec::with_capacity(cs[i].len());
        for cb in &cs[i] {
            let (mut best, mut arg) = (f64::INFINITY, 0usize);
            for (j, ca) in cs[i - 1].iter().enumerate() {
                let v = dist[j] + pair(&notes[i - 1], ca, &notes[i], cb);
                if v < best {
                    best = v;
                    arg = j;
                }
            }
            nd.push(best + unary(&notes[i], cb));
            bk.push(arg);
        }
        dist = nd;
        back.push(bk);
    }
    let min = dist.iter().copied().fold(f64::INFINITY, f64::min);
    let mut k = dist.iter().position(|v| *v == min).unwrap_or(0);
    for i in (0..notes.len()).rev() {
        let c = cs[i][k];
        notes[i].string = Some(c.s);
        notes[i].fret = Some(c.f);
        notes[i].harm = c.harm;
        k = back[i][k];
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxFit {
    /// 1..5
    pub box_no: usize,
    pub start: i32,
}

/// Minor-pentatonic box (1..5) that holds a set of fretted positions, or None. Box 1 starts on
/// the root on the low string, box 2 on the ♭3, box 3 on the 4, box 4 on the 5, box 5 on the ♭7;
/// each spans about four frets. The box whose window holds most of the notes wins; ties go to the
/// box whose core (start to start + 3) the notes sit in most snugly.
pub fn pentatonic_box(positions: &[(usize, i32)], minor_tonic: usize, t: &Tuning) -> Option<BoxFit> {
    let fretted: Vec<i32> = positions.iter().filter(|p| p.1 > 0).map(|p| p.1).collect();
    if fretted.is_empty() {
        return None;
    }
    let root = (minor_tonic as i32 - t.strings[0]).rem_euclid(12);
    let steps = [0, 3, 5, 7, 10];
    let (mut best, mut best_score, mut best_in) = (None, f64::NEG_INFINITY, 0usize);
    for (i, st) in steps.iter().enumerate() {
        for base in [-12, 0, 12, 24] {
            let start = root + st + base;
            if !(-2..=FRETS).contains(&start) {
                continue;
            }
            let (mut inside, mut off) = (0usize, 0i32);
            for &f in &fretted {
                if f >= start - 1 && f <= start + 4 {
                    inside += 1;
                }
                off += if f < start {
                    start - f
                } else if f > start + 3 {
                    f - start - 3
                } else {
                    0
                };
            }
            let score = (inside as i32 * 10 - off) as f64;
            if score > best_score {
                best_score = score;
                best_in = inside;
                best = Some(BoxFit { box_no: i + 1, start });
            }
        }
    }
    best.filter(|_| best_in as f64 >= 0.6 * fretted.len() as f64)
}

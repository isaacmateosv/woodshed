//! Twin guitars: a second line played in parallel with the lead, a third or a sixth away, the
//! way Iron Maiden, Thin Lizzy or the Allman Brothers harmonise their solos.
//!
//! The lead tracker follows one line: the loudest at each moment. With two guitars of equal
//! weight it settles on one, or hops between them. Here, after the lead is transcribed, the
//! salience under each note is searched for a steady second voice at the intervals twin leads
//! use (thirds and sixths, above or below). A phrase counts as harmonised only when most of its
//! notes have one on the same side, so a passing chord tone or a ringing open string does not
//! make one. In such a phrase the two lines are rebuilt as the upper and the lower voice, which
//! also undoes the tracker's hops between guitars.
//!
//! Fourths and fifths are left out on purpose: a single note's own overtones put salience
//! there, so they cannot be told from a second guitar this way.

use crate::pitch::FrameData;
use crate::theory::{find_key, scale_by_id};
use crate::types::{Articulation, Note};

/// Candidate intervals in semitones: minor and major thirds and sixths, below and above.
const INTERVALS: [i32; 8] = [-9, -8, -4, -3, 3, 4, 8, 9];

#[derive(Debug, Clone, Copy)]
pub struct HarmonyOptions {
    /// a companion's salience, as a share of the lead's, needed to count
    pub min_ratio: f64,
    /// and how much it must stand above the semitones beside it (a peak, not a smear)
    pub min_peak: f64,
    /// a phrase needs this many notes to be judged
    pub min_phrase_notes: usize,
    /// share of a phrase's notes that must have a companion on the same side
    pub min_share: f64,
    /// a silence this long (s) ends a phrase
    pub phrase_gap: f64,
}

pub const DEFAULT_HARMONY_OPTIONS: HarmonyOptions =
    HarmonyOptions { min_ratio: 0.35, min_peak: 1.5, min_phrase_notes: 4, min_share: 0.6, phrase_gap: 0.5 };

/// What was found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Harmony {
    /// the lower voice, note for note under the (rewritten) upper one, in harmonised phrases only
    pub lower: Vec<Note>,
    /// how many phrases are harmonised, of how many judged
    pub phrases: (usize, usize),
}

/// Salience of a pitch (MIDI, fractional) in one frame: the strongest bin within 40 cents.
fn sal_at(fd: &FrameData, frame: usize, midi: f64) -> f64 {
    let p = &fd.params;
    let b = ((midi - p.midi_lo) * 100.0 / p.bin_cents).round() as i64;
    let spread = (40.0 / p.bin_cents).round() as i64;
    let base = frame * fd.k;
    (b - spread..=b + spread).filter(|&x| x >= 0 && (x as usize) < fd.k).map(|x| fd.sal[base + x as usize] as f64).fold(0.0, f64::max)
}

/// Frame index of a time measured from the first frame's centre (`t0`).
fn frame_of(fd: &FrameData, t: f64) -> i64 {
    let p = &fd.params;
    (t * p.sr / p.hop as f64).round() as i64
}

/// The best companion for one note: (interval, ratio to the lead), if any stands out.
fn companion(fd: &FrameData, n: &Note, t0: f64, cents: f64, o: &HarmonyOptions) -> Option<(i32, f64)> {
    if n.d < 0.07 || n.bent().is_some() || n.slide_in.is_some() || n.harm {
        return None;
    }
    let (a, b) = (frame_of(fd, n.t - t0 + 0.2 * n.d).max(0), frame_of(fd, n.t - t0 + 0.8 * n.d));
    let b = b.min(fd.n_frames as i64 - 1);
    if b < a {
        return None;
    }
    let lead = n.p as f64 + cents / 100.0;
    let mean = |iv: f64| -> f64 {
        let mut s = 0.0;
        let mut c = 0.0;
        for f in a..=b {
            let l = sal_at(fd, f as usize, lead);
            if l > 0.0 {
                s += sal_at(fd, f as usize, lead + iv) / l;
                c += 1.0;
            }
        }
        if c > 0.0 { s / c } else { 0.0 }
    };
    let mut best: Option<(i32, f64)> = None;
    for &iv in &INTERVALS {
        let r = mean(iv as f64);
        // a peak: clearly above the semitones on either side that are not candidates themselves
        let side = |d: i32| {
            let x = iv + d;
            if INTERVALS.contains(&x) { 0.0 } else { mean(x as f64) }
        };
        let around = side(-1).max(side(1));
        if r >= o.min_ratio && r >= o.min_peak * around && best.is_none_or(|(_, br)| r > br) {
            best = Some((iv, r));
        }
    }
    best
}

/// The diatonic third or sixth (by `class`: 3 or 8, signed by side) from `p` in the scale `steps`
/// on `tonic`; the plain interval when `p` is not in the scale.
fn diatonic(p: i32, iv: i32, tonic: usize, steps: &[i32]) -> i32 {
    let pc = (p - tonic as i32).rem_euclid(12);
    let Some(k) = steps.iter().position(|&s| s == pc) else { return p + iv };
    let n = steps.len() as i32;
    let degrees = if iv.abs() <= 4 { 2 } else { 5 } * iv.signum();
    let j = k as i32 + degrees;
    let oct = j.div_euclid(n);
    let target = steps[j.rem_euclid(n) as usize] + 12 * oct;
    p - pc + target
}

/// Finds a harmony line under or over the lead. `notes` (the lead) is rewritten in harmonised
/// phrases to be the upper voice; the lower voice is returned. `t0`: the analysed section's start
/// time of the first analysis frame (s), as the note times use it; `cents`: the tuning offset.
pub fn find_harmony(fd: &FrameData, notes: &mut [Note], t0: f64, cents: f64, o: &HarmonyOptions) -> Harmony {
    let mut out = Harmony::default();
    if notes.is_empty() {
        return out;
    }
    let comp: Vec<Option<(i32, f64)>> = notes.iter().map(|n| companion(fd, n, t0, cents, o)).collect();
    let key = find_key(notes, &Default::default(), None);
    let steps = scale_by_id(&key.home.id).steps;
    // phrases: runs of notes without a long silence
    let mut start = 0usize;
    let mut phrases = Vec::new();
    for i in 1..=notes.len() {
        if i == notes.len() || notes[i].t - (notes[i - 1].t + notes[i - 1].d) > o.phrase_gap {
            phrases.push(start..i);
            start = i;
        }
    }
    for r in phrases {
        if r.len() < o.min_phrase_notes {
            continue;
        }
        out.phrases.1 += 1;
        // the tracker hops between equal guitars, so the second voice may be above or below:
        // what counts is that nearly every note has one, at a consistent kind of interval
        let heard: Vec<(usize, i32)> = r.clone().filter_map(|i| comp[i].map(|(iv, _)| (i, iv))).collect();
        if (heard.len() as f64) < o.min_share * r.len() as f64 {
            continue;
        }
        let thirds = heard.iter().filter(|(_, iv)| iv.abs() <= 4).count();
        let sixths = heard.len() - thirds;
        if thirds.min(sixths) * 3 > heard.len() {
            // thirds and sixths mixed evenly: chord tones ringing, not a harmony line
            continue;
        }
        let class = if thirds >= sixths { 3 } else { 8 };
        out.phrases.0 += 1;
        for i in r {
            let n = &notes[i];
            let other = match comp[i] {
                Some((iv, _)) => n.p + iv,
                // not heard (a bend, a short note): the parallel diatonic interval, on the side
                // the nearest heard note had its partner
                None => {
                    let side = heard.iter().min_by_key(|(j, _)| j.abs_diff(i)).map_or(-1, |(_, iv)| iv.signum());
                    diatonic(n.p, side * class, key.tonic, steps)
                }
            };
            let (hi, lo) = if other > n.p { (other, n.p) } else { (n.p, other) };
            let mut low = n.clone();
            low.id = format!("{}h", n.id);
            low.p = lo;
            low.conf = if comp[i].is_some() { n.conf } else { n.conf * 0.6 };
            if low.art == Articulation::Tap {
                low.art = Articulation::Pick;
            }
            notes[i].p = hi;
            out.lower.push(low);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diatonic_thirds_and_sixths_follow_the_scale() {
        let minor = [0, 2, 3, 5, 7, 8, 10]; // E minor on 4
        // B (71) a third below in E minor is G (67), a sixth below is D (62)
        assert_eq!(diatonic(71, -3, 4, &minor), 67);
        assert_eq!(diatonic(71, -8, 4, &minor), 62);
        // E (64) a third above is G (67); A (69) a third above is C (72)
        assert_eq!(diatonic(64, 3, 4, &minor), 67);
        assert_eq!(diatonic(69, 4, 4, &minor), 72);
        // outside the scale: the plain interval
        assert_eq!(diatonic(65, -3, 4, &minor), 62);
    }
}
